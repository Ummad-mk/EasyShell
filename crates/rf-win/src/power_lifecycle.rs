//! Process-wide sleep / Modern Standby / display-off / session-lock coordination for `rf-win` and `easydock`.
//!
//! Avoids post-wake thundering-herd stalls and sleep battery drain by exposing lock-free atomic sleep/wake state so
//! HyperGlass, PDH, NVML discrete-GPU telemetry, WinHTTP weather fetches, hooks, and Explorer IPC
//! can quiesce cleanly before suspend (S3, Modern Standby S0ix, display off, or lock screen) and resume
//! on a single deduplicated, staggered recovery schedule.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

static ORIGIN: LazyLock<Instant> = LazyLock::new(Instant::now);
static OS_SUSPENDED: AtomicBool = AtomicBool::new(false);
static DISPLAY_OFF: AtomicBool = AtomicBool::new(false);
static SESSION_LOCKED: AtomicBool = AtomicBool::new(false);
/// Milliseconds since `ORIGIN` when the most recent OS resume event arrived (`0` = never resumed yet).
static LAST_RESUME_MS: AtomicU64 = AtomicU64::new(0);
/// Milliseconds since `ORIGIN` when the last `SystemEvent::Resumed` transition was emitted (debounces dual broadcasts).
static LAST_RESUME_EMIT_MS: AtomicU64 = AtomicU64::new(0);

const RESUME_DEBOUNCE_MS: u64 = 600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerTransition {
    None,
    Suspended,
    Resumed,
}

fn now_ms() -> u64 {
    ORIGIN.elapsed().as_millis().max(1) as u64
}

fn compute_suspended() -> bool {
    OS_SUSPENDED.load(Ordering::Acquire)
        || DISPLAY_OFF.load(Ordering::Acquire)
        || SESSION_LOCKED.load(Ordering::Acquire)
}

fn record_resume_emit(now: u64) -> bool {
    let prev = LAST_RESUME_EMIT_MS.load(Ordering::Acquire);
    if prev != 0 && now.saturating_sub(prev) < RESUME_DEBOUNCE_MS {
        return false;
    }
    LAST_RESUME_EMIT_MS.store(now, Ordering::Release);
    true
}

/// Records OS suspend (`PBT_APMSUSPEND`) and returns `true` when the process enters suspended state.
pub fn on_os_suspend() -> bool {
    let was = compute_suspended();
    OS_SUSPENDED.store(true, Ordering::Release);
    !was
}

/// Records OS resume (`PBT_APMRESUMEAUTOMATIC` / `PBT_APMRESUMESUSPEND`), clears OS suspend, and returns `true`
/// if the process is now awake and a deduplicated wake transition should be emitted.
pub fn on_os_resume() -> bool {
    let now = now_ms();
    LAST_RESUME_MS.store(now, Ordering::Release);
    OS_SUSPENDED.store(false, Ordering::Release);
    if compute_suspended() {
        return false;
    }
    record_resume_emit(now)
}

/// Updates display power state (`GUID_CONSOLE_DISPLAY_STATE` / `GUID_MONITOR_POWER_ON`) for Modern Standby (S0ix).
pub fn on_display_state(on: bool) -> PowerTransition {
    let was = compute_suspended();
    DISPLAY_OFF.store(!on, Ordering::Release);
    let now_susp = compute_suspended();
    if !was && now_susp {
        PowerTransition::Suspended
    } else if was && !now_susp {
        let now = now_ms();
        LAST_RESUME_MS.store(now, Ordering::Release);
        if record_resume_emit(now) {
            PowerTransition::Resumed
        } else {
            PowerTransition::None
        }
    } else {
        PowerTransition::None
    }
}

/// Updates Windows session lock state (`WTS_SESSION_LOCK` / `WTS_SESSION_UNLOCK`).
pub fn on_session_lock(locked: bool) -> PowerTransition {
    let was = compute_suspended();
    SESSION_LOCKED.store(locked, Ordering::Release);
    let now_susp = compute_suspended();
    if !was && now_susp {
        PowerTransition::Suspended
    } else if was && !now_susp {
        let now = now_ms();
        LAST_RESUME_MS.store(now, Ordering::Release);
        if record_resume_emit(now) {
            PowerTransition::Resumed
        } else {
            PowerTransition::None
        }
    } else {
        PowerTransition::None
    }
}

/// Records OS suspend (`PBT_APMSUSPEND`) so background samplers, animations, and GPU capture pause immediately.
pub fn on_suspend() {
    let _ = on_os_suspend();
}

/// Records OS resume (`PBT_APMRESUMEAUTOMATIC` / `PBT_APMRESUMESUSPEND`) and starts the post-wake cooldown clock.
pub fn on_resume() {
    let _ = on_os_resume();
}

/// True while the system is entering or inside OS suspend, display-off, Modern Standby, or locked session.
pub fn is_suspended() -> bool {
    compute_suspended()
}

/// Milliseconds elapsed since the last OS resume, or `None` if no resume has occurred in this session.
pub fn ms_since_resume() -> Option<u64> {
    let ts = LAST_RESUME_MS.load(Ordering::Acquire);
    (ts != 0).then(|| now_ms().saturating_sub(ts))
}

/// Pure test helper for elapsed wake-window math.
pub(crate) fn in_window(since_resume_ms: Option<u64>, window_ms: u64) -> bool {
    since_resume_ms.is_some_and(|elapsed| elapsed < window_ms)
}

/// True for the first `window_ms` milliseconds after waking from sleep/Modern Standby.
pub fn in_wake_window(window_ms: u64) -> bool {
    in_window(ms_since_resume(), window_ms)
}

/// Bounds synchronous cross-process timeouts (e.g. `SendMessageTimeoutW`) during the 8 s post-wake recovery window
/// so thawing `explorer.exe` / tray owners cannot freeze EasyShell threads for 4 seconds per call.
pub fn wake_timeout_ms(default_ms: u32) -> u32 {
    if is_suspended() {
        100
    } else if in_wake_window(8_000) {
        default_ms.min(250)
    } else {
        default_ms
    }
}

/// True when AC mains power is connected (or power status is unavailable, e.g. desktop workstation).
pub fn system_on_ac() -> bool {
    let mut st = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut st) }.is_err() {
        return true;
    }
    st.ACLineStatus != 0
}

/// D3cold guard for `nvml.dll` queries: never poll the discrete NVIDIA GPU while suspended, inside the first
/// `2,500 ms` post-wake window, or on DC battery unless a live thermal pane explicitly asks (`force_dgpu`)
/// and the wake grace period has cleared.
pub fn should_poll_nvml(force_dgpu: bool) -> bool {
    if is_suspended() || in_wake_window(2_500) {
        return false;
    }
    system_on_ac() || force_dgpu
}

/// Connectivity check before starting deferred post-wake HTTP refreshes (weather/updates).
/// Call from a background thread; fails closed while suspended or inside the 10 s wake window when NLA is unavailable.
pub fn has_internet() -> bool {
    if is_suspended() {
        return false;
    }
    crate::sysstatus::init_mta();
    match NetworkInformation::GetInternetConnectionProfile()
        .ok()
        .and_then(|p| p.GetNetworkConnectivityLevel().ok())
    {
        Some(lvl) => lvl == NetworkConnectivityLevel::InternetAccess,
        None => !in_wake_window(10_000),
    }
}

/// Recommended post-wake settle delay before touching heavy subsystems.
pub fn post_wake_remaining(target_ms: u64) -> Option<Duration> {
    if is_suspended() {
        return Some(Duration::from_millis(target_ms));
    }
    let elapsed = ms_since_resume()?;
    (elapsed < target_ms).then(|| Duration::from_millis(target_ms - elapsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn reset_test_globals() {
        LAST_RESUME_MS.store(0, Ordering::Release);
        LAST_RESUME_EMIT_MS.store(0, Ordering::Release);
        OS_SUSPENDED.store(false, Ordering::Release);
        DISPLAY_OFF.store(false, Ordering::Release);
        SESSION_LOCKED.store(false, Ordering::Release);
    }

    #[test]
    fn wake_window_checks_bounds_cleanly() {
        assert!(!in_window(None, 2_000));
        assert!(in_window(Some(0), 2_000));
        assert!(in_window(Some(1_999), 2_000));
        assert!(!in_window(Some(2_000), 2_000));
        assert!(!in_window(Some(10_000), 2_000));
    }

    #[test]
    fn suspend_and_resume_flip_lifecycle_state() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_test_globals();
        on_suspend();
        assert!(is_suspended());
        on_resume();
        assert!(!is_suspended());
        assert!(ms_since_resume().is_some());
        reset_test_globals();
    }

    #[test]
    fn modern_standby_display_and_lock_transitions_coalesce_resume() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_test_globals();
        assert_eq!(on_display_state(false), PowerTransition::Suspended);
        assert!(is_suspended());
        // Locking while display is already off stays suspended without double-emitting
        assert_eq!(on_session_lock(true), PowerTransition::None);
        assert!(is_suspended());
        // Display turning back on while session is still locked stays suspended
        assert_eq!(on_display_state(true), PowerTransition::None);
        assert!(is_suspended());
        // Unlocking wakes once
        assert_eq!(on_session_lock(false), PowerTransition::Resumed);
        assert!(!is_suspended());
        // Immediate duplicate OS resume broadcast is coalesced
        assert!(!on_os_resume());
        reset_test_globals();
    }
}
