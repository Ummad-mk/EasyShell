//! Rich Windows system telemetry sampler & Lenovo Conservation Mode controller
//! for EasyDock's EasyStats Menus (iStat Menus-style panel).
//!
//! Zero external crates and zero admin privileges required:
//! - CPU % (User / System split): `GetSystemTimes` delta
//! - Per-Core CPU %: `ntdll.dll` `NtQuerySystemInformation(SystemProcessorPerformanceInformation = 8)`
//! - Top Processes (CPU % & Memory): `ntdll.dll` `NtQuerySystemInformation(SystemProcessInformation = 5)`
//! - CPU Clock (GHz): `powrprof.dll` `CallNtPowerInformation(ProcessorInformation = 11)`
//! - Memory Breakdown (App / Kernel / Cached / Swap / Pressure): `GlobalMemoryStatusEx` + `K32GetPerformanceInfo`
//! - Disk C: % / Used / Free / Total: `GetDiskFreeSpaceExW`
//! - GPU VRAM & Adapter Name: DXGI `IDXGIAdapter3::QueryVideoMemoryInfo` + `GetDesc1`
//! - GPU Utilization / Temp / Clock / Power / Fan: dynamic `nvml.dll` when NVIDIA GPU present
//! - Thermal Sensors (°C): native `pdh.dll` (`\Thermal Zone Information(*)\High Precision Temperature`)
//! - Hardware Battery (W, V, A, Wh, Health %, Cycles, Temp): SetupAPI `GUID_DEVCLASS_BATTERY` + `IOCTL_BATTERY_QUERY_*`
//! - Lenovo Conservation / Bypass Charging Mode & Rapid Charge: `\\.\EnergyDrv` IOCTL `0x831020F8`

use std::collections::HashMap;
use std::ffi::c_void;

use super::sysmon_ext::{
    ExternalSensors, FpsReader, NetIoReader, PdhExtReader, SensorReading,
    read_nvme_temp_c, read_optional_hw_sensors,
};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, FILETIME, GetLastError, INVALID_HANDLE_VALUE};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
    DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIFactory4,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, GetDiskFreeSpaceExW, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Power::{
    BATTERY_INFORMATION, BATTERY_QUERY_INFORMATION, BATTERY_STATUS, BATTERY_WAIT_STATUS,
    BatteryDeviceName, BatteryInformation, BatteryTemperature, IOCTL_BATTERY_QUERY_INFORMATION,
    IOCTL_BATTERY_QUERY_STATUS, IOCTL_BATTERY_QUERY_TAG,
};
use windows::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::{GUID, Interface, PCSTR, PCWSTR};

/// One process row for Top CPU or Top Memory lists.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProcEntry {
    pub pid: u32,
    pub name: String,
    pub cpu_pct: f32,
    pub mem_bytes: u64,
}

/// One named thermal zone / hardware temperature reading.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThermalSensor {
    pub name: String,
    pub temp_c: f32,
}

/// Detailed hardware battery telemetry from Windows Battery Class IOCTLs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BatteryDetail {
    pub present: bool,
    pub pct: u8,
    pub on_ac: bool,
    pub charging: bool,
    pub discharging: bool,
    /// Signed power flow in Watts (`+` charging, `-` discharging, `0.0` bypass/full).
    pub power_w: f32,
    pub voltage_v: f32,
    /// Signed current in Amperes (`power_w / voltage_v`).
    pub current_a: f32,
    pub designed_wh: f32,
    pub full_charged_wh: f32,
    pub remaining_wh: f32,
    pub health_pct: u8,
    pub cycle_count: Option<u32>,
    pub temp_c: Option<f32>,
    /// True only when `temp_c` came from a real hardware SMBus battery sensor (not an ACPI chassis fallback).
    pub temp_from_hardware: bool,
    pub device_name: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OemVendor {
    Lenovo,
    Asus,
    Msi,
    Dell,
    Hp,
    #[default]
    Generic,
}

impl OemVendor {
    pub const fn label(self) -> &'static str {
        match self {
            OemVendor::Lenovo => "Lenovo",
            OemVendor::Asus => "ASUS",
            OemVendor::Msi => "MSI",
            OemVendor::Dell => "Dell",
            OemVendor::Hp => "HP",
            OemVendor::Generic => "PC",
        }
    }

    pub const fn charge_tip(self) -> &'static str {
        match self {
            OemVendor::Lenovo => "Hardware 80% Conservation via EnergyDrv",
            OemVendor::Asus => "Configure 80% limit in MyASUS / G-Helper",
            OemVendor::Msi => "Configure 80% limit in MSI Center",
            OemVendor::Dell => "Configure Primary AC limit in Dell Power Manager",
            OemVendor::Hp => "Configure Adaptive Battery Optimizer in BIOS",
            OemVendor::Generic => "Using Windows Battery Class telemetry",
        }
    }
}

pub fn detect_oem_vendor() -> OemVendor {
    static VENDOR: std::sync::OnceLock<OemVendor> = std::sync::OnceLock::new();
    *VENDOR.get_or_init(|| {
        let mfg = windows_registry::LOCAL_MACHINE
            .open(r"SYSTEM\HardwareConfig\Current")
            .ok()
            .and_then(|k| k.get_string("SystemManufacturer").ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if mfg.contains("lenovo") {
            OemVendor::Lenovo
        } else if mfg.contains("asus") || mfg.contains("asustek") {
            OemVendor::Asus
        } else if mfg.contains("micro-star") || mfg.contains("msi") {
            OemVendor::Msi
        } else if mfg.contains("dell") {
            OemVendor::Dell
        } else if mfg.contains("hp") || mfg.contains("hewlett") {
            OemVendor::Hp
        } else {
            OemVendor::Generic
        }
    })
}

/// Multi-OEM Battery Charge Control & Lenovo Conservation (Bypass Charging) state via `\\.\EnergyDrv`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConservationState {
    pub supported: bool,
    pub conservation_on: bool,
    pub rapid_charge_on: bool,
    pub access_denied: bool,
    pub vendor: OemVendor,
}

/// One telemetry snapshot for EasyStats Menus.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub cpu_pct: u8,
    pub cpu_user_pct: u8,
    pub cpu_system_pct: u8,
    pub core_pcts: Vec<u8>,
    pub cpu_ghz: Option<f32>,
    pub cpu_max_ghz: Option<f32>,
    pub cpu_threads: u32,
    pub process_count: u32,
    pub os_thread_count: u32,
    pub load_avg: [f32; 3],
    pub uptime_secs: u64,
    pub ram_pct: u8,
    pub ram_pressure_pct: u8,
    pub ram_used_gb: f32,
    pub ram_free_gb: f32,
    pub ram_total_gb: f32,
    pub ram_app_gb: f32,
    pub ram_kernel_gb: f32,
    pub ram_cached_gb: f32,
    pub swap_used_gb: f32,
    pub swap_total_gb: f32,
    pub gpu_pct: u8,
    pub gpu_util_pct: Option<u8>,
    pub gpu_used_gb: f32,
    pub gpu_total_gb: f32,
    pub gpu_ghz: Option<f32>,
    pub gpu_power_w: Option<f32>,
    pub gpu_fan_pct: Option<u8>,
    pub gpu_name: String,
    pub disk_pct: u8,
    pub disk_used_gb: f32,
    pub disk_free_gb: f32,
    pub disk_total_gb: f32,
    /// CPU / primary ACPI thermal zone temperature in °C (`None` if no sensor exposed).
    pub cpu_temp_c: Option<f32>,
    /// Discrete GPU (NVML) or secondary ACPI thermal zone temperature in °C (`None` if unavailable).
    pub gpu_temp_c: Option<f32>,
    pub top_cpu_procs: Vec<ProcEntry>,
    pub top_mem_procs: Vec<ProcEntry>,
    pub sensors: Vec<ThermalSensor>,
    pub battery: BatteryDetail,
    pub conservation: ConservationState,
    // iStat Menus 7 Extended Metrics & History Rings
    pub cpu_hist: Vec<(u8, u8)>,
    pub net_up_bps: u64,
    pub net_down_bps: u64,
    pub net_up_hist: Vec<u64>,
    pub net_down_hist: Vec<u64>,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub disk_temp_c: Option<f32>,
    pub fps: Option<u32>,
    pub fan_rpms: Vec<SensorReading>,
    pub power_rails: Vec<SensorReading>,
    pub voltage_rails: Vec<SensorReading>,
    pub clock_rails: Vec<SensorReading>,
}

impl Snapshot {
    /// The busiest of processor, memory and graphics, for the header's badge. A full disk is not load, so it is not counted.
    pub fn peak_pct(&self) -> u8 {
        self.cpu_pct
            .max(self.ram_pct)
            .max(self.gpu_util_pct.unwrap_or(self.gpu_pct))
    }
}

/// Color-codes a usage percentage (`0..=100`) by load range (`0xRRGGBB`):
/// - `< 45%`  → Emerald Green (`#22C55E`, Cool)
/// - `45..70` → Sky Cyan (`#38BDF8`, Normal)
/// - `70..85` → Warm Amber (`#F59E0B`, Warm)
/// - `>= 85%` → Crimson Red (`#EF4444`, High)
pub fn usage_color_rgb(pct: u8) -> u32 {
    match pct {
        0..=44 => 0x22C55E,
        45..=69 => 0x38BDF8,
        70..=84 => 0xF59E0B,
        _ => 0xEF4444,
    }
}

/// Color-codes a temperature in °C (`0xRRGGBB`).
pub fn temp_color_rgb(temp_c: f32) -> u32 {
    if temp_c < 55.0 {
        0x22C55E
    } else if temp_c < 70.0 {
        0x38BDF8
    } else if temp_c < 85.0 {
        0xF59E0B
    } else {
        0xEF4444
    }
}

/// Converts Windows ACPI thermal zone value (tenths of Kelvin for High Precision, or whole Kelvin) to °C.
pub fn kelvin_reading_to_celsius(raw: f64, high_precision: bool) -> Option<f32> {
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    let k = if high_precision { raw / 10.0 } else { raw };
    let c = (k - 273.15) as f32;
    (c > 0.0 && c < 130.0).then_some(c)
}

/// Human-readable status badge label for a usage/thermal range.
pub fn usage_level_label(pct: u8) -> &'static str {
    match pct {
        0..=44 => "Cool",
        45..=69 => "Normal",
        70..=84 => "Warm",
        _ => "High",
    }
}

/// Formats uptime seconds like iStat Menus (`"3 days, 20 hours"`, `"4 hours, 12 mins"`, `"18 mins"`).
pub fn format_uptime(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    if days > 0 {
        let d_lbl = if days == 1 { "day" } else { "days" };
        let h_lbl = if hours == 1 { "hour" } else { "hours" };
        format!("{days} {d_lbl}, {hours} {h_lbl}")
    } else if hours > 0 {
        let h_lbl = if hours == 1 { "hour" } else { "hours" };
        let m_lbl = if mins == 1 { "min" } else { "mins" };
        format!("{hours} {h_lbl}, {mins} {m_lbl}")
    } else {
        let m_lbl = if mins == 1 { "min" } else { "mins" };
        format!("{mins} {m_lbl}")
    }
}

/// Formats byte counts cleanly (`"5.7 GB"`, `"477 MB"`, `"820 KB"`).
pub fn format_bytes(bytes: u64) -> String {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn decode_utf16_z(slice: &[u16]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end]).trim().to_string()
}

fn ft_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn read_cpu_times() -> Option<(u64, u64, u64)> {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? };
    Some((ft_u64(idle), ft_u64(kernel), ft_u64(user)))
}

/// Returns `(total_pct, user_pct, system_pct)` from `GetSystemTimes` deltas.
pub fn cpu_split_from_deltas(idle: u64, kernel: u64, user: u64) -> (u8, u8, u8) {
    let total = kernel.saturating_add(user);
    if total == 0 {
        return (0, 0, 0);
    }
    let sys = kernel.saturating_sub(idle);
    let busy = sys.saturating_add(user);
    let total_pct = ((busy as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0) as u8;
    let user_pct = ((user as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0) as u8;
    let sys_pct = ((sys as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0) as u8;
    (total_pct, user_pct, sys_pct)
}

pub fn cpu_percent_from_deltas(idle: u64, kernel: u64, user: u64) -> u8 {
    cpu_split_from_deltas(idle, kernel, user).0
}

// ---------------------------------------------------------------- Lenovo Conservation Mode (\\.\EnergyDrv)

const IOCTL_LENOVO_BATTERY_MODE: u32 = 0x8310_20F8;
const LENOVO_QUERY_CMD: u32 = 0xFF;
const LENOVO_CONSERVATION_ON: u32 = 0x03;
const LENOVO_CONSERVATION_OFF: u32 = 0x05;
const LENOVO_RAPID_ON: u32 = 0x07;
const LENOVO_RAPID_OFF: u32 = 0x08;
const LENOVO_CONSERVATION_BIT: u32 = 0x20;
const LENOVO_RAPID_BIT: u32 = 0x04;

fn open_energy_drv() -> Result<windows::Win32::Foundation::HANDLE, bool> {
    let path = wide_null(r"\\.\EnergyDrv");
    let handle = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };
    match handle {
        Ok(h) if h != INVALID_HANDLE_VALUE => Ok(h),
        _ => {
            let denied = unsafe { GetLastError() } == ERROR_ACCESS_DENIED;
            Err(denied)
        }
    }
}

/// Queries Lenovo Conservation (Bypass Charging) & Rapid Charge state from `\\.\EnergyDrv`.
pub fn query_conservation() -> ConservationState {
    let vendor = detect_oem_vendor();
    if vendor != OemVendor::Lenovo {
        return ConservationState {
            supported: false,
            conservation_on: false,
            rapid_charge_on: false,
            access_denied: false,
            vendor,
        };
    }
    let h = match open_energy_drv() {
        Ok(h) => h,
        Err(access_denied) => {
            return ConservationState {
                supported: access_denied,
                conservation_on: false,
                rapid_charge_on: false,
                access_denied,
                vendor,
            };
        }
    };
    let in_val = LENOVO_QUERY_CMD;
    let mut out_val: u32 = 0;
    let mut ret: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            h,
            IOCTL_LENOVO_BATTERY_MODE,
            Some((&in_val as *const u32).cast()),
            4,
            Some((&mut out_val as *mut u32).cast()),
            4,
            Some(&mut ret),
            None,
        )
    }
    .is_ok();
    let vendor = detect_oem_vendor();
    let denied = !ok && unsafe { GetLastError() } == ERROR_ACCESS_DENIED;
    unsafe {
        let _ = CloseHandle(h);
    }
    if ok && ret >= 4 {
        ConservationState {
            supported: true,
            conservation_on: (out_val & LENOVO_CONSERVATION_BIT) != 0,
            rapid_charge_on: (out_val & LENOVO_RAPID_BIT) != 0,
            access_denied: false,
            vendor: OemVendor::Lenovo,
        }
    } else {
        ConservationState {
            supported: denied,
            conservation_on: false,
            rapid_charge_on: false,
            access_denied: denied,
            vendor,
        }
    }
}

fn send_energy_cmd(cmd: u32) -> Result<ConservationState, String> {
    let h = match open_energy_drv() {
        Ok(h) => h,
        Err(true) => return Err("Access denied opening Lenovo EnergyDrv (try running elevated)".into()),
        Err(false) => return Err("Lenovo EnergyDrv driver not available on this device".into()),
    };
    let mut out_val: u32 = 0;
    let mut ret: u32 = 0;
    let res = unsafe {
        DeviceIoControl(
            h,
            IOCTL_LENOVO_BATTERY_MODE,
            Some((&cmd as *const u32).cast()),
            4,
            Some((&mut out_val as *mut u32).cast()),
            4,
            Some(&mut ret),
            None,
        )
    };
    unsafe {
        let _ = CloseHandle(h);
    }
    if res.is_err() {
        return Err("Lenovo EnergyDrv rejected charge mode command".into());
    }
    Ok(query_conservation())
}

/// Enables or disables Lenovo Conservation / Bypass Charging Mode (~80% cap).
pub fn set_conservation(enable: bool) -> Result<ConservationState, String> {
    send_energy_cmd(if enable { LENOVO_CONSERVATION_ON } else { LENOVO_CONSERVATION_OFF })
}

/// Enables or disables Lenovo Rapid Charge mode.
pub fn set_rapid_charge(enable: bool) -> Result<ConservationState, String> {
    send_energy_cmd(if enable { LENOVO_RAPID_ON } else { LENOVO_RAPID_OFF })
}

// ---------------------------------------------------------------- Hardware Battery IOCTLs (SetupAPI)

const GUID_DEVCLASS_BATTERY: GUID = GUID::from_u128(0x7263_1e54_78a4_11d0_bcf7_00aa_00b7_b32a);
const BATTERY_POWER_ON_LINE: u32 = 0x0000_0001;
const BATTERY_DISCHARGING: u32 = 0x0000_0002;
const BATTERY_CHARGING: u32 = 0x0000_0004;
const BATTERY_UNKNOWN_CAPACITY: u32 = 0xFFFF_FFFF;
const BATTERY_UNKNOWN_VOLTAGE: u32 = 0xFFFF_FFFF;
const BATTERY_UNKNOWN_RATE: i32 = i32::MIN;

/// The battery and the charging switch alone, for a watcher that needs nothing else.
pub fn battery_heat() -> (BatteryDetail, ConservationState) {
    let mut battery = read_battery_detail();
    battery.temp_from_hardware = battery.temp_c.is_some();
    (battery, query_conservation())
}

fn read_battery_detail() -> BatteryDetail {
    let Ok(hdev) = (unsafe {
        SetupDiGetClassDevsW(
            Some(&GUID_DEVCLASS_BATTERY),
            None,
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    }) else {
        return BatteryDetail::default();
    };
    if hdev.is_invalid() {
        return BatteryDetail::default();
    }

    let mut detail = BatteryDetail::default();
    let mut iface = SP_DEVICE_INTERFACE_DATA {
        cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
        ..Default::default()
    };

    if unsafe { SetupDiEnumDeviceInterfaces(hdev, None, &GUID_DEVCLASS_BATTERY, 0, &mut iface) }.is_ok() {
        let mut req_size: u32 = 0;
        let _ = unsafe { SetupDiGetDeviceInterfaceDetailW(hdev, &iface, None, 0, Some(&mut req_size), None) };
        if req_size as usize >= std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() {
            let mut buf = vec![0u8; req_size as usize];
            let ptr = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            unsafe {
                (*ptr).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            }
            if unsafe { SetupDiGetDeviceInterfaceDetailW(hdev, &iface, Some(ptr), req_size, None, None) }.is_ok() {
                let path_ptr = unsafe { std::ptr::addr_of!((*ptr).DevicePath) }.cast::<u16>();
                if let Ok(bh) = unsafe {
                    CreateFileW(
                        PCWSTR(path_ptr),
                        (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        None,
                        OPEN_EXISTING,
                        FILE_ATTRIBUTE_NORMAL,
                        None,
                    )
                } {
                    if bh != INVALID_HANDLE_VALUE {
                        let timeout: u32 = 0;
                        let mut tag: u32 = 0;
                        let mut ret: u32 = 0;
                        let tag_ok = unsafe {
                            DeviceIoControl(
                                bh,
                                IOCTL_BATTERY_QUERY_TAG,
                                Some((&timeout as *const u32).cast()),
                                4,
                                Some((&mut tag as *mut u32).cast()),
                                4,
                                Some(&mut ret),
                                None,
                            )
                        }
                        .is_ok();

                        if tag_ok && tag != 0 {
                            detail.present = true;

                            // Battery static info (designed/full capacity, cycle count)
                            let mut bqi = BATTERY_QUERY_INFORMATION {
                                BatteryTag: tag,
                                InformationLevel: BatteryInformation,
                                AtRate: 0,
                            };
                            let mut bi = BATTERY_INFORMATION::default();
                            if unsafe {
                                DeviceIoControl(
                                    bh,
                                    IOCTL_BATTERY_QUERY_INFORMATION,
                                    Some((&bqi as *const BATTERY_QUERY_INFORMATION).cast()),
                                    std::mem::size_of::<BATTERY_QUERY_INFORMATION>() as u32,
                                    Some((&mut bi as *mut BATTERY_INFORMATION).cast()),
                                    std::mem::size_of::<BATTERY_INFORMATION>() as u32,
                                    Some(&mut ret),
                                    None,
                                )
                            }
                            .is_ok()
                            {
                                detail.designed_wh = bi.DesignedCapacity as f32 / 1000.0;
                                detail.full_charged_wh = bi.FullChargedCapacity as f32 / 1000.0;
                                if bi.DesignedCapacity > 0 && bi.FullChargedCapacity > 0 {
                                    detail.health_pct = ((bi.FullChargedCapacity as f64 / bi.DesignedCapacity as f64) * 100.0)
                                        .round()
                                        .clamp(0.0, 100.0) as u8;
                                }
                                if bi.CycleCount > 0 {
                                    detail.cycle_count = Some(bi.CycleCount);
                                }
                            }

                            // Battery temperature (0.1 K)
                            bqi.InformationLevel = BatteryTemperature;
                            let mut temp_dk: u32 = 0;
                            if unsafe {
                                DeviceIoControl(
                                    bh,
                                    IOCTL_BATTERY_QUERY_INFORMATION,
                                    Some((&bqi as *const BATTERY_QUERY_INFORMATION).cast()),
                                    std::mem::size_of::<BATTERY_QUERY_INFORMATION>() as u32,
                                    Some((&mut temp_dk as *mut u32).cast()),
                                    4,
                                    Some(&mut ret),
                                    None,
                                )
                            }
                            .is_ok()
                            {
                                detail.temp_c = kelvin_reading_to_celsius(f64::from(temp_dk), true);
                            }

                            // Battery device name
                            bqi.InformationLevel = BatteryDeviceName;
                            let mut name_buf = [0u16; 64];
                            if unsafe {
                                DeviceIoControl(
                                    bh,
                                    IOCTL_BATTERY_QUERY_INFORMATION,
                                    Some((&bqi as *const BATTERY_QUERY_INFORMATION).cast()),
                                    std::mem::size_of::<BATTERY_QUERY_INFORMATION>() as u32,
                                    Some(name_buf.as_mut_ptr().cast()),
                                    (name_buf.len() * 2) as u32,
                                    Some(&mut ret),
                                    None,
                                )
                            }
                            .is_ok()
                            {
                                detail.device_name = decode_utf16_z(&name_buf);
                            }

                            // Live battery status (capacity, voltage, rate, power state)
                            let bws = BATTERY_WAIT_STATUS {
                                BatteryTag: tag,
                                Timeout: 0,
                                PowerState: 0,
                                LowCapacity: 0,
                                HighCapacity: 0,
                            };
                            let mut bs = BATTERY_STATUS::default();
                            if unsafe {
                                DeviceIoControl(
                                    bh,
                                    IOCTL_BATTERY_QUERY_STATUS,
                                    Some((&bws as *const BATTERY_WAIT_STATUS).cast()),
                                    std::mem::size_of::<BATTERY_WAIT_STATUS>() as u32,
                                    Some((&mut bs as *mut BATTERY_STATUS).cast()),
                                    std::mem::size_of::<BATTERY_STATUS>() as u32,
                                    Some(&mut ret),
                                    None,
                                )
                            }
                            .is_ok()
                            {
                                detail.on_ac = (bs.PowerState & BATTERY_POWER_ON_LINE) != 0;
                                detail.charging = (bs.PowerState & BATTERY_CHARGING) != 0;
                                detail.discharging = (bs.PowerState & BATTERY_DISCHARGING) != 0;
                                if bs.Capacity != BATTERY_UNKNOWN_CAPACITY {
                                    detail.remaining_wh = bs.Capacity as f32 / 1000.0;
                                    if detail.full_charged_wh > 0.0 {
                                        detail.pct = ((detail.remaining_wh / detail.full_charged_wh) * 100.0)
                                            .round()
                                            .clamp(0.0, 100.0) as u8;
                                    }
                                }
                                if bs.Voltage != BATTERY_UNKNOWN_VOLTAGE && bs.Voltage > 0 {
                                    detail.voltage_v = bs.Voltage as f32 / 1000.0;
                                }
                                if bs.Rate != BATTERY_UNKNOWN_RATE {
                                    detail.power_w = bs.Rate as f32 / 1000.0;
                                    if detail.voltage_v > 0.1 {
                                        detail.current_a = detail.power_w / detail.voltage_v;
                                    }
                                }
                            }
                        }
                        unsafe {
                            let _ = CloseHandle(bh);
                        }
                    }
                }
            }
        }
    }

    unsafe {
        let _ = SetupDiDestroyDeviceInfoList(hdev);
    }
    detail
}

// ---------------------------------------------------------------- ntdll NtQuerySystemInformation (Per-Core + Top Processes)

type FnNtQuerySystemInformation = unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;

const SYS_PROCESS_INFO: u32 = 5;
const SYS_PROC_PERF_INFO: u32 = 8;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SysProcPerfInfo {
    idle_time: i64,
    kernel_time: i64,
    user_time: i64,
    dpc_time: i64,
    interrupt_time: i64,
    interrupt_count: u32,
    _pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct UnicodeString {
    length: u16,
    max_length: u16,
    _pad: u32,
    buffer: *const u16,
}

struct NtReader {
    query: FnNtQuerySystemInformation,
    cores: usize,
    prev_cores: Vec<(i64, i64, i64)>,
    prev_procs: HashMap<u32, i64>,
    prev_total_cpu: i64,
}

impl NtReader {
    fn open(cores: usize) -> Option<Self> {
        let dll = wide_null("ntdll.dll");
        let hmod = unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())).ok()? };
        let query: FnNtQuerySystemInformation =
            unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"NtQuerySystemInformation\0".as_ptr()))?) };
        let mut me = Self {
            query,
            cores: cores.max(1),
            prev_cores: Vec::new(),
            prev_procs: HashMap::new(),
            prev_total_cpu: 0,
        };
        // Prime initial deltas so the first visible sample has meaningful per-core & process CPU%.
        let _ = me.read_core_pcts();
        let _ = me.read_top_processes();
        Some(me)
    }

    fn read_core_pcts(&mut self) -> Vec<u8> {
        let mut buf = vec![SysProcPerfInfo::default(); self.cores];
        let mut ret_len: u32 = 0;
        let bytes = (buf.len() * std::mem::size_of::<SysProcPerfInfo>()) as u32;
        let st = unsafe { (self.query)(SYS_PROC_PERF_INFO, buf.as_mut_ptr().cast(), bytes, &mut ret_len) };
        if st != 0 {
            return Vec::new();
        }
        let count = (ret_len as usize / std::mem::size_of::<SysProcPerfInfo>()).min(buf.len());
        let mut out = Vec::with_capacity(count);
        let mut next_prev = Vec::with_capacity(count);
        for (idx, row) in buf[..count].iter().enumerate() {
            let cur = (row.idle_time, row.kernel_time, row.user_time);
            let pct = if let Some(&prev) = self.prev_cores.get(idx) {
                let d_idle = cur.0.saturating_sub(prev.0).max(0) as u64;
                let d_kern = cur.1.saturating_sub(prev.1).max(0) as u64;
                let d_user = cur.2.saturating_sub(prev.2).max(0) as u64;
                cpu_percent_from_deltas(d_idle, d_kern, d_user)
            } else {
                0
            };
            out.push(pct);
            next_prev.push(cur);
        }
        self.prev_cores = next_prev;
        out
    }

    fn read_top_processes(&mut self) -> (Vec<ProcEntry>, Vec<ProcEntry>) {
        let mut buf_size: u32 = 512 * 1024;
        let mut buf: Vec<u8> = Vec::new();
        for _ in 0..6 {
            buf.resize(buf_size as usize, 0);
            let mut needed: u32 = 0;
            let st = unsafe { (self.query)(SYS_PROCESS_INFO, buf.as_mut_ptr().cast(), buf_size, &mut needed) };
            if st == 0 {
                break;
            }
            if st == STATUS_INFO_LENGTH_MISMATCH {
                buf_size = needed.max(buf_size.saturating_mul(2));
                continue;
            }
            return (Vec::new(), Vec::new());
        }

        // Compute total system CPU time delta across all cores for normalizing process CPU%.
        let total_cpu_now: i64 = self
            .prev_cores
            .iter()
            .map(|&(_, k, u)| k.saturating_add(u))
            .sum();
        let total_cpu_delta = total_cpu_now.saturating_sub(self.prev_total_cpu).max(1) as f64;
        self.prev_total_cpu = total_cpu_now;

        let mut next_procs: HashMap<u32, i64> = HashMap::with_capacity(256);
        // Aggregate multiple instances of the same executable (e.g. Chrome tabs) just like iStat Menus!
        let mut by_name: HashMap<String, (u32, f32, u64)> = HashMap::with_capacity(128);

        let mut offset: usize = 0;
        while offset + 0xC0 <= buf.len() {
            let base = unsafe { buf.as_ptr().add(offset) };
            let next_entry = unsafe { *(base.cast::<u32>()) } as usize;
            let ws_private = unsafe { *(base.add(0x08).cast::<i64>()) }.max(0) as u64;
            let user_time = unsafe { *(base.add(0x28).cast::<i64>()) };
            let kernel_time = unsafe { *(base.add(0x30).cast::<i64>()) };
            let img = unsafe { *(base.add(0x38).cast::<UnicodeString>()) };
            let pid = unsafe { *(base.add(0x50).cast::<usize>()) } as u32;
            let ws_size = unsafe { *(base.add(0x88).cast::<usize>()) } as u64;

            if pid != 0 && !img.buffer.is_null() && img.length > 0 {
                let u16_len = (img.length / 2) as usize;
                let raw_name = unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(img.buffer, u16_len)) };
                let clean = raw_name
                    .strip_suffix(".exe")
                    .or_else(|| raw_name.strip_suffix(".EXE"))
                    .unwrap_or(&raw_name)
                    .to_string();

                let cpu_time = user_time.saturating_add(kernel_time);
                let cpu_pct = if let Some(&prev_t) = self.prev_procs.get(&pid) {
                    let delta = cpu_time.saturating_sub(prev_t).max(0) as f64;
                    ((delta / total_cpu_delta) * 100.0).clamp(0.0, 100.0) as f32
                } else {
                    0.0
                };
                next_procs.insert(pid, cpu_time);

                let mem = if ws_private > 0 { ws_private } else { ws_size };
                let entry = by_name.entry(clean).or_insert((pid, 0.0, 0));
                entry.1 += cpu_pct;
                entry.2 = entry.2.saturating_add(mem);
            }

            if next_entry == 0 {
                break;
            }
            offset = offset.saturating_add(next_entry);
        }

        self.prev_procs = next_procs;

        let mut all: Vec<ProcEntry> = by_name
            .into_iter()
            .map(|(name, (pid, cpu_pct, mem_bytes))| ProcEntry { pid, name, cpu_pct, mem_bytes })
            .collect();

        all.sort_by(|a, b| b.cpu_pct.partial_cmp(&a.cpu_pct).unwrap_or(std::cmp::Ordering::Equal));
        let top_cpu = all.iter().take(5).cloned().collect();

        all.sort_by(|a, b| b.mem_bytes.cmp(&a.mem_bytes));
        let top_mem = all.iter().take(5).cloned().collect();

        (top_cpu, top_mem)
    }
}

// ---------------------------------------------------------------- Memory, Disk & GPU DXGI

fn read_memory() -> (u8, f32, f32, f32) {
    let mut ms = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_err() || ms.ullTotalPhys == 0 {
        return (0, 0.0, 0.0, 0.0);
    }
    let gb = 1024.0 * 1024.0 * 1024.0;
    let total_gb = ms.ullTotalPhys as f64 / gb;
    let free_gb = ms.ullAvailPhys as f64 / gb;
    let used_gb = ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys) as f64 / gb;
    (ms.dwMemoryLoad.min(100) as u8, used_gb as f32, free_gb as f32, total_gb as f32)
}

fn read_disk_c() -> (u8, f32, f32, f32) {
    let root: [u16; 4] = [b'C' as u16, b':' as u16, b'\\' as u16, 0];
    let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
    if unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut avail), Some(&mut total), Some(&mut free)) }.is_err() || total == 0 {
        return (0, 0.0, 0.0, 0.0);
    }
    let used = total.saturating_sub(free);
    let pct = ((used as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0) as u8;
    let gb = 1024.0 * 1024.0 * 1024.0;
    (pct, (used as f64 / gb) as f32, (free as f64 / gb) as f32, (total as f64 / gb) as f32)
}

fn read_gpu_vram() -> (u8, f32, f32, String) {
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory4>() }) else {
        return (0, 0.0, 0.0, String::new());
    };
    let mut best: Option<(u8, f32, f32, String)> = None;
    for idx in 0..8 {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(idx) }) else {
            break;
        };
        let mut name = String::new();
        if let Ok(desc) = unsafe { adapter.GetDesc1() } {
            if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
                continue;
            }
            name = decode_utf16_z(&desc.Description);
        }
        if let Ok(adapter3) = adapter.cast::<IDXGIAdapter3>() {
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            if unsafe { adapter3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) }.is_ok() && info.Budget > 0 {
                let pct = ((info.CurrentUsage as f64 / info.Budget as f64) * 100.0).round().clamp(0.0, 100.0) as u8;
                let gb = 1024.0 * 1024.0 * 1024.0;
                let entry = (pct, (info.CurrentUsage as f64 / gb) as f32, (info.Budget as f64 / gb) as f32, name);
                if best.as_ref().is_none_or(|b| entry.2 > b.2) {
                    best = Some(entry);
                }
            }
        }
    }
    best.unwrap_or_else(|| (0, 0.0, 0.0, String::new()))
}

// ---------------------------------------------------------------- dynamic CPU clock & OS perf info

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessorPowerInformation {
    number: u32,
    max_mhz: u32,
    current_mhz: u32,
    mhz_limit: u32,
    max_idle_state: u32,
    current_idle_state: u32,
}

type FnCallNtPowerInformation = unsafe extern "system" fn(i32, *const c_void, u32, *mut c_void, u32) -> i32;

struct CpuPowerReader {
    call: FnCallNtPowerInformation,
    cores: usize,
}

impl CpuPowerReader {
    fn open(cores: usize) -> Option<Self> {
        if cores == 0 {
            return None;
        }
        let dll = wide_null("powrprof.dll");
        let hmod = unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())).ok()? };
        let call: FnCallNtPowerInformation =
            unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"CallNtPowerInformation\0".as_ptr()))?) };
        Some(Self { call, cores })
    }

    /// Returns `(avg_current_ghz, max_ghz)`.
    fn read_ghz(&self) -> (Option<f32>, Option<f32>) {
        const PROCESSOR_INFORMATION: i32 = 11;
        let mut buf = vec![ProcessorPowerInformation::default(); self.cores];
        let bytes = (buf.len() * std::mem::size_of::<ProcessorPowerInformation>()) as u32;
        let status = unsafe {
            (self.call)(
                PROCESSOR_INFORMATION,
                std::ptr::null(),
                0,
                buf.as_mut_ptr().cast(),
                bytes,
            )
        };
        if status != 0 {
            return (None, None);
        }
        let mut sum_cur = 0u64;
        let mut max_mhz = 0u32;
        let mut count = 0u64;
        for info in &buf {
            if info.current_mhz > 0 {
                sum_cur += u64::from(info.current_mhz);
                count += 1;
            }
            max_mhz = max_mhz.max(info.max_mhz);
        }
        let cur_ghz = (count > 0).then(|| (sum_cur as f64 / count as f64 / 1000.0) as f32);
        let max_ghz = (max_mhz > 0).then(|| max_mhz as f32 / 1000.0);
        (cur_ghz, max_ghz)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PerformanceInformation {
    cb: u32,
    commit_total: usize,
    commit_limit: usize,
    commit_peak: usize,
    physical_total: usize,
    physical_available: usize,
    system_cache: usize,
    kernel_total: usize,
    kernel_paged: usize,
    kernel_nonpaged: usize,
    page_size: usize,
    handle_count: u32,
    process_count: u32,
    thread_count: u32,
}

struct PerfMetrics {
    process_count: u32,
    thread_count: u32,
    kernel_gb: f32,
    cached_gb: f32,
    swap_used_gb: f32,
    swap_total_gb: f32,
    pressure_pct: u8,
}

type FnK32GetPerformanceInfo = unsafe extern "system" fn(*mut PerformanceInformation, u32) -> i32;

struct PerfInfoReader {
    get_info: FnK32GetPerformanceInfo,
}

impl PerfInfoReader {
    fn open() -> Option<Self> {
        let dll = wide_null("kernel32.dll");
        let hmod = unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())).ok()? };
        let get_info: FnK32GetPerformanceInfo =
            unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"K32GetPerformanceInfo\0".as_ptr()))?) };
        Some(Self { get_info })
    }

    fn read(&self) -> PerfMetrics {
        let mut info = PerformanceInformation {
            cb: std::mem::size_of::<PerformanceInformation>() as u32,
            ..Default::default()
        };
        if unsafe { (self.get_info)(&mut info, info.cb) } == 0 || info.page_size == 0 {
            return PerfMetrics {
                process_count: 0,
                thread_count: 0,
                kernel_gb: 0.0,
                cached_gb: 0.0,
                swap_used_gb: 0.0,
                swap_total_gb: 0.0,
                pressure_pct: 0,
            };
        }
        let page = info.page_size as f64;
        let gb = 1024.0 * 1024.0 * 1024.0;
        let kernel_gb = (info.kernel_total as f64 * page / gb) as f32;
        let cached_gb = (info.system_cache as f64 * page / gb) as f32;
        let swap_total_pages = info.commit_limit.saturating_sub(info.physical_total);
        let phys_used = info.physical_total.saturating_sub(info.physical_available);
        let swap_used_pages = info.commit_total.saturating_sub(phys_used);
        let swap_total_gb = (swap_total_pages as f64 * page / gb) as f32;
        let swap_used_gb = (swap_used_pages as f64 * page / gb) as f32;
        let pressure_pct = if info.commit_limit > 0 {
            ((info.commit_total as f64 / info.commit_limit as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8
        } else {
            0
        };
        PerfMetrics {
            process_count: info.process_count,
            thread_count: info.thread_count,
            kernel_gb,
            cached_gb,
            swap_used_gb,
            swap_total_gb,
            pressure_pct,
        }
    }
}

// ---------------------------------------------------------------- native PDH thermal zone reader

#[repr(C)]
#[derive(Clone, Copy)]
struct PdhFmtCounterValue {
    c_status: u32,
    _pad: u32,
    double_value: f64,
}

#[repr(C)]
struct PdhFmtCounterValueItemW {
    sz_name: *mut u16,
    fmt_value: PdhFmtCounterValue,
}

const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
const PDH_MORE_DATA: u32 = 0x8000_07D2;

type FnPdhOpenQueryW = unsafe extern "system" fn(*const u16, usize, *mut *mut c_void) -> u32;
type FnPdhAddEnglishCounterW = unsafe extern "system" fn(*mut c_void, *const u16, usize, *mut *mut c_void) -> u32;
type FnPdhCollectQueryData = unsafe extern "system" fn(*mut c_void) -> u32;
type FnPdhGetFormattedCounterArrayW = unsafe extern "system" fn(*mut c_void, u32, *mut u32, *mut u32, *mut PdhFmtCounterValueItemW) -> u32;
type FnPdhCloseQuery = unsafe extern "system" fn(*mut c_void) -> u32;

struct PdhThermal {
    query: *mut c_void,
    counter: *mut c_void,
    high_precision: bool,
    collect: FnPdhCollectQueryData,
    get_array: FnPdhGetFormattedCounterArrayW,
    close: FnPdhCloseQuery,
}

impl Drop for PdhThermal {
    fn drop(&mut self) {
        if !self.query.is_null() {
            unsafe { (self.close)(self.query) };
        }
    }
}

impl PdhThermal {
    fn open() -> Option<Self> {
        let dll = wide_null("pdh.dll");
        let hmod = unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())).ok()? };
        let open_q: FnPdhOpenQueryW = unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"PdhOpenQueryW\0".as_ptr()))?) };
        let add_c: FnPdhAddEnglishCounterW = unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"PdhAddEnglishCounterW\0".as_ptr()))?) };
        let collect: FnPdhCollectQueryData = unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"PdhCollectQueryData\0".as_ptr()))?) };
        let get_array: FnPdhGetFormattedCounterArrayW =
            unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"PdhGetFormattedCounterArrayW\0".as_ptr()))?) };
        let close: FnPdhCloseQuery = unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"PdhCloseQuery\0".as_ptr()))?) };

        let mut query: *mut c_void = std::ptr::null_mut();
        if unsafe { open_q(std::ptr::null(), 0, &mut query) } != 0 || query.is_null() {
            return None;
        }
        let mut counter: *mut c_void = std::ptr::null_mut();
        let hp_path = wide_null(r"\Thermal Zone Information(*)\High Precision Temperature");
        let mut high_precision = true;
        if unsafe { add_c(query, hp_path.as_ptr(), 0, &mut counter) } != 0 || counter.is_null() {
            high_precision = false;
            let std_path = wide_null(r"\Thermal Zone Information(*)\Temperature");
            if unsafe { add_c(query, std_path.as_ptr(), 0, &mut counter) } != 0 || counter.is_null() {
                unsafe { close(query) };
                return None;
            }
        }
        Some(Self { query, counter, high_precision, collect, get_array, close })
    }

    /// Reads all valid ACPI thermal zones sorted descending by temperature.
    fn read_zones(&self) -> Vec<ThermalSensor> {
        if unsafe { (self.collect)(self.query) } != 0 {
            return Vec::new();
        }
        let mut buf_size: u32 = 0;
        let mut item_count: u32 = 0;
        let st = unsafe { (self.get_array)(self.counter, PDH_FMT_DOUBLE, &mut buf_size, &mut item_count, std::ptr::null_mut()) };
        if st != PDH_MORE_DATA || buf_size == 0 || item_count == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u8; buf_size as usize];
        let items_ptr = buf.as_mut_ptr().cast::<PdhFmtCounterValueItemW>();
        if unsafe { (self.get_array)(self.counter, PDH_FMT_DOUBLE, &mut buf_size, &mut item_count, items_ptr) } != 0 {
            return Vec::new();
        }
        let items = unsafe { std::slice::from_raw_parts(items_ptr, item_count as usize) };
        let mut out: Vec<ThermalSensor> = Vec::new();
        for (idx, it) in items.iter().enumerate() {
            if it.fmt_value.c_status == 0 {
                if let Some(c) = kelvin_reading_to_celsius(it.fmt_value.double_value, self.high_precision) {
                    let raw = if !it.sz_name.is_null() {
                        let mut len = 0usize;
                        while len < 128 && unsafe { *it.sz_name.add(len) } != 0 {
                            len += 1;
                        }
                        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(it.sz_name, len) })
                    } else {
                        String::new()
                    };
                    let label = format_zone_name(&raw, idx);
                    out.push(ThermalSensor { name: label, temp_c: c });
                }
            }
        }
        out.sort_by(|a, b| b.temp_c.partial_cmp(&a.temp_c).unwrap_or(std::cmp::Ordering::Equal));
        out
    }
}

fn format_zone_name(raw: &str, idx: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return format!("Thermal Zone {}", idx + 1);
    }
    let last = trimmed.rsplit('\\').next().unwrap_or(trimmed);
    let clean = last.trim_start_matches('_').replace('_', " ");
    if clean.eq_ignore_ascii_case("TZ00") || clean.eq_ignore_ascii_case("THRM") {
        "CPU Package".into()
    } else if clean.eq_ignore_ascii_case("TZ01") {
        "System / iGPU".into()
    } else if clean.len() <= 22 {
        clean
    } else {
        format!("Thermal Zone {}", idx + 1)
    }
}

// ---------------------------------------------------------------- dynamic NVML GPU reader

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

type FnNvmlInit = unsafe extern "C" fn() -> i32;
type FnNvmlDeviceGetHandleByIndex = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type FnNvmlDeviceGetTemperature = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type FnNvmlDeviceGetUtilization = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;
type FnNvmlDeviceGetClock = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type FnNvmlDeviceGetPower = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type FnNvmlDeviceGetFan = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;

type FnNvmlShutdown = unsafe extern "C" fn() -> i32;

struct NvmlSensor {
    dev: *mut c_void,
    shutdown: Option<FnNvmlShutdown>,
    get_temp: Option<FnNvmlDeviceGetTemperature>,
    get_util: Option<FnNvmlDeviceGetUtilization>,
    get_clock: Option<FnNvmlDeviceGetClock>,
    get_power: Option<FnNvmlDeviceGetPower>,
    get_fan: Option<FnNvmlDeviceGetFan>,
}

impl Drop for NvmlSensor {
    fn drop(&mut self) {
        if let Some(f) = self.shutdown {
            unsafe {
                let _ = f();
            }
        }
    }
}

impl NvmlSensor {
    fn open() -> Option<Self> {
        let dll = wide_null("nvml.dll");
        let hmod = unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())).ok()? };
        let init: FnNvmlInit = unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"nvmlInit_v2\0".as_ptr()))?) };
        let shutdown: Option<FnNvmlShutdown> =
            unsafe { GetProcAddress(hmod, PCSTR(b"nvmlShutdown\0".as_ptr())).map(|f| std::mem::transmute(f)) };
        let get_handle: FnNvmlDeviceGetHandleByIndex =
            unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"nvmlDeviceGetHandleByIndex_v2\0".as_ptr()))?) };
        if unsafe { init() } != 0 {
            return None;
        }
        let mut dev: *mut c_void = std::ptr::null_mut();
        if unsafe { get_handle(0, &mut dev) } != 0 || dev.is_null() {
            if let Some(f) = shutdown {
                unsafe {
                    let _ = f();
                }
            }
            return None;
        }
        let get_temp = unsafe { GetProcAddress(hmod, PCSTR(b"nvmlDeviceGetTemperature\0".as_ptr())).map(|f| std::mem::transmute(f)) };
        let get_util = unsafe { GetProcAddress(hmod, PCSTR(b"nvmlDeviceGetUtilizationRates\0".as_ptr())).map(|f| std::mem::transmute(f)) };
        let get_clock = unsafe { GetProcAddress(hmod, PCSTR(b"nvmlDeviceGetClockInfo\0".as_ptr())).map(|f| std::mem::transmute(f)) };
        let get_power = unsafe { GetProcAddress(hmod, PCSTR(b"nvmlDeviceGetPowerUsage\0".as_ptr())).map(|f| std::mem::transmute(f)) };
        let get_fan = unsafe { GetProcAddress(hmod, PCSTR(b"nvmlDeviceGetFanSpeed\0".as_ptr())).map(|f| std::mem::transmute(f)) };
        Some(Self { dev, shutdown, get_temp, get_util, get_clock, get_power, get_fan })
    }

    fn read_temp(&self) -> Option<f32> {
        self.get_temp.and_then(|f| {
            let mut t = 0u32;
            (unsafe { f(self.dev, 0, &mut t) } == 0 && t > 0 && t < 130).then_some(t as f32)
        })
    }

    fn read_util(&self) -> Option<u8> {
        self.get_util.and_then(|f| {
            let mut u = NvmlUtilization::default();
            (unsafe { f(self.dev, &mut u) } == 0).then_some(u.gpu.min(100) as u8)
        })
    }

    fn read_ghz(&self) -> Option<f32> {
        self.get_clock.and_then(|f| {
            let mut mhz = 0u32;
            (unsafe { f(self.dev, 0, &mut mhz) } == 0 && mhz > 0).then_some(mhz as f32 / 1000.0)
        })
    }

    fn read_power_w(&self) -> Option<f32> {
        self.get_power.and_then(|f| {
            let mut mw = 0u32;
            (unsafe { f(self.dev, &mut mw) } == 0).then_some(mw as f32 / 1000.0)
        })
    }

    fn read_fan_pct(&self) -> Option<u8> {
        self.get_fan.and_then(|f| {
            let mut pct = 0u32;
            (unsafe { f(self.dev, &mut pct) } == 0).then_some(pct.min(100) as u8)
        })
    }
}

/// Feature mask controlling which expensive OS/hardware queries `Sampler::sample_masked` executes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleMask {
    pub want_dgpu: bool,
    pub procs: bool,
    pub net_disk_pdh: bool,
    pub gpu_vram: bool,
    pub disk_space: bool,
    pub thermals: bool,
    pub battery_detail: bool,
    pub nvme_temp: bool,
    pub ext_sensors: bool,
    pub fps: bool,
}

impl SampleMask {
    pub const fn all(want_dgpu: bool) -> Self {
        Self {
            want_dgpu,
            procs: true,
            net_disk_pdh: true,
            gpu_vram: true,
            disk_space: true,
            thermals: true,
            battery_detail: true,
            nvme_temp: true,
            ext_sensors: true,
            fps: true,
        }
    }
}

/// Stateful EasyStats Menus telemetry sampler.
pub struct Sampler {
    last: Option<(u64, u64, u64)>,
    cpu_threads: u32,
    load_avg: [f32; 3],
    load_primed: bool,
    nt: Option<NtReader>,
    cpu_power: Option<CpuPowerReader>,
    perf_info: Option<PerfInfoReader>,
    pdh: Option<PdhThermal>,
    nvml: Option<NvmlSensor>,
    nvml_tried: bool,
    /// Tiered slow-poll counter: refreshes heavy DXGI/Disk/SetupAPI/EnergyDrv every 3 ticks (~3 s).
    slow_tick: u32,
    cached_gpu: (u8, f32, f32, String),
    cached_disk: (u8, f32, f32, f32),
    cached_battery: BatteryDetail,
    cached_conservation: ConservationState,
    net_io: NetIoReader,
    pdh_ext: Option<PdhExtReader>,
    fps_reader: FpsReader,
    cached_disk_temp: Option<f32>,
    cached_ext_sensors: Option<ExternalSensors>,
    cpu_hist: Vec<(u8, u8)>,
    net_up_hist: Vec<u64>,
    net_down_hist: Vec<u64>,
    last_snapshot: Snapshot,
}

// SAFETY: Sampler holds Win32 handles/function pointers that are only ever accessed under exclusive `&mut self` (e.g. inside a Mutex).
unsafe impl Send for Sampler {}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler {
    pub fn new() -> Self {
        let cpu_threads = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
        Self {
            last: read_cpu_times(),
            cpu_threads,
            load_avg: [0.0; 3],
            load_primed: false,
            nt: NtReader::open(cpu_threads as usize),
            cpu_power: CpuPowerReader::open(cpu_threads as usize),
            perf_info: PerfInfoReader::open(),
            pdh: PdhThermal::open(),
            nvml: None,
            nvml_tried: false,
            slow_tick: 0,
            cached_gpu: (0, 0.0, 0.0, String::new()),
            cached_disk: (0, 0.0, 0.0, 0.0),
            cached_battery: BatteryDetail::default(),
            cached_conservation: ConservationState::default(),
            net_io: NetIoReader::new(),
            pdh_ext: PdhExtReader::open(),
            fps_reader: FpsReader::new(),
            cached_disk_temp: None,
            cached_ext_sensors: None,
            cpu_hist: Vec::with_capacity(60),
            net_up_hist: Vec::with_capacity(60),
            net_down_hist: Vec::with_capacity(60),
            last_snapshot: Snapshot::default(),
        }
    }

    pub fn sample(&mut self) -> Snapshot {
        self.sample_masked(SampleMask::all(false))
    }

    /// Samples telemetry with a D3cold-safe NVIDIA discrete GPU guard: when `want_dgpu` is false,
    /// NVML is suppressed on DC battery and always suppressed while suspended or within 2.5s of OS wake.
    pub fn sample_with(&mut self, want_dgpu: bool) -> Snapshot {
        self.sample_masked(SampleMask::all(want_dgpu))
    }

    /// Samples only the telemetry subsystems enabled by `mask`, skipping unused PDH/DXGI/NVMe/IOCTL/proc walks.
    pub fn sample_masked(&mut self, mask: SampleMask) -> Snapshot {
        if crate::power_lifecycle::is_suspended() || crate::power_lifecycle::in_wake_window(crate::power_lifecycle::Wake::Meters.ms()) {
            return self.last_snapshot.clone();
        }
        let want_dgpu = mask.want_dgpu;
        let (cpu_pct, cpu_user_pct, cpu_system_pct) = if let Some(cur) = read_cpu_times() {
            let split = if let Some(prev) = self.last {
                cpu_split_from_deltas(
                    cur.0.saturating_sub(prev.0),
                    cur.1.saturating_sub(prev.1),
                    cur.2.saturating_sub(prev.2),
                )
            } else {
                (0, 0, 0)
            };
            self.last = Some(cur);
            split
        } else {
            (0, 0, 0)
        };

        // Update exponential moving average load (scaled by logical core count like Unix loadavg).
        let inst_load = (f32::from(cpu_pct) / 100.0) * (self.cpu_threads.max(1) as f32);
        if !self.load_primed {
            self.load_avg = [inst_load, inst_load, inst_load];
            self.load_primed = true;
        } else {
            let alphas = [1.0 / 60.0_f32, 1.0 / 300.0_f32, 1.0 / 900.0_f32];
            for (slot, a) in self.load_avg.iter_mut().zip(alphas) {
                *slot = *slot * (1.0 - a) + inst_load * a;
            }
        }

        let core_pcts = if mask.procs {
            self.nt.as_mut().map_or_else(Vec::new, NtReader::read_core_pcts)
        } else {
            Vec::new()
        };
        let (top_cpu_procs, top_mem_procs) = if mask.procs {
            self.nt.as_mut().map_or_else(|| (Vec::new(), Vec::new()), NtReader::read_top_processes)
        } else {
            (Vec::new(), Vec::new())
        };

        let (cpu_ghz, cpu_max_ghz) = if mask.procs || mask.thermals {
            self.cpu_power.as_ref().map_or((None, None), |p| p.read_ghz())
        } else {
            (None, None)
        };
        let perf = if mask.procs || mask.net_disk_pdh {
            self.perf_info.as_ref().map_or(
                PerfMetrics {
                    process_count: 0,
                    thread_count: 0,
                    kernel_gb: 0.0,
                    cached_gb: 0.0,
                    swap_used_gb: 0.0,
                    swap_total_gb: 0.0,
                    pressure_pct: 0,
                },
                PerfInfoReader::read,
            )
        } else {
            PerfMetrics {
                process_count: 0,
                thread_count: 0,
                kernel_gb: 0.0,
                cached_gb: 0.0,
                swap_used_gb: 0.0,
                swap_total_gb: 0.0,
                pressure_pct: 0,
            }
        };
        let (ram_pct, ram_used_gb, ram_free_gb, ram_total_gb) = read_memory();
        let ram_app_gb = (ram_used_gb - perf.kernel_gb).max(0.0);

        let poll_nvml = crate::power_lifecycle::should_poll_nvml(want_dgpu);
        let refresh_slow = self.slow_tick % 3 == 0;
        self.slow_tick = self.slow_tick.wrapping_add(1);
        if refresh_slow {
            if mask.gpu_vram && (poll_nvml || self.cached_gpu.3.is_empty()) {
                self.cached_gpu = read_gpu_vram();
            }
            if mask.disk_space {
                self.cached_disk = read_disk_c();
            }
            if mask.battery_detail {
                self.cached_battery = read_battery_detail();
                self.cached_battery.temp_from_hardware = self.cached_battery.temp_c.is_some();
                self.cached_conservation = query_conservation();
            }
            if mask.nvme_temp {
                self.cached_disk_temp = read_nvme_temp_c();
            }
            if mask.ext_sensors {
                self.cached_ext_sensors = read_optional_hw_sensors();
            }
        }
        let (gpu_pct, gpu_used_gb, gpu_total_gb, gpu_name) = self.cached_gpu.clone();
        let (disk_pct, disk_used_gb, disk_free_gb, disk_total_gb) = self.cached_disk;

        let (net_down_bps, net_up_bps) = if mask.net_disk_pdh { self.net_io.sample() } else { (0, 0) };
        let (disk_read_bps, disk_write_bps, igpu_3d_pct) = if mask.net_disk_pdh || mask.gpu_vram {
            self.pdh_ext.as_ref().map_or((0, 0, None), PdhExtReader::sample)
        } else {
            (0, 0, None)
        };
        let fps = if mask.fps { self.fps_reader.sample() } else { None };

        let push_ring_u8 = |v: &mut Vec<(u8, u8)>, val: (u8, u8)| {
            if v.len() >= 60 {
                v.remove(0);
            }
            v.push(val);
        };
        let push_ring_u64 = |v: &mut Vec<u64>, val: u64| {
            if v.len() >= 60 {
                v.remove(0);
            }
            v.push(val);
        };
        push_ring_u8(&mut self.cpu_hist, (cpu_user_pct, cpu_system_pct));
        push_ring_u64(&mut self.net_up_hist, net_up_bps);
        push_ring_u64(&mut self.net_down_hist, net_down_bps);

        let mut sensors = if mask.thermals {
            self.pdh.as_ref().map_or_else(Vec::new, PdhThermal::read_zones)
        } else {
            Vec::new()
        };
        let acpi_primary = sensors.first().map(|s| s.temp_c);
        let acpi_secondary = sensors.get(1).map(|s| s.temp_c);

        if poll_nvml && !self.nvml_tried {
            self.nvml_tried = true;
            self.nvml = NvmlSensor::open();
        }
        let nvml_temp = if poll_nvml { self.nvml.as_ref().and_then(NvmlSensor::read_temp) } else { None };
        let gpu_util_pct = (if poll_nvml { self.nvml.as_ref().and_then(NvmlSensor::read_util) } else { None }).or(igpu_3d_pct);
        let gpu_ghz = if poll_nvml { self.nvml.as_ref().and_then(NvmlSensor::read_ghz) } else { None };
        let gpu_power_w = if poll_nvml { self.nvml.as_ref().and_then(NvmlSensor::read_power_w) } else { None };
        let gpu_fan_pct = if poll_nvml { self.nvml.as_ref().and_then(NvmlSensor::read_fan_pct) } else { None };

        let cpu_temp_c = acpi_primary.or_else(|| {
            self.cached_ext_sensors
                .as_ref()
                .and_then(|e| e.temps.iter().find(|t| t.name.to_ascii_lowercase().contains("cpu")).map(|t| t.value))
        });
        let gpu_temp_c = nvml_temp.or(acpi_secondary);
        if let Some(gt) = nvml_temp {
            sensors.push(ThermalSensor { name: "GPU Core".into(), temp_c: gt });
        }
        if let Some(dt) = self.cached_disk_temp {
            sensors.push(ThermalSensor { name: "SSD".into(), temp_c: dt });
        }

        let mut battery = self.cached_battery.clone();
        if battery.temp_c.is_none() && battery.present {
            // Display-only estimate from ACPI chassis zone; `temp_from_hardware` stays `false` so Heat Guard never false-trips.
            battery.temp_c = sensors.last().map(|z| z.temp_c);
        }
        if let Some(bt) = battery.temp_c {
            if !sensors.iter().any(|z| z.name == "Battery") {
                sensors.push(ThermalSensor { name: "Battery".into(), temp_c: bt });
            }
        }
        let mut fan_rpms = Vec::new();
        if let Some(gp) = gpu_fan_pct {
            fan_rpms.push(SensorReading { name: "GPU Fan".into(), value: gp as f32, unit: "%".into() });
        }
        let mut power_rails = Vec::new();
        if battery.present {
            power_rails.push(SensorReading { name: "Battery".into(), value: battery.power_w, unit: "W".into() });
        }
        if let Some(gw) = gpu_power_w {
            power_rails.push(SensorReading { name: "Graphics".into(), value: gw, unit: "W".into() });
        }
        let mut voltage_rails = Vec::new();
        if battery.present && battery.voltage_v > 0.1 {
            voltage_rails.push(SensorReading { name: "Battery".into(), value: battery.voltage_v, unit: "V".into() });
        }
        let mut clock_rails = Vec::new();
        if let Some(cg) = cpu_ghz {
            clock_rails.push(SensorReading { name: "CPU Active".into(), value: cg, unit: "GHz".into() });
        }
        if let Some(gg) = gpu_ghz {
            clock_rails.push(SensorReading { name: "Graphics".into(), value: gg, unit: "GHz".into() });
        }
        if let Some(ext) = &self.cached_ext_sensors {
            for t in &ext.temps {
                if !sensors.iter().any(|s| s.name == t.name) && sensors.len() < 32 {
                    sensors.push(ThermalSensor { name: t.name.clone(), temp_c: t.value });
                }
            }
            for f in &ext.fans {
                if fan_rpms.len() < 12 {
                    fan_rpms.push(f.clone());
                }
            }
            for p in &ext.powers {
                if !power_rails.iter().any(|r| r.name == p.name) && power_rails.len() < 16 {
                    power_rails.push(p.clone());
                }
            }
            for v in &ext.voltages {
                if !voltage_rails.iter().any(|r| r.name == v.name) && voltage_rails.len() < 16 {
                    voltage_rails.push(v.clone());
                }
            }
            for c in &ext.clocks {
                if !clock_rails.iter().any(|r| r.name == c.name) && clock_rails.len() < 16 {
                    clock_rails.push(c.clone());
                }
            }
        }
        let conservation = self.cached_conservation;
        let uptime_secs = unsafe { GetTickCount64() } / 1000;

        let snap = Snapshot {
            cpu_pct,
            cpu_user_pct,
            cpu_system_pct,
            core_pcts,
            cpu_ghz,
            cpu_max_ghz,
            cpu_threads: self.cpu_threads,
            process_count: perf.process_count,
            os_thread_count: perf.thread_count,
            load_avg: self.load_avg,
            uptime_secs,
            ram_pct,
            ram_pressure_pct: perf.pressure_pct,
            ram_used_gb,
            ram_free_gb,
            ram_total_gb,
            ram_app_gb,
            ram_kernel_gb: perf.kernel_gb,
            ram_cached_gb: perf.cached_gb,
            swap_used_gb: perf.swap_used_gb,
            swap_total_gb: perf.swap_total_gb,
            gpu_pct,
            gpu_util_pct,
            gpu_used_gb,
            gpu_total_gb,
            gpu_ghz,
            gpu_power_w,
            gpu_fan_pct,
            gpu_name,
            disk_pct,
            disk_used_gb,
            disk_free_gb,
            disk_total_gb,
            cpu_temp_c,
            gpu_temp_c,
            top_cpu_procs,
            top_mem_procs,
            sensors,
            battery,
            conservation,
            cpu_hist: self.cpu_hist.clone(),
            net_up_bps,
            net_down_bps,
            net_up_hist: self.net_up_hist.clone(),
            net_down_hist: self.net_down_hist.clone(),
            disk_read_bps,
            disk_write_bps,
            disk_temp_c: self.cached_disk_temp,
            fps,
            fan_rpms,
            power_rails,
            voltage_rails,
            clock_rails,
        };
        self.last_snapshot = snap.clone();
        snap
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_disk_does_not_read_as_a_busy_machine() {
        let s = Snapshot { cpu_pct: 12, ram_pct: 40, disk_pct: 97, ..Default::default() };
        assert_eq!(s.peak_pct(), 40);
    }

    #[test]
    fn usage_color_and_label_follow_thermal_ranges() {
        assert_eq!(usage_color_rgb(20), 0x22C55E);
        assert_eq!(usage_level_label(20), "Cool");
        assert_eq!(usage_color_rgb(55), 0x38BDF8);
        assert_eq!(usage_level_label(55), "Normal");
        assert_eq!(usage_color_rgb(76), 0xF59E0B);
        assert_eq!(usage_level_label(76), "Warm");
        assert_eq!(usage_color_rgb(92), 0xEF4444);
        assert_eq!(usage_level_label(92), "High");
    }

    #[test]
    fn temp_conversion_and_colors_are_accurate() {
        let c = kelvin_reading_to_celsius(3252.0, true).unwrap();
        assert!((c - 52.05).abs() < 0.1);
        assert_eq!(temp_color_rgb(48.0), 0x22C55E);
        assert_eq!(temp_color_rgb(62.0), 0x38BDF8);
        assert_eq!(temp_color_rgb(78.0), 0xF59E0B);
        assert_eq!(temp_color_rgb(90.0), 0xEF4444);
        assert_eq!(kelvin_reading_to_celsius(0.0, true), None);
    }

    #[test]
    fn cpu_split_and_formatters_work() {
        let (total, user, sys) = cpu_split_from_deltas(700, 800, 200);
        assert_eq!(total, 30);
        assert_eq!(user, 20);
        assert_eq!(sys, 10);
        assert_eq!(format_uptime(3 * 86_400 + 20 * 3_600 + 120), "3 days, 20 hours");
        assert_eq!(format_uptime(3_600 + 5 * 60), "1 hour, 5 mins");
        assert_eq!(format_bytes(5_700_000_000), "5.3 GB");
        assert_eq!(format_bytes(477 * 1024 * 1024), "477 MB");
    }

    #[test]
    fn live_sampler_smoke_test() {
        let mut s = Sampler::new();
        let snap = s.sample();
        assert!(snap.ram_total_gb > 0.0);
        assert!(snap.cpu_threads > 0);
        assert!(!snap.top_mem_procs.is_empty());
    }
}
