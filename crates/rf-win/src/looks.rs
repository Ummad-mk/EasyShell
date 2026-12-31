//! Mark-gated idle polling helpers to avoid redundant OS queries when nothing changed.

use std::time::{Duration, Instant};

const FOLLOWUP_CHECKS: u32 = 2;
const SAFETY_POLL_AFTER: u32 = 40;

/// Tracks a cheap change-mark `M`. Polls immediately on change, follows up briefly for settling,
/// and skips redundant checks up to `SAFETY_POLL_AFTER` turns when unchanged.
pub struct ChangeGate<M> {
    last_mark: Option<M>,
    followups: u32,
    skipped: u32,
}

impl<M> Default for ChangeGate<M> {
    fn default() -> Self {
        Self { last_mark: None, followups: 0, skipped: 0 }
    }
}

impl<M: PartialEq> ChangeGate<M> {
    /// Returns `true` when the caller should perform the underlying OS/disk read.
    pub fn should_poll(&mut self, mark: Option<M>) -> bool {
        if mark.is_none() || mark != self.last_mark {
            self.last_mark = mark;
            self.followups = FOLLOWUP_CHECKS;
            self.skipped = 0;
            return true;
        }
        if self.followups > 0 {
            self.followups -= 1;
            self.skipped = 0;
            return true;
        }
        if self.skipped < SAFETY_POLL_AFTER {
            self.skipped += 1;
            return false;
        }
        self.skipped = 0;
        true
    }

    /// Requests one extra follow-up poll on the next turn.
    pub fn nudge(&mut self) {
        self.followups = self.followups.max(1);
    }
}

/// Rate-limits an expensive query that may itself mutate the observed mark.
pub struct CooldownGate<M> {
    last_run: Option<(Instant, bool)>,
    mark_after: Option<M>,
    min_interval: Duration,
    blind_interval: Duration,
    settle_window: Duration,
}

impl<M> CooldownGate<M> {
    pub fn new(min_interval: Duration, blind_interval: Duration, settle_window: Duration) -> Self {
        Self { last_run: None, mark_after: None, min_interval, blind_interval, settle_window }
    }
}

impl<M: PartialEq> CooldownGate<M> {
    pub fn ready(&mut self, mark: Option<M>, now: Instant) -> bool {
        let Some((at, ok)) = self.last_run else { return true };
        let elapsed = now.saturating_duration_since(at);
        if elapsed < self.settle_window {
            self.mark_after = mark;
            return false;
        }
        let unchanged = ok && mark.is_some() && mark == self.mark_after;
        !unchanged && elapsed >= if mark.is_some() { self.min_interval } else { self.blind_interval }
    }

    pub fn record(&mut self, now: Instant, succeeded: bool) {
        self.last_run = Some((now, succeeded));
        self.mark_after = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_gate_skips_unchanged_polls_and_wakes_on_change() {
        let mut g = ChangeGate::default();
        assert!(g.should_poll(Some(1)));
        assert!(g.should_poll(Some(1)));
        assert!(g.should_poll(Some(1)));
        assert!(!g.should_poll(Some(1)));
        assert!(g.should_poll(Some(2)));
        assert!(g.should_poll(None));
    }

    #[test]
    fn cooldown_gate_respects_settle_and_unchanged_mark() {
        let t0 = Instant::now();
        let at = |s| t0 + Duration::from_secs(s);
        let mut g = CooldownGate::new(Duration::from_secs(60), Duration::from_secs(600), Duration::from_secs(5));
        assert!(g.ready(Some(1), at(0)));
        g.record(at(1), true);
        assert!(!g.ready(Some(2), at(2)));
        assert!(!g.ready(Some(2), at(300)));
        assert!(g.ready(Some(3), at(300)));
    }
}
