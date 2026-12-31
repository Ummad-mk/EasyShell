//! Lightweight hardware OSD change tracker for **EasyIsland**.
//!
//! Emits edge-triggered events for:
//! - Caps Lock, Num Lock, Scroll Lock toggles (`GetKeyState` low toggled bit `0x0001`).
//! - AC power / battery charger plug transitions (`GetSystemPowerStatus`).
//! - Pure snapshot diffing so volume/brightness/lock changes emit only on real transitions.

use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL, VK_NUMLOCK, VK_SCROLL};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemOsdEvent {
    LockKey(&'static str, bool),
    Volume(u8, bool),
    Brightness(u8),
    Charger(bool),
}

/// Pure edge-detector for lock keys, volume, brightness, and charger state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HardwareOsdState {
    caps: Option<bool>,
    num: Option<bool>,
    scroll: Option<bool>,
    volume: Option<(u8, bool)>,
    brightness: Option<u8>,
    charger: Option<bool>,
}

impl HardwareOsdState {
    /// Records current lock-key toggled states and returns any keys that changed since last poll.
    /// First observation seeds state without emitting events (zero startup noise).
    pub fn observe_locks(&mut self, caps: bool, num: bool, scroll: bool) -> Vec<SystemOsdEvent> {
        let mut events = Vec::new();
        if let Some(prev) = self.caps
            && prev != caps
        {
            events.push(SystemOsdEvent::LockKey("Caps Lock", caps));
        }
        if let Some(prev) = self.num
            && prev != num
        {
            events.push(SystemOsdEvent::LockKey("Num Lock", num));
        }
        if let Some(prev) = self.scroll
            && prev != scroll
        {
            events.push(SystemOsdEvent::LockKey("Scroll Lock", scroll));
        }
        self.caps = Some(caps);
        self.num = Some(num);
        self.scroll = Some(scroll);
        events
    }

    /// Returns `Some(Volume)` only when the rounded percent or mute state changes after seeding.
    pub fn observe_volume(&mut self, percent: u8, muted: bool) -> Option<SystemOsdEvent> {
        let prev = self.volume.replace((percent, muted));
        match prev {
            Some(p) if p != (percent, muted) => Some(SystemOsdEvent::Volume(percent, muted)),
            _ => None,
        }
    }

    /// Returns `Some(Brightness)` only when the clamped percentage changes after seeding.
    pub fn observe_brightness(&mut self, percent: u8) -> Option<SystemOsdEvent> {
        let pct = percent.min(100);
        let prev = self.brightness.replace(pct);
        match prev {
            Some(p) if p != pct => Some(SystemOsdEvent::Brightness(pct)),
            _ => None,
        }
    }

    /// Returns `Some(Charger)` only when AC line status changes after seeding.
    pub fn observe_charger(&mut self, plugged_in: bool) -> Option<SystemOsdEvent> {
        let prev = self.charger.replace(plugged_in);
        match prev {
            Some(p) if p != plugged_in => Some(SystemOsdEvent::Charger(plugged_in)),
            _ => None,
        }
    }
}

/// Reads current lock-key toggle states from Windows.
pub fn read_lock_keys() -> (bool, bool, bool) {
    unsafe {
        let caps = (GetKeyState(VK_CAPITAL.0 as i32) & 0x0001) != 0;
        let num = (GetKeyState(VK_NUMLOCK.0 as i32) & 0x0001) != 0;
        let scroll = (GetKeyState(VK_SCROLL.0 as i32) & 0x0001) != 0;
        (caps, num, scroll)
    }
}

/// Reads whether AC power is currently connected (`None` if unknown).
pub fn read_charger_plugged() -> Option<bool> {
    let mut s = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut s) }.is_ok() {
        match s.ACLineStatus {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_only_on_real_transitions_after_seed() {
        let mut st = HardwareOsdState::default();
        assert!(st.observe_locks(false, true, false).is_empty());
        assert_eq!(
            st.observe_locks(true, true, false),
            vec![SystemOsdEvent::LockKey("Caps Lock", true)]
        );
        assert!(st.observe_locks(true, true, false).is_empty());
        assert_eq!(
            st.observe_locks(true, false, true),
            vec![
                SystemOsdEvent::LockKey("Num Lock", false),
                SystemOsdEvent::LockKey("Scroll Lock", true),
            ]
        );

        assert_eq!(st.observe_volume(40, false), None);
        assert_eq!(st.observe_volume(40, false), None);
        assert_eq!(st.observe_volume(46, false), Some(SystemOsdEvent::Volume(46, false)));
        assert_eq!(st.observe_volume(46, true), Some(SystemOsdEvent::Volume(46, true)));

        assert_eq!(st.observe_brightness(50), None);
        assert_eq!(st.observe_brightness(50), None);
        assert_eq!(st.observe_brightness(60), Some(SystemOsdEvent::Brightness(60)));
        assert_eq!(st.observe_brightness(120), Some(SystemOsdEvent::Brightness(100)));

        assert_eq!(st.observe_charger(true), None);
        assert_eq!(st.observe_charger(false), Some(SystemOsdEvent::Charger(false)));
    }
}
