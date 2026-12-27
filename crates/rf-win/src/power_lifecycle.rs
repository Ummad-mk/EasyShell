//! Process-wide sleep / Modern Standby / display-off / session-lock coordination for `rf-win` and `easydock`.
//!
//! Avoids post-wake thundering-herd stalls and sleep battery drain by exposing lock-free atomic sleep/wake state so
//! HyperGlass, PDH, NVML discrete-GPU telemetry, WinHTTP weather fetches, hooks, and Explorer IPC
//! can quiesce cleanly before suspend (S3, Modern Standby S0ix, display off, or lock screen) and resume
//! on a single deduplicated, staggered recovery schedule.

use std::sync::{Condvar, LazyLock, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::time::{Duration, Instant};

use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadInformation, THREAD_POWER_THROTTLING_CURRENT_VERSION,
    THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE, ThreadPowerThrottling,
};

static ORIGIN: LazyLock<Instant> = LazyLock::new(Instant::now);
static OS_SUSPENDED: AtomicBool = AtomicBool::new(false);
static DISPLAY_OFF: AtomicBool = AtomicBool::new(false);
static SESSION_LOCKED: AtomicBool = AtomicBool::new(false);
/// Cached power source + Windows Energy Saver state (`0 = uninitialized`, `1 = AC`, `2 = Battery`, `3 = EnergySaver`).
static POWER_TIER: AtomicU8 = AtomicU8::new(0);
/// Condvar signaled whenever the system wakes from suspend/display-off/lock so idle waiters don't spin-poll.
static WAKE_SIGNAL: LazyLock<(Mutex<u64>, Condvar)> = LazyLock::new(|| (Mutex::new(0), Condvar::new()));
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

/// A new suspension: the next wake is a new event, however soon it comes. (The pause below is only for the two broadcasts one
/// wake sends; a second sleep within it lost its wake, and everything that had paused stayed paused.)
fn entered_suspend() {
    LAST_RESUME_EMIT_MS.store(0, Ordering::Release);
}

fn record_resume_emit(now: u64) -> bool {
    let prev = LAST_RESUME_EMIT_MS.load(Ordering::Acquire);
    if prev != 0 && now.saturating_sub(prev) < RESUME_DEBOUNCE_MS {
        return false;
    }
    LAST_RESUME_EMIT_MS.store(now, Ordering::Release);
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerTier {
    Ac = 1,
    Battery = 2,
    EnergySaver = 3,
}

fn notify_wake_waiters() {
    let (lock, cvar) = &*WAKE_SIGNAL;
    if let Ok(mut epoch) = lock.lock() {
        *epoch = epoch.wrapping_add(1);
        cvar.notify_all();
    }
    let sleepers = SLEEPERS.lock().map(|mut s| std::mem::take(&mut *s)).unwrap_or_default();
    for sleeper in sleepers {
        sleeper.wake();
    }
}

/// The loops waiting in [`resumed`].
static SLEEPERS: Mutex<Vec<std::task::Waker>> = Mutex::new(Vec::new());

/// For a loop on an executor: done when the PC is awake, its screen on and unlocked, and at once when it already is. No timer
/// runs while it waits, so a locked PC is left alone.
pub async fn resumed() {
    std::future::poll_fn(|cx| {
        // (asked under the list's lock: a wake that comes right after finds the waker in the list)
        if let Ok(mut sleepers) = SLEEPERS.lock()
            && is_suspended()
        {
            sleepers.push(cx.waker().clone());
            return std::task::Poll::Pending;
        }
        std::task::Poll::Ready(())
    })
    .await
}

/// Records OS suspend (`PBT_APMSUSPEND`) and returns `true` when the process enters suspended state.
pub fn on_os_suspend() -> bool {
    let was = compute_suspended();
    OS_SUSPENDED.store(true, Ordering::Release);
    entered_suspend();
    !was
}

/// Records OS resume (`PBT_APMRESUMEAUTOMATIC` / `PBT_APMRESUMESUSPEND`), clears OS suspend, and returns `true`
/// if the process is now awake and a deduplicated wake transition should be emitted.
pub fn on_os_resume() -> bool {
    OS_SUSPENDED.store(false, Ordering::Release);
    if compute_suspended() {
        return false;
    }
    let now = now_ms();
    if !record_resume_emit(now) {
        return false;
    }
    LAST_RESUME_MS.store(now, Ordering::Release);
    notify_wake_waiters();
    true
}

/// Updates display power state (`GUID_CONSOLE_DISPLAY_STATE` / `GUID_MONITOR_POWER_ON`) for Modern Standby (S0ix).
pub fn on_display_state(on: bool) -> PowerTransition {
    let was = compute_suspended();
    DISPLAY_OFF.store(!on, Ordering::Release);
    let now_susp = compute_suspended();
    if !was && now_susp {
        entered_suspend();
        PowerTransition::Suspended
    } else if was && !now_susp {
        let now = now_ms();
        LAST_RESUME_MS.store(now, Ordering::Release);
        notify_wake_waiters();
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
        entered_suspend();
        PowerTransition::Suspended
    } else if was && !now_susp {
        let now = now_ms();
        LAST_RESUME_MS.store(now, Ordering::Release);
        notify_wake_waiters();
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

/// For a worker that was woken while the PC sleeps or is locked: waits for the wake (and a moment more, so that not everything
/// reads at once), then lets the worker go on and read. Without this the change that came in meanwhile was thrown away and the
/// old value stayed on screen.
pub fn hold_while_suspended() {
    if !is_suspended() {
        return;
    }
    while is_suspended() {
        wait_while_suspended(Duration::from_secs(60));
    }
    std::thread::sleep(Duration::from_millis(2_500));
}

/// Records the individual gates so a missing UI wake can be traced to its source.
pub(crate) fn log_transition(event: &str) {
    log::info!(
        "power: {event}; suspend={} display_off={} locked={}",
        OS_SUSPENDED.load(Ordering::Acquire),
        DISPLAY_OFF.load(Ordering::Acquire),
        SESSION_LOCKED.load(Ordering::Acquire)
    );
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
        default_ms.min(100)
    } else if in_wake_window(8_000) {
        default_ms.min(250)
    } else {
        default_ms
    }
}

/// Refreshes cached AC/Battery/Energy-Saver power tier via `GetSystemPowerStatus`.
pub fn refresh_power_tier() -> PowerTier {
    let mut st = SYSTEM_POWER_STATUS::default();
    let tier = if unsafe { GetSystemPowerStatus(&mut st) }.is_err() {
        PowerTier::Ac
    } else if (st.SystemStatusFlag & 1) != 0 {
        PowerTier::EnergySaver
    } else if st.ACLineStatus == 0 {
        PowerTier::Battery
    } else {
        PowerTier::Ac
    };
    POWER_TIER.store(tier as u8, Ordering::Release);
    tier
}

/// Lock-free current power tier (`Ac`, `Battery`, or `EnergySaver`).
pub fn power_tier() -> PowerTier {
    match POWER_TIER.load(Ordering::Acquire) {
        1 => PowerTier::Ac,
        2 => PowerTier::Battery,
        3 => PowerTier::EnergySaver,
        _ => refresh_power_tier(),
    }
}

/// True when AC mains power is connected (or power status is unavailable, e.g. desktop workstation).
pub fn system_on_ac() -> bool {
    power_tier() == PowerTier::Ac
}

/// True when Windows Energy Saver is active.
pub fn is_energy_saver() -> bool {
    power_tier() == PowerTier::EnergySaver
}

/// Selects a polling/animation interval scaled by the current power tier without changing features or visuals.
pub fn tier_duration(ac: Duration, battery: Duration, energy_saver: Duration) -> Duration {
    match power_tier() {
        PowerTier::Ac => ac,
        PowerTier::Battery => battery,
        PowerTier::EnergySaver => energy_saver,
    }
}

/// Marks the current background worker thread with Windows EcoQoS (`THREAD_POWER_THROTTLING_EXECUTION_SPEED`)
/// so background watchers schedule onto efficiency cores and avoid boosting CPU P-states.
pub fn apply_eco_qos() {
    let state = THREAD_POWER_THROTTLING_STATE {
        Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
    };
    unsafe {
        let _ = SetThreadInformation(
            GetCurrentThread(),
            ThreadPowerThrottling,
            (&raw const state).cast(),
            std::mem::size_of::<THREAD_POWER_THROTTLING_STATE>() as u32,
        );
    }
}

/// Blocks up to `timeout` (or indefinitely while `is_suspended()` up to `max_suspend_wait`), waking early
/// as soon as the OS exits suspend / display-off / session lock.
pub fn wait_while_suspended(max_wait: Duration) {
    let (lock, cvar) = &*WAKE_SIGNAL;
    let Ok(guard) = lock.lock() else {
        std::thread::sleep(max_wait);
        return;
    };
    if !is_suspended() {
        return;
    }
    let epoch = *guard;
    let _ = cvar.wait_timeout_while(guard, max_wait, |cur| *cur == epoch && is_suspended());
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

/// What comes back after a wake, and when (PLAN.md 3.7). One table, so that the heavy things start one after another instead of all
/// asking Windows at once. A loop that waits asks `in_wake_window(Wake::X.ms())`. (The glass engine, in `rf-glass`, opens its
/// screen capture at 1.5 s, before `Glass` draws from it.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake {
    /// The brightness behind the glass.
    Tone,
    /// Monitors, work areas, clock: the one layout pass.
    Layout,
    /// The volume pop-up's watch.
    Volume,
    /// Network, sound, battery.
    Status,
    /// The islands' glass.
    Glass,
    /// Processor, memory, sound bars.
    Meters,
    /// The bar's and the dock's own contents.
    Bar,
    /// Desktop widgets and the drawer.
    Widgets,
    /// Recycle Bin, Bluetooth.
    Places,
    /// What asks the internet.
    Web,
    /// The keyboard hooks' check.
    Keys,
    /// The other programs' tray icons.
    Tray,
}

impl Wake {
    pub const ORDER: [Wake; 12] = [Wake::Tone, Wake::Layout, Wake::Volume, Wake::Status, Wake::Glass, Wake::Meters, Wake::Bar, Wake::Widgets, Wake::Places, Wake::Web, Wake::Keys, Wake::Tray];

    /// Milliseconds after the wake.
    pub const fn ms(self) -> u64 {
        match self {
            Wake::Tone => 700,
            Wake::Layout => 800,
            Wake::Volume => 1_200,
            Wake::Status => 1_500,
            Wake::Glass => 1_800,
            Wake::Meters => 2_100,
            Wake::Bar => 2_500,
            Wake::Widgets => 2_800,
            Wake::Places => 3_100,
            Wake::Web => 3_500,
            Wake::Keys => 4_000,
            Wake::Tray => 8_000,
        }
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

    #[test]
    fn the_things_that_come_back_after_a_wake_come_one_after_another() {
        assert!(Wake::ORDER.windows(2).all(|w| w[0].ms() + 100 <= w[1].ms()));
    }

    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn a_loop_waiting_for_the_unlock_is_woken_by_it() {
        use std::future::Future as _;
        struct Woken(std::sync::atomic::AtomicBool);
        impl std::task::Wake for Woken {
            fn wake(self: std::sync::Arc<Self>) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let woken = std::sync::Arc::new(Woken(Default::default()));
        let waker = std::task::Waker::from(woken.clone());
        let mut cx = std::task::Context::from_waker(&waker);
        super::on_session_lock(true);
        let mut wait = std::pin::pin!(super::resumed());
        assert!(wait.as_mut().poll(&mut cx).is_pending());
        super::on_session_lock(false);
        assert!(woken.0.load(std::sync::atomic::Ordering::SeqCst));
        assert!(wait.as_mut().poll(&mut cx).is_ready());
    }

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
    fn a_second_sleep_right_after_a_wake_still_wakes() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_test_globals();
        for _ in 0..2 {
            assert_eq!(on_display_state(false), PowerTransition::Suspended);
            assert_eq!(on_display_state(true), PowerTransition::Resumed);
        }
        assert!(on_os_suspend());
        assert!(on_os_resume());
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
        // A second broadcast must keep the same recovery clock.
        let resume_at = LAST_RESUME_MS.load(Ordering::Acquire);
        assert!(!on_os_resume());
        assert_eq!(LAST_RESUME_MS.load(Ordering::Acquire), resume_at);
        reset_test_globals();
    }
}
