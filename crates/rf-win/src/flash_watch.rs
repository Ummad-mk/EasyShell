//! Tracks taskbar window flash alerts (`HSHELL_FLASH`) with per-app hush filtering and debounce
//! so messengers that only flash their window button still surface gently inside EasyIsland.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

const FLASH_DEBOUNCE: Duration = Duration::from_secs(12);

#[derive(Default)]
pub struct FlashTracker {
    hushed_apps: HashSet<String>,
    last_seen: HashMap<isize, Instant>,
}

impl FlashTracker {
    pub fn hush(&mut self, app_name: &str) {
        let key = app_name.trim().to_ascii_lowercase();
        if !key.is_empty() {
            self.hushed_apps.insert(key);
        }
    }

    pub fn unhush(&mut self, app_name: &str) {
        self.hushed_apps.remove(&app_name.trim().to_ascii_lowercase());
    }

    pub fn is_hushed(&self, app_name: &str) -> bool {
        let key = app_name.trim().to_ascii_lowercase();
        !key.is_empty() && self.hushed_apps.contains(&key)
    }

    /// Returns `true` when a flash for `(hwnd, app_name)` should be surfaced as an alert.
    pub fn should_alert(&mut self, hwnd: isize, app_name: &str, now: Instant) -> bool {
        if self.is_hushed(app_name) {
            return false;
        }
        if let Some(prev) = self.last_seen.get(&hwnd) {
            if now.saturating_duration_since(*prev) < FLASH_DEBOUNCE {
                return false;
            }
        }
        self.last_seen.insert(hwnd, now);
        if self.last_seen.len() > 128 {
            self.last_seen.retain(|_, t| now.saturating_duration_since(*t) < FLASH_DEBOUNCE);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debounces_flashes_and_respects_hush_list() {
        let mut tr = FlashTracker::default();
        let t0 = Instant::now();
        assert!(tr.should_alert(101, "Discord", t0));
        assert!(!tr.should_alert(101, "Discord", t0 + Duration::from_secs(3)));
        assert!(tr.should_alert(101, "Discord", t0 + Duration::from_secs(15)));

        tr.hush("discord");
        assert!(!tr.should_alert(202, "Discord", t0 + Duration::from_secs(20)));
        tr.unhush("Discord");
        assert!(tr.should_alert(202, "Discord", t0 + Duration::from_secs(20)));
    }
}
