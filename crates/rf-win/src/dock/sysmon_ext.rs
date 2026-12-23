//! Extended iStat Menus 7 telemetry readers for `sysmon.rs`:
//! - Network throughput Up/Down (`GetIfTable2`)
//! - Physical disk Read/Write throughput + iGPU 3D Utilization (`pdh.dll`, zero dGPU wake)
//! - NVMe / SATA drive temperature (`IOCTL_STORAGE_QUERY_PROPERTY`, `StorageDeviceTemperatureProperty`, non-admin)
//! - Live desktop/foreground frame-presentation FPS (`DwmGetCompositionTimingInfo`)
//! - Optional Tier-2 sensor bridges: HWiNFO64 Shared Memory (`Global\HWiNFO_SENS_SM2`) & LibreHardwareMonitor Web JSON (`127.0.0.1:8085`)

use std::ffi::c_void;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Memory::{FILE_MAP_READ, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile};
use windows::core::{PCSTR, PCWSTR, w};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SensorReading {
    pub name: String,
    pub value: f32,
    pub unit: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExternalSensors {
    pub temps: Vec<SensorReading>,
    pub fans: Vec<SensorReading>,
    pub powers: Vec<SensorReading>,
    pub voltages: Vec<SensorReading>,
    pub clocks: Vec<SensorReading>,
}

// ------------------------------------------------------------------ Network Up/Down (GetIfTable2)

pub struct NetIoReader {
    prev: Option<(u64, u64, Instant)>,
}

impl Default for NetIoReader {
    fn default() -> Self {
        Self::new()
    }
}

pub fn compute_bps_delta(prev_in: u64, prev_out: u64, cur_in: u64, cur_out: u64, dt_secs: f64) -> (u64, u64) {
    if !dt_secs.is_finite() || dt_secs <= 0.01 {
        return (0, 0);
    }
    let down = (cur_in.saturating_sub(prev_in) as f64 / dt_secs).round().max(0.0) as u64;
    let up = (cur_out.saturating_sub(prev_out) as f64 / dt_secs).round().max(0.0) as u64;
    (down, up)
}

impl NetIoReader {
    pub fn new() -> Self {
        let now = Instant::now();
        let prev = Self::read_totals().map(|(i, o)| (i, o, now));
        Self { prev }
    }

    fn read_totals() -> Option<(u64, u64)> {
        unsafe {
            let mut ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
            if GetIfTable2(&mut ptr).0 != 0 || ptr.is_null() {
                return None;
            }
            let table = &*ptr;
            let count = table.NumEntries as usize;
            let rows = std::slice::from_raw_parts(table.Table.as_ptr(), count);
            let mut in_oct = 0u64;
            let mut out_oct = 0u64;
            for r in rows {
                // Skip loopback (24) & down interfaces; aggregate physical + wireless hardware interfaces.
                if r.Type == 24 || r.OperStatus != IfOperStatusUp {
                    continue;
                }
                if r.InterfaceAndOperStatusFlags._bitfield & 0x01 == 0 {
                    // HardwareInterface bit not set (virtual filter/mux adapter): skip to avoid double-counting.
                    continue;
                }
                in_oct = in_oct.saturating_add(r.InOctets);
                out_oct = out_oct.saturating_add(r.OutOctets);
            }
            FreeMibTable(ptr.cast());
            Some((in_oct, out_oct))
        }
    }

    /// Returns `(down_bps, up_bps)`.
    pub fn sample(&mut self) -> (u64, u64) {
        let now = Instant::now();
        let Some((cur_in, cur_out)) = Self::read_totals() else {
            return (0, 0);
        };
        let res = match self.prev {
            Some((pi, po, t0)) => compute_bps_delta(pi, po, cur_in, cur_out, now.saturating_duration_since(t0).as_secs_f64()),
            None => (0, 0),
        };
        self.prev = Some((cur_in, cur_out, now));
        res
    }
}

// ------------------------------------------------------------------ NVMe / Storage Temperature (non-admin)

#[repr(C)]
struct StoragePropertyQuery {
    property_id: u32,
    query_type: u32,
    additional_parameters: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct StorageTempInfo {
    index: u16,
    temperature: i16,
    over_threshold: i16,
    under_threshold: i16,
    over_threshold_changeable: u8,
    under_threshold_changeable: u8,
    event_generated: u8,
    reserved0: u8,
    reserved1: u32,
}

#[repr(C)]
struct StorageTempDesc {
    version: u32,
    size: u32,
    critical_temperature: i16,
    warning_temperature: i16,
    info_count: u16,
    reserved0: [u8; 2],
    reserved1: [u32; 2],
    temp_info: [StorageTempInfo; 4],
}

pub fn read_nvme_temp_c() -> Option<f32> {
    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    unsafe {
        let h = CreateFileW(
            w!("\\\\.\\PhysicalDrive0"),
            0, // Attribute-only open succeeds without admin rights.
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
        .ok()?;
        let query = StoragePropertyQuery {
            property_id: 13, // StorageDeviceTemperatureProperty
            query_type: 0,   // PropertyStandardQuery
            additional_parameters: [0; 4],
        };
        let mut out: StorageTempDesc = std::mem::zeroed();
        let mut bytes = 0u32;
        let ok = DeviceIoControl(
            h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&query as *const StoragePropertyQuery).cast()),
            size_of::<StoragePropertyQuery>() as u32,
            Some((&mut out as *mut StorageTempDesc).cast()),
            size_of::<StorageTempDesc>() as u32,
            Some(&mut bytes),
            None,
        )
        .is_ok();
        let _ = CloseHandle(h);
        if !ok || out.info_count == 0 {
            return None;
        }
        let t = out.temp_info[0].temperature as f32;
        (1.0..=115.0).contains(&t).then_some(t)
    }
}

// ------------------------------------------------------------------ PDH Disk I/O + iGPU 3D Utilization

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
type FnPdhGetFormattedCounterValue = unsafe extern "system" fn(*mut c_void, u32, *mut u32, *mut PdhFmtCounterValue) -> u32;
type FnPdhGetFormattedCounterArrayW = unsafe extern "system" fn(*mut c_void, u32, *mut u32, *mut u32, *mut PdhFmtCounterValueItemW) -> u32;
type FnPdhCloseQuery = unsafe extern "system" fn(*mut c_void) -> u32;

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub struct PdhExtReader {
    query: *mut c_void,
    c_disk_read: *mut c_void,
    c_disk_write: *mut c_void,
    c_gpu: *mut c_void,
    collect: FnPdhCollectQueryData,
    get_val: FnPdhGetFormattedCounterValue,
    get_arr: FnPdhGetFormattedCounterArrayW,
    close: FnPdhCloseQuery,
}

impl Drop for PdhExtReader {
    fn drop(&mut self) {
        if !self.query.is_null() {
            unsafe { (self.close)(self.query) };
        }
    }
}

impl PdhExtReader {
    pub fn open() -> Option<Self> {
        let dll = wide_null("pdh.dll");
        let hmod = unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())).ok()? };
        let open_q: FnPdhOpenQueryW = unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"PdhOpenQueryW\0".as_ptr()))?) };
        let add_c: FnPdhAddEnglishCounterW = unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"PdhAddEnglishCounterW\0".as_ptr()))?) };
        let collect: FnPdhCollectQueryData = unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"PdhCollectQueryData\0".as_ptr()))?) };
        let get_val: FnPdhGetFormattedCounterValue =
            unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"PdhGetFormattedCounterValue\0".as_ptr()))?) };
        let get_arr: FnPdhGetFormattedCounterArrayW =
            unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"PdhGetFormattedCounterArrayW\0".as_ptr()))?) };
        let close: FnPdhCloseQuery = unsafe { std::mem::transmute(GetProcAddress(hmod, PCSTR(b"PdhCloseQuery\0".as_ptr()))?) };

        let mut query: *mut c_void = std::ptr::null_mut();
        if unsafe { open_q(std::ptr::null(), 0, &mut query) } != 0 || query.is_null() {
            return None;
        }
        let add = |path: &str| -> *mut c_void {
            let w = wide_null(path);
            let mut c = std::ptr::null_mut();
            let _ = unsafe { add_c(query, w.as_ptr(), 0, &mut c) };
            c
        };
        let c_disk_read = add(r"\PhysicalDisk(_Total)\Disk Read Bytes/sec");
        let c_disk_write = add(r"\PhysicalDisk(_Total)\Disk Write Bytes/sec");
        let c_gpu = add(r"\GPU Engine(*engtype_3D)\Utilization Percentage");
        unsafe { (collect)(query) };
        Some(Self {
            query,
            c_disk_read,
            c_disk_write,
            c_gpu,
            collect,
            get_val,
            get_arr,
            close,
        })
    }

    fn read_scalar(&self, c: *mut c_void) -> Option<f64> {
        if c.is_null() {
            return None;
        }
        let mut val = PdhFmtCounterValue { c_status: 0, _pad: 0, double_value: 0.0 };
        let code = unsafe { (self.get_val)(c, PDH_FMT_DOUBLE, std::ptr::null_mut(), &mut val) };
        (code == 0 && val.double_value.is_finite()).then_some(val.double_value.max(0.0))
    }

    fn read_gpu_3d_sum(&self) -> Option<u8> {
        if self.c_gpu.is_null() {
            return None;
        }
        let mut buf_bytes = 0u32;
        let mut item_count = 0u32;
        let first = unsafe { (self.get_arr)(self.c_gpu, PDH_FMT_DOUBLE, &mut buf_bytes, &mut item_count, std::ptr::null_mut()) };
        if first != PDH_MORE_DATA || buf_bytes == 0 || item_count == 0 {
            return None;
        }
        let mut buf = vec![0u8; buf_bytes as usize];
        let items_ptr = buf.as_mut_ptr().cast::<PdhFmtCounterValueItemW>();
        let ok = unsafe { (self.get_arr)(self.c_gpu, PDH_FMT_DOUBLE, &mut buf_bytes, &mut item_count, items_ptr) };
        if ok != 0 {
            return None;
        }
        let items = unsafe { std::slice::from_raw_parts(items_ptr, item_count as usize) };
        let sum: f64 = items
            .iter()
            .filter_map(|it| (it.fmt_value.c_status == 0 && it.fmt_value.double_value.is_finite()).then_some(it.fmt_value.double_value.max(0.0)))
            .sum();
        Some(sum.round().clamp(0.0, 100.0) as u8)
    }

    /// Returns `(disk_read_bps, disk_write_bps, igpu_3d_pct)`.
    pub fn sample(&self) -> (u64, u64, Option<u8>) {
        if unsafe { (self.collect)(self.query) } != 0 {
            return (0, 0, None);
        }
        let rd = self.read_scalar(self.c_disk_read).unwrap_or(0.0) as u64;
        let wr = self.read_scalar(self.c_disk_write).unwrap_or(0.0) as u64;
        let gpu = self.read_gpu_3d_sum();
        (rd, wr, gpu)
    }
}

// ------------------------------------------------------------------ DWM Present FPS counter

pub struct FpsReader {
    prev: Option<(u64, Instant)>,
}

impl Default for FpsReader {
    fn default() -> Self {
        Self::new()
    }
}

pub fn fps_from_frame_delta(prev_frames: u64, cur_frames: u64, dt_secs: f64) -> Option<u32> {
    if !dt_secs.is_finite() || dt_secs <= 0.05 || cur_frames < prev_frames {
        return None;
    }
    let fps = ((cur_frames - prev_frames) as f64 / dt_secs).round().clamp(0.0, 999.0) as u32;
    Some(fps)
}

impl FpsReader {
    pub fn new() -> Self {
        Self { prev: None }
    }

    pub fn sample(&mut self) -> Option<u32> {
        let mut info = DWM_TIMING_INFO {
            cbSize: size_of::<DWM_TIMING_INFO>() as u32,
            ..Default::default()
        };
        if unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut info) }.is_err() {
            return None;
        }
        let cur = info.cFramesDisplayed;
        let now = Instant::now();
        let out = self
            .prev
            .and_then(|(pf, pt)| fps_from_frame_delta(pf, cur, now.saturating_duration_since(pt).as_secs_f64()));
        self.prev = Some((cur, now));
        out
    }
}

// ------------------------------------------------------------------ Optional Tier-2 Sensor Bridges (HWiNFO & LHM)

#[repr(C, packed)]
struct HwInfoHeader {
    signature: u32,
    version: u32,
    revision: u32,
    poll_time: i64,
    offset_sensor: u32,
    size_sensor: u32,
    num_sensors: u32,
    offset_reading: u32,
    size_reading: u32,
    num_readings: u32,
}

#[repr(C, packed)]
struct HwInfoReading {
    reading_type: u32,
    sensor_index: u32,
    reading_id: u32,
    label_orig: [u8; 128],
    label_user: [u8; 128],
    unit: [u8; 16],
    value: f64,
    value_min: f64,
    value_max: f64,
    value_avg: f64,
}

fn cstr_trim(b: &[u8]) -> String {
    let len = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..len]).trim().to_string()
}

fn read_hwinfo_shm() -> Option<ExternalSensors> {
    unsafe {
        let map = OpenFileMappingW(FILE_MAP_READ.0, false, w!("Global\\HWiNFO_SENS_SM2")).ok()?;
        let view = MapViewOfFile(map, FILE_MAP_READ, 0, 0, 0);
        if view.Value.is_null() {
            let _ = CloseHandle(map);
            return None;
        }
        let base = view.Value as *const u8;
        let hdr = std::ptr::read_unaligned(base.cast::<HwInfoHeader>());
        // 'HWiS' in little endian (0x48576953 or 0x53695748)
        let sig = hdr.signature;
        let valid_sig = sig == 0x5369_5748 || sig == 0x4857_6953;
        let count = (hdr.num_readings as usize).min(256);
        let r_size = hdr.size_reading as usize;
        if !valid_sig || r_size < size_of::<HwInfoReading>() || hdr.offset_reading < size_of::<HwInfoHeader>() as u32 {
            let _ = UnmapViewOfFile(view);
            let _ = CloseHandle(map);
            return None;
        }
        let mut out = ExternalSensors::default();
        for i in 0..count {
            let ptr = base.add(hdr.offset_reading as usize + i * r_size);
            let r = std::ptr::read_unaligned(ptr.cast::<HwInfoReading>());
            let name = {
                let u = cstr_trim(&r.label_user);
                if u.is_empty() { cstr_trim(&r.label_orig) } else { u }
            };
            if name.is_empty() || !r.value.is_finite() {
                continue;
            }
            let unit = cstr_trim(&r.unit);
            let sr = SensorReading { name, value: r.value as f32, unit };
            match r.reading_type {
                1 => {
                    if (0.0..=130.0).contains(&sr.value) && out.temps.len() < 32 {
                        out.temps.push(sr);
                    }
                }
                2 if out.voltages.len() < 16 => out.voltages.push(sr),
                3 if out.fans.len() < 12 => out.fans.push(sr),
                5 if out.powers.len() < 16 => out.powers.push(sr),
                6 if out.clocks.len() < 16 => out.clocks.push(sr),
                _ => {}
            }
        }
        let _ = UnmapViewOfFile(view);
        let _ = CloseHandle(map);
        Some(out)
    }
}

fn read_lhm_http() -> Option<ExternalSensors> {
    static LAST_PROBE: std::sync::Mutex<Option<(std::time::Instant, bool)>> = std::sync::Mutex::new(None);
    if let Ok(g) = LAST_PROBE.lock()
        && let Some((at, up)) = *g
    {
        let cooldown = if up { Duration::from_secs(3) } else { Duration::from_secs(60) };
        if at.elapsed() < cooldown {
            return None;
        }
    }
    let addr: SocketAddr = "127.0.0.1:8085".parse().ok()?;
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(18)) else {
        if let Ok(mut g) = LAST_PROBE.lock() {
            *g = Some((std::time::Instant::now(), false));
        }
        return None;
    };
    if let Ok(mut g) = LAST_PROBE.lock() {
        *g = Some((std::time::Instant::now(), true));
    }
    let _ = stream.set_read_timeout(Some(Duration::from_millis(120)));
    stream.write_all(b"GET /data.json HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n").ok()?;
    let mut raw = Vec::with_capacity(64 * 1024);
    let _ = stream.take(512 * 1024).read_to_end(&mut raw);
    let body = String::from_utf8_lossy(&raw);
    let json_start = body.find("\r\n\r\n").map(|i| &body[i + 4..])?;
    parse_lhm_json(json_start)
}

pub fn parse_lhm_json(json: &str) -> Option<ExternalSensors> {
    let root: serde_json::Value = serde_json::from_str(json).ok()?;
    let mut out = ExternalSensors::default();
    fn parse_num_unit(val_str: &str) -> Option<(f32, String)> {
        let mut parts = val_str.split_whitespace();
        let num_raw = parts.next()?.replace(',', ".");
        let n = num_raw.parse::<f32>().ok()?;
        let unit = parts.next().unwrap_or("").to_string();
        n.is_finite().then_some((n, unit))
    }
    fn walk(node: &serde_json::Value, out: &mut ExternalSensors) {
        if let (Some(text), Some(val)) = (node.get("Text").and_then(|v| v.as_str()), node.get("Value").and_then(|v| v.as_str()))
            && !text.is_empty()
            && val != "Value"
            && let Some((num, unit)) = parse_num_unit(val)
        {
            let sr = SensorReading { name: text.to_string(), value: num, unit: unit.clone() };
            if (unit.contains("°C") || unit.eq_ignore_ascii_case("C")) && (0.0..=130.0).contains(&num) && out.temps.len() < 32 {
                out.temps.push(sr);
            } else if unit.eq_ignore_ascii_case("RPM") && out.fans.len() < 12 {
                out.fans.push(sr);
            } else if unit.eq_ignore_ascii_case("W") && out.powers.len() < 16 {
                out.powers.push(sr);
            } else if unit.eq_ignore_ascii_case("V") && out.voltages.len() < 16 {
                out.voltages.push(sr);
            } else if (unit.eq_ignore_ascii_case("MHz") || unit.eq_ignore_ascii_case("GHz")) && out.clocks.len() < 16 {
                out.clocks.push(sr);
            }
        }
        if let Some(children) = node.get("Children").and_then(|v| v.as_array()) {
            for ch in children {
                walk(ch, out);
            }
        }
    }
    walk(&root, &mut out);
    (!out.temps.is_empty() || !out.fans.is_empty() || !out.powers.is_empty()).then_some(out)
}

/// Probes optional external bridges (HWiNFO64 SharedMem first, then LibreHardwareMonitor localhost:8085).
pub fn read_optional_hw_sensors() -> Option<ExternalSensors> {
    read_hwinfo_shm().or_else(read_lhm_http)
}

#[cfg(test)]
mod tests {
    use super::{compute_bps_delta, fps_from_frame_delta, parse_lhm_json};

    #[test]
    fn computes_network_and_fps_deltas_safely() {
        assert_eq!(compute_bps_delta(1_000, 500, 101_000, 50_500, 1.0), (100_000, 50_000));
        assert_eq!(compute_bps_delta(500, 500, 100, 100, 1.0), (0, 0));
        assert_eq!(fps_from_frame_delta(1000, 1060, 1.0), Some(60));
        assert_eq!(fps_from_frame_delta(1060, 1000, 1.0), None);
    }

    #[test]
    fn parses_libre_hardware_monitor_sensor_tree() {
        let sample = r#"{
            "Text":"MyPC","Children":[
                {"Text":"CPU","Children":[
                    {"Text":"Core #0","Value":"41.5 °C"},
                    {"Text":"CPU Package","Value":"12.4 W"}
                ]},
                {"Text":"Chassis Fan","Value":"1240 RPM"}
            ]
        }"#;
        let ext = parse_lhm_json(sample).expect("parsed");
        assert_eq!(ext.temps[0].name, "Core #0");
        assert_eq!(ext.temps[0].value, 41.5);
        assert_eq!(ext.powers[0].value, 12.4);
        assert_eq!(ext.fans[0].value, 1240.0);
    }
}
