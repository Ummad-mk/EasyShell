//! The small switches of the control centre's row of quick buttons that have something to switch: Windows' dark mode, "keep the PC
//! awake" and the power mode. (The other buttons of that row only open a page or a panel of Windows.)
//!
//! Each write is the user's press and nothing else.
//!
//! * DARK MODE is the two values Windows' own Settings write ("Choose your mode": the apps' and the system's), followed by the
//!   broadcast that tells the running programs. One button for both, as macOS has it.
//! * KEEP AWAKE is `SetThreadExecutionState` (the screen stays on, the PC does not go to sleep by itself), which belongs to the
//!   thread that asked: a thread of its own holds it for as long as the button is lit and gives it back when it is pressed again.
//!   It is the dock's process that holds it, so it ends with the dock; nothing is written anywhere.
//! * THE POWER MODE (Settings > System > Power: best power efficiency, balanced, best performance) is the "overlay" of the active
//!   power plan. Its two calls are exports of `powrprof.dll` that Microsoft's headers do not declare, in every Windows since 10
//!   version 1709; they are looked up when first needed, so a Windows without them only has no such button. A power plan that
//!   has no overlays (High performance, Ultimate) answers the reading with an error, and the button is left out too.

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HLOCAL, HMODULE, LPARAM, LocalFree, WPARAM};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, GetSystemPowerStatus, SYSTEM_POWER_STATUS, SetThreadExecutionState};
use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};
use windows::core::{GUID, w};

// ------------------------------------------------------------------ dark mode

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

/// The two values of a mode, as Windows' own Settings write them (1 is light).
pub fn theme_values(dark: bool) -> [(&'static str, u32); 2] {
    let light = u32::from(!dark);
    [("AppsUseLightTheme", light), ("SystemUsesLightTheme", light)]
}

/// Whether programs are in dark mode now (no value: Windows' default, light).
pub fn is_dark() -> bool {
    windows_registry::CURRENT_USER.open(PERSONALIZE).ok().and_then(|k| k.get_u32("AppsUseLightTheme").ok()) == Some(0)
}

/// The user pressed the button: switches Windows to dark or to light, on a thread of its own (telling every program takes a
/// moment).
pub fn set_dark(dark: bool) {
    let spawned = std::thread::Builder::new().name("rf-theme".into()).spawn(move || {
        let Ok(key) = windows_registry::CURRENT_USER.create(PERSONALIZE) else {
            log::warn!("theme: the key could not be opened");
            return;
        };
        for (name, value) in theme_values(dark) {
            if let Err(e) = key.set_u32(name, value) {
                log::warn!("theme: {name} was not written: {e}");
            }
        }
        unsafe {
            // (what Windows' own Settings send; a program that does not answer is not waited for)
            let what = w!("ImmersiveColorSet");
            let _ = SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(what.as_ptr() as isize), SMTO_ABORTIFHUNG, 200, None);
        }
    });
    if let Err(e) = spawned {
        log::warn!("theme: the thread did not start: {e}");
    }
}

// ------------------------------------------------------------------ keep awake

/// How long a keep-awake session runs. A click on the coffee button uses the one chosen last
/// ([`preferred_span`]); the right-click menu picks one and starts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AwakeSpan {
    /// Until the button is pressed again, or the dock exits.
    Indefinite,
    /// A fixed stretch, then the hold ends by itself.
    Minutes(u16),
}

impl AwakeSpan {
    /// The menu, in the order it is drawn. Indefinite is the default.
    pub const CHOICES: [AwakeSpan; 8] = [
        AwakeSpan::Indefinite,
        AwakeSpan::Minutes(5),
        AwakeSpan::Minutes(10),
        AwakeSpan::Minutes(15),
        AwakeSpan::Minutes(30),
        AwakeSpan::Minutes(60),
        AwakeSpan::Minutes(120),
        AwakeSpan::Minutes(300),
    ];

    pub fn minutes(self) -> Option<u16> {
        match self {
            AwakeSpan::Indefinite => None,
            AwakeSpan::Minutes(m) => Some(m),
        }
    }

    /// The Turkish source string the menu shows (`easydock`'s `t!`).
    pub fn label(self) -> &'static str {
        match self {
            AwakeSpan::Indefinite => "Süresiz (Varsayılan)",
            AwakeSpan::Minutes(5) => "5 dakika",
            AwakeSpan::Minutes(10) => "10 dakika",
            AwakeSpan::Minutes(15) => "15 dakika",
            AwakeSpan::Minutes(30) => "30 dakika",
            AwakeSpan::Minutes(60) => "1 saat",
            AwakeSpan::Minutes(120) => "2 saat",
            AwakeSpan::Minutes(300) => "5 saat",
            AwakeSpan::Minutes(_) => "Süresiz (Varsayılan)",
        }
    }
}

/// The row a menu ticks: the session that is running, or, when the PC may sleep, the duration the next click will use.
pub fn checked_of(active: Option<AwakeSpan>, preferred: AwakeSpan) -> AwakeSpan {
    active.unwrap_or(preferred)
}

struct Session {
    tx: Sender<()>,
    span: AwakeSpan,
    epoch: u64,
    until: Option<Instant>,
    _flag: Option<Flag>,
}

/// The thread that holds the PC awake is told to let go by this sender being dropped.
static AWAKE: Mutex<Option<Session>> = Mutex::new(None);
/// What a plain click starts. The menu writes it; it is not saved.
static PREFERRED: Mutex<AwakeSpan> = Mutex::new(AwakeSpan::Indefinite);
static AWAKE_GEN: AtomicU64 = AtomicU64::new(0);

/// Exists while a session runs in any EasyShell process, so that the Hub shows what the dock holds.
struct Flag(isize);

impl Drop for Flag {
    fn drop(&mut self) {
        // SAFETY: the handle is this flag's own
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(windows::Win32::Foundation::HANDLE(self.0 as *mut _)) };
    }
}

const FLAG: windows::core::PCWSTR = windows::core::w!("Local\\EasyShellAwake");

fn raise_flag() -> Option<Flag> {
    // SAFETY: a named event nothing waits on; the name is a constant
    unsafe { windows::Win32::System::Threading::CreateEventW(None, true, false, FLAG) }.ok().map(|h| Flag(h.0 as isize))
}

pub fn awake_anywhere() -> bool {
    // SAFETY: opened and closed here
    unsafe { windows::Win32::System::Threading::OpenEventW(windows::Win32::System::Threading::SYNCHRONIZATION_SYNCHRONIZE, false, FLAG) }.map(|h| drop(Flag(h.0 as isize))).is_ok()
}

pub fn is_awake() -> bool {
    AWAKE.lock().map(|h| h.is_some()).unwrap_or(false)
}

/// The session that is running, if the screen is being held on.
pub fn active_span() -> Option<AwakeSpan> {
    AWAKE.lock().ok().and_then(|h| h.as_ref().map(|s| s.span))
}

/// The duration a click on the coffee button will use.
pub fn preferred_span() -> AwakeSpan {
    PREFERRED.lock().map(|p| *p).unwrap_or(AwakeSpan::Indefinite)
}

/// The menu row that carries the tick.
pub fn checked_span() -> AwakeSpan {
    checked_of(active_span(), preferred_span())
}

/// Milliseconds left in a timed session. `None` while the PC may sleep, or while the hold has no end.
pub fn remaining_ms() -> Option<u64> {
    let until = AWAKE.lock().ok().and_then(|h| h.as_ref().and_then(|s| s.until))?;
    Some(until.saturating_duration_since(Instant::now()).as_millis().min(u128::from(u64::MAX)) as u64)
}

/// The user pressed the button: holds the screen and the PC awake for [`preferred_span`], or lets go.
pub fn set_awake(on: bool) {
    if on {
        activate(preferred_span());
    } else {
        release();
    }
}

/// Starts a session for `span` and remembers it as what the next click uses. A session already running is replaced.
pub fn activate(span: AwakeSpan) {
    if let Ok(mut pref) = PREFERRED.lock() {
        *pref = span;
    }
    release();
    let (tx, rx) = channel::<()>();
    let epoch = AWAKE_GEN.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
    let until = span.minutes().map(|m| Instant::now() + Duration::from_secs(u64::from(m) * 60));
    {
        let Ok(mut hold) = AWAKE.lock() else { return };
        *hold = Some(Session { tx, span, epoch, until, _flag: raise_flag() });
    }
    let wait = span.minutes().map(|m| Duration::from_secs(u64::from(m) * 60));
    let spawned = std::thread::Builder::new().name("rf-awake".into()).spawn(move || unsafe {
        SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
        let expired = match wait {
            None => {
                let _ = rx.recv();
                false
            }
            Some(d) => matches!(rx.recv_timeout(d), Err(std::sync::mpsc::RecvTimeoutError::Timeout)),
        };
        // (this thread's request only: a newer session's thread keeps its own)
        SetThreadExecutionState(ES_CONTINUOUS);
        if expired && let Ok(mut hold) = AWAKE.lock() && hold.as_ref().is_some_and(|s| s.epoch == epoch) {
            *hold = None;
        }
    });
    if let Err(e) = spawned {
        log::warn!("awake: the thread did not start: {e}");
        release();
    }
}

fn release() {
    if let Ok(mut hold) = AWAKE.lock() {
        *hold = None;
    }
}

// ------------------------------------------------------------------ the power mode

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerMode {
    Efficiency,
    Balanced,
    Performance,
}

const EFFICIENCY: GUID = GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a);
const PERFORMANCE: GUID = GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238);
const BALANCED_SCHEME: GUID = GUID::from_u128(0x381b4222_f694_41f0_9685_ff5bb260df2e);
const HIGH_PERF_SCHEME: GUID = GUID::from_u128(0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c);
const POWER_SAVER_SCHEME: GUID = GUID::from_u128(0xa1841308_3541_4fab_bc81_f71556f20b4a);
const ULTIMATE_PERF_SCHEME: GUID = GUID::from_u128(0xe9a42b02_d5df_448d_aa00_03f14749eb61);

const POWER_GRACE_MS: u64 = 1_500;

///Snapshot of Windows' actual overlay, effective overlay, and battery-saver state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerStatus {
    pub mode: Option<PowerMode>,
    pub effective: Option<PowerMode>,
    pub energy_saver: bool,
}

/// The mode an overlay is. The plan with no overlay over it is "balanced"; an overlay this does not know (older Windows had a
/// fourth between two of these) is shown as balanced too, and a press from there goes on to "performance".
pub fn mode_of(overlay: &GUID) -> PowerMode {
    if *overlay == EFFICIENCY {
        PowerMode::Efficiency
    } else if *overlay == PERFORMANCE {
        PowerMode::Performance
    } else {
        PowerMode::Balanced
    }
}

pub fn overlay_of(mode: PowerMode) -> GUID {
    match mode {
        PowerMode::Efficiency => EFFICIENCY,
        PowerMode::Balanced => GUID::zeroed(),
        PowerMode::Performance => PERFORMANCE,
    }
}

/// Classic fallback scheme interpretation when Windows is not on the Balanced overlay base plan.
pub fn mode_of_scheme(scheme: &GUID) -> Option<PowerMode> {
    if *scheme == HIGH_PERF_SCHEME || *scheme == ULTIMATE_PERF_SCHEME {
        Some(PowerMode::Performance)
    } else if *scheme == POWER_SAVER_SCHEME {
        Some(PowerMode::Efficiency)
    } else if *scheme == BALANCED_SCHEME {
        Some(PowerMode::Balanced)
    } else {
        None
    }
}

/// Direct 1-button toggle between Balanced and Best Performance (if currently in Efficiency, jumps to Performance).
pub fn next_balanced_performance(now: PowerMode) -> PowerMode {
    match now {
        PowerMode::Performance => PowerMode::Balanced,
        PowerMode::Balanced | PowerMode::Efficiency => PowerMode::Performance,
    }
}

/// What a press on the 3-way cycle goes to: balanced, performance, efficiency, and round again.
pub fn next_mode(now: PowerMode) -> PowerMode {
    match now {
        PowerMode::Balanced => PowerMode::Performance,
        PowerMode::Performance => PowerMode::Efficiency,
        PowerMode::Efficiency => PowerMode::Balanced,
    }
}

type OverlayGetFn = unsafe extern "system" fn(*mut GUID) -> u32;
type OverlaySetFn = unsafe extern "system" fn(*const GUID) -> u32;
type SchemeGetFn = unsafe extern "system" fn(*mut core::ffi::c_void, *mut *mut GUID) -> u32;
type SchemeSetFn = unsafe extern "system" fn(*mut core::ffi::c_void, *const GUID) -> u32;

struct PowrProf {
    get_actual: Option<OverlayGetFn>,
    get_effective: Option<OverlayGetFn>,
    set_overlay: Option<OverlaySetFn>,
    get_scheme: Option<SchemeGetFn>,
    set_scheme: Option<SchemeSetFn>,
}

fn powrprof() -> Option<&'static PowrProf> {
    static CELL: OnceLock<Option<PowrProf>> = OnceLock::new();
    CELL.get_or_init(|| unsafe {
        let lib: HMODULE = LoadLibraryW(w!("powrprof.dll")).ok()?;
        macro_rules! proc {
            ($name:literal, $ty:ty) => {
                GetProcAddress(lib, windows::core::PCSTR($name.as_ptr().cast()))
                    .map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(f))
            };
        }
        Some(PowrProf {
            get_actual: proc!(c"PowerGetActualOverlayScheme", OverlayGetFn),
            get_effective: proc!(c"PowerGetEffectiveOverlayScheme", OverlayGetFn),
            set_overlay: proc!(c"PowerSetActiveOverlayScheme", OverlaySetFn),
            get_scheme: proc!(c"PowerGetActiveScheme", SchemeGetFn),
            set_scheme: proc!(c"PowerSetActiveScheme", SchemeSetFn),
        })
    })
    .as_ref()
}

/// Serializes power writes and preserves the user's chosen state during a brief 1.5s settle window so
/// asynchronous background polls never snap the button back before Windows propagates the change.
static POWER_IO: Mutex<Option<(PowerMode, Instant)>> = Mutex::new(None);

fn active_scheme(p: &PowrProf) -> Option<GUID> {
    let f = p.get_scheme?;
    let mut ptr: *mut GUID = core::ptr::null_mut();
    let code = unsafe { f(core::ptr::null_mut(), &mut ptr) };
    if code != 0 || ptr.is_null() {
        return None;
    }
    let g = unsafe { *ptr };
    let _ = unsafe { LocalFree(Some(HLOCAL(ptr.cast()))) };
    Some(g)
}

fn read_overlay(f: Option<OverlayGetFn>) -> Option<PowerMode> {
    let f = f?;
    let mut overlay = GUID::zeroed();
    (unsafe { f(&mut overlay) } == 0).then(|| mode_of(&overlay))
}

pub fn is_energy_saver_active() -> bool {
    let mut sps = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut sps) }.is_ok() && sps.SystemStatusFlag != 0
}

pub fn is_power_pending() -> bool {
    let Ok(g) = POWER_IO.lock() else { return false };
    g.is_some_and(|(_, at)| at.elapsed() < Duration::from_millis(POWER_GRACE_MS))
}

/// Full power status including user-selected mode, OS-effective overlay, and Windows Energy Saver override.
pub fn power_status() -> PowerStatus {
    let energy_saver = is_energy_saver_active();
    let pending = POWER_IO
        .lock()
        .ok()
        .and_then(|g| (*g).filter(|(_, at)| at.elapsed() < Duration::from_millis(POWER_GRACE_MS)))
        .map(|(m, _)| m);
    if let Some(m) = pending {
        return PowerStatus { mode: Some(m), effective: Some(m), energy_saver };
    }
    let Some(p) = powrprof() else {
        return PowerStatus { mode: None, effective: None, energy_saver };
    };
    let effective = read_overlay(p.get_effective);
    let actual = read_overlay(p.get_actual);
    let scheme_mode = active_scheme(p).and_then(|s| mode_of_scheme(&s));
    let mode = match scheme_mode {
        // If an explicit classic High/PowerSaver plan is active, prefer its exact semantics;
        // on Balanced, Windows uses overlays (Actual first so Energy Saver doesn't spoof Balanced).
        Some(PowerMode::Performance | PowerMode::Efficiency) => scheme_mode,
        _ => actual.or(effective).or(scheme_mode),
    };
    PowerStatus { mode, effective: effective.or(mode), energy_saver }
}

/// The power mode now; `None` where Windows has none to tell (see the module docs).
pub fn power_mode() -> Option<PowerMode> {
    power_status().mode
}

/// The user pressed the button: asks Windows for that power mode reliably, switching back to Balanced base plan if
/// an OEM/classic non-overlay plan blocked overlay writes, then reads back to verify.
pub fn set_power_mode(mode: PowerMode) -> bool {
    let Some(p) = powrprof() else { return false };
    let Ok(mut guard) = POWER_IO.lock() else { return false };
    let overlay = overlay_of(mode);
    let mut ok = false;

    if let Some(set_overlay) = p.set_overlay {
        let mut code = unsafe { set_overlay(&overlay) };
        if code != 0
            && let Some(set_scheme) = p.set_scheme
            && active_scheme(p) != Some(BALANCED_SCHEME)
        {
            // Non-Balanced schemes reject overlay calls (ERROR_NOT_SUPPORTED / ERROR_FILE_NOT_FOUND): switch base to Balanced and retry.
            if unsafe { set_scheme(core::ptr::null_mut(), &BALANCED_SCHEME) } == 0 {
                code = unsafe { set_overlay(&overlay) };
            }
        }
        ok = code == 0;
        if !ok {
            log::warn!("power mode: overlay call returned {code} for {mode:?}");
        }
    }

    if !ok && let Some(set_scheme) = p.set_scheme {
        let fallback_scheme = match mode {
            PowerMode::Performance => HIGH_PERF_SCHEME,
            PowerMode::Efficiency => POWER_SAVER_SCHEME,
            PowerMode::Balanced => BALANCED_SCHEME,
        };
        let code = unsafe { set_scheme(core::ptr::null_mut(), &fallback_scheme) };
        ok = code == 0;
        if !ok {
            log::warn!("power mode: fallback scheme write failed ({code}) for {mode:?}");
        }
    }

    if ok {
        std::thread::sleep(Duration::from_millis(12));
        *guard = Some((mode, Instant::now()));
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_mode_is_the_two_values_windows_writes() {
        assert_eq!(theme_values(true), [("AppsUseLightTheme", 0), ("SystemUsesLightTheme", 0)]);
        assert_eq!(theme_values(false), [("AppsUseLightTheme", 1), ("SystemUsesLightTheme", 1)]);
    }

    #[test]
    fn the_menu_ticks_the_session_that_is_running_and_otherwise_the_next_click() {
        assert_eq!(checked_of(None, AwakeSpan::Indefinite), AwakeSpan::Indefinite);
        assert_eq!(checked_of(Some(AwakeSpan::Minutes(30)), AwakeSpan::Indefinite), AwakeSpan::Minutes(30));
        assert_eq!(AwakeSpan::CHOICES[0], AwakeSpan::Indefinite);
        let labels: Vec<&str> = AwakeSpan::CHOICES.iter().map(|s| s.label()).collect();
        assert_eq!(labels.len(), 8);
        assert!(labels.iter().all(|l| !l.is_empty()));
        assert_eq!(labels.iter().collect::<std::collections::HashSet<_>>().len(), labels.len());
    }

    #[test]
    fn the_pc_is_held_awake_while_asked_and_let_go_after() {
        assert!(!is_awake());
        set_awake(true);
        assert!(is_awake());
        // (asked again: still one hold)
        set_awake(true);
        assert!(is_awake());
        set_awake(false);
        assert!(!is_awake());
        set_awake(false);
        assert!(!is_awake());
    }

    #[test]
    fn the_power_modes_are_three_overlays_and_a_press_goes_round_them() {
        for m in [PowerMode::Efficiency, PowerMode::Balanced, PowerMode::Performance] {
            assert_eq!(mode_of(&overlay_of(m)), m);
        }
        assert_eq!(overlay_of(PowerMode::Balanced), GUID::zeroed());
        // an overlay nobody here knows is shown as balanced
        assert_eq!(mode_of(&GUID::from_u128(0x3af9b8d9_7c97_431d_ad78_34a8bfea439f)), PowerMode::Balanced);
        let mut m = PowerMode::Balanced;
        let mut seen = Vec::new();
        for _ in 0..3 {
            m = next_mode(m);
            seen.push(m);
        }
        assert_eq!(seen, [PowerMode::Performance, PowerMode::Efficiency, PowerMode::Balanced]);
        assert_eq!(next_balanced_performance(PowerMode::Balanced), PowerMode::Performance);
        assert_eq!(next_balanced_performance(PowerMode::Performance), PowerMode::Balanced);
        assert_eq!(next_balanced_performance(PowerMode::Efficiency), PowerMode::Performance);
        assert_eq!(mode_of_scheme(&HIGH_PERF_SCHEME), Some(PowerMode::Performance));
        assert_eq!(mode_of_scheme(&POWER_SAVER_SCHEME), Some(PowerMode::Efficiency));
        assert_eq!(mode_of_scheme(&BALANCED_SCHEME), Some(PowerMode::Balanced));
    }

    /// On the PC it is run on, by hand: what Windows says (nothing is changed).
    #[test]
    #[ignore = "reads the theme and the power mode of the PC it runs on; run by hand"]
    fn what_this_pc_says() {
        let st = power_status();
        println!("dark {} power status {:?}", is_dark(), st);
    }
}
