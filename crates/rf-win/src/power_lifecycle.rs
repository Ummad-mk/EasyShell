//! Process-wide sleep / Modern Standby / wake coordination for `rf-win` and `easydock`.
//!
//! Avoids post-wake thundering-herd stalls by exposing lock-free atomic sleep/wake state so
//! HyperGlass, PDH, NVML discrete-GPU telemetry, WinHTTP weather fetches, and Explorer IPC
//! can quiesce cleanly before suspend and resume on staggered non-blocking delays.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

static ORIGIN: LazyLock<Instant> = LazyLock::new(Instant::now);
static SUSPENDED: AtomicBool = AtomicBool::new(false);
/// Milliseconds since `ORIGIN` when the most recent OS resume event arrived (`0` = never resumed yet).
static LAST_RESUME_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    ORIGIN.elapsed().as_millis().max(1) as u64
}

/// Records OS suspend (`PBT_APMSUSPEND`) so background samplers, animations, and GPU capture pause immediately.
pub fn on_suspend() {
    SUSPENDED.store(true, Ordering::Release);
}

/// Records OS resume (`PBT_APMRESUMEAUTOMATIC` / `PBT_APMRESUMESUSPEND`) and starts the post-wake cooldown clock.
pub fn on_resume() {
    LAST_RESUME_MS.store(now_ms(), Ordering::Release);
    SUSPENDED.store(false, Ordering::Release);
}

/// True while the system is entering or inside OS suspend.
pub fn is_suspended() -> bool {
    SUSPENDED.load(Ordering::Acquire)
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

/// Fast non-blocking connectivity check before starting deferred post-wake HTTP refreshes (weather/updates).
pub fn has_internet() -> bool {
    NetworkInformation::GetInternetConnectionProfile()
        .ok()
        .and_then(|p| p.GetNetworkConnectivityLevel().ok())
        .map_or(true, |lvl| lvl == NetworkConnectivityLevel::InternetAccess)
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
        on_suspend();
        assert!(is_suspended());
        on_resume();
        assert!(!is_suspended());
        assert!(ms_since_resume().is_some());
        // Restore process-global wake state so parallel tests (e.g. `sysmon::live_sampler_smoke_test`) do not observe a fake resume window.
        LAST_RESUME_MS.store(0, Ordering::Release);
        SUSPENDED.store(false, Ordering::Release);
    }
}
