//! What the engine does differently in the first moments after the PC wakes. The display, the GPU driver and the desktop window
//! manager come back one after another; a capture opened too early fails or breaks, and a failure then used to turn the engine over to
//! Desktop Duplication, which copies the whole screen on every refresh, for the minutes until a session was tried again.

use std::time::{Duration, Instant};

/// No capture is opened for this long after a wake.
pub(super) const RESUME_SETTLE: Duration = Duration::from_millis(1_500);
/// For this long after a wake a capture that fails is tried again, never given up.
pub(super) const WAKE_GRACE: Duration = Duration::from_secs(60);

pub(super) fn settling(woke_at: Option<Instant>, now: Instant) -> bool {
    woke_at.is_some_and(|w| now.saturating_duration_since(w) < RESUME_SETTLE)
}

pub(super) fn in_grace(woke_at: Option<Instant>, now: Instant) -> bool {
    woke_at.is_some_and(|w| now.saturating_duration_since(w) < WAKE_GRACE)
}

/// The pause before the next try: 2 s at first, then 4 s, then 8 s.
pub(super) fn pause(woke_at: Option<Instant>, now: Instant) -> Duration {
    let awake = woke_at.map_or(Duration::ZERO, |w| now.saturating_duration_since(w));
    Duration::from_secs(if awake < Duration::from_secs(4) { 2 } else if awake < Duration::from_secs(12) { 4 } else { 8 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_after_a_wake_ends_and_the_grace_lasts_a_minute() {
        let w = Instant::now();
        let at = |ms| w + Duration::from_millis(ms);
        assert!(settling(Some(w), at(0)) && settling(Some(w), at(1_400)));
        assert!(!settling(Some(w), at(1_500)) && !settling(None, at(0)));
        assert!(in_grace(Some(w), at(59_000)) && !in_grace(Some(w), at(60_000)) && !in_grace(None, at(0)));
        assert_eq!([0, 5_000, 30_000].map(|ms| pause(Some(w), at(ms)).as_secs()), [2, 4, 8]);
    }
}
