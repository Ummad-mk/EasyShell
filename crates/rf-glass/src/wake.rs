//! What the engine does differently in the first moments after the PC wakes. The display, the GPU driver and the desktop window
//! manager come back one after another; a capture opened too early fails or breaks, and a failure then used to turn the engine over to
//! Desktop Duplication, which copies the whole screen on every refresh, for the minutes until a session was tried again.

use std::time::{Duration, Instant};

/// No capture is opened for this long after a wake.
pub(super) const RESUME_SETTLE: Duration = Duration::from_millis(1_500);
pub(super) fn settling(woke_at: Option<Instant>, now: Instant) -> bool {
    woke_at.is_some_and(|w| now.saturating_duration_since(w) < RESUME_SETTLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_after_a_wake_ends() {
        let w = Instant::now();
        let at = |ms| w + Duration::from_millis(ms);
        assert!(settling(Some(w), at(0)) && settling(Some(w), at(1_400)));
        assert!(!settling(Some(w), at(1_500)) && !settling(None, at(0)));
    }
}
