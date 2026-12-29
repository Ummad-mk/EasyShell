//! EasyGestures: configurable mouse and touchpad gesture bindings with cooldown debouncing.

use std::collections::HashMap;
use serde::{Deserialize, Serialize};

/// Supported mouse and touchpad gesture triggers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GestureTrigger {
    SwipeLeft3,
    SwipeRight3,
    SwipeUp3,
    SwipeDown3,
    SwipeLeft4,
    SwipeRight4,
    EdgeScrollLeft,
    EdgeScrollRight,
    WheelOverBar,
}

/// Action executed when a gesture triggers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GestureAction {
    None,
    ShowDesktop,
    EasyMission,
    EasySwitch,
    SwitchDesktopPrev,
    SwitchDesktopNext,
    EasyClip,
    EasySearch,
    EasyNote,
    EasySnip,
    VolumeStep,
    MediaPlayPause,
}

/// Serializable EasyGestures configuration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GestureConfig {
    pub enabled: bool,
    pub cooldown_ms: u64,
    #[serde(default)]
    pub bindings: HashMap<GestureTrigger, GestureAction>,
}

impl Default for GestureConfig {
    fn default() -> Self {
        let mut bindings = HashMap::new();
        bindings.insert(GestureTrigger::SwipeUp3, GestureAction::EasyMission);
        bindings.insert(GestureTrigger::SwipeDown3, GestureAction::ShowDesktop);
        bindings.insert(GestureTrigger::SwipeLeft3, GestureAction::EasySwitch);
        bindings.insert(GestureTrigger::SwipeRight3, GestureAction::EasySwitch);
        bindings.insert(GestureTrigger::SwipeLeft4, GestureAction::SwitchDesktopNext);
        bindings.insert(GestureTrigger::SwipeRight4, GestureAction::SwitchDesktopPrev);
        bindings.insert(GestureTrigger::WheelOverBar, GestureAction::VolumeStep);
        Self {
            enabled: true,
            cooldown_ms: 250,
            bindings,
        }
    }
}

impl GestureConfig {
    pub fn action_for(&self, trigger: GestureTrigger) -> GestureAction {
        if !self.enabled {
            return GestureAction::None;
        }
        self.bindings.get(&trigger).copied().unwrap_or(GestureAction::None)
    }

    pub fn set_binding(&mut self, trigger: GestureTrigger, action: GestureAction) {
        self.bindings.insert(trigger, action);
    }
}

/// Debounces repeated gesture events so a single swipe triggers once.
#[derive(Clone, Debug, Default)]
pub struct GestureGate {
    last_trigger: Option<(GestureTrigger, u64)>,
}

impl GestureGate {
    pub fn dispatch(&mut self, cfg: &GestureConfig, trigger: GestureTrigger, now_ms: u64) -> GestureAction {
        let action = cfg.action_for(trigger);
        if action == GestureAction::None {
            return GestureAction::None;
        }
        if let Some((prev, at)) = self.last_trigger
            && prev == trigger
            && now_ms.saturating_sub(at) < cfg.cooldown_ms
        {
            return GestureAction::None;
        }
        self.last_trigger = Some((trigger, now_ms));
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_bindings_and_cooldown_gate() {
        let cfg = GestureConfig::default();
        assert_eq!(cfg.action_for(GestureTrigger::SwipeUp3), GestureAction::EasyMission);
        assert_eq!(cfg.action_for(GestureTrigger::SwipeLeft4), GestureAction::SwitchDesktopNext);

        let mut gate = GestureGate::default();
        assert_eq!(gate.dispatch(&cfg, GestureTrigger::SwipeUp3, 1_000), GestureAction::EasyMission);
        assert_eq!(gate.dispatch(&cfg, GestureTrigger::SwipeUp3, 1_100), GestureAction::None);
        assert_eq!(gate.dispatch(&cfg, GestureTrigger::SwipeUp3, 1_300), GestureAction::EasyMission);
        assert_eq!(gate.dispatch(&cfg, GestureTrigger::SwipeDown3, 1_350), GestureAction::ShowDesktop);
    }

    #[test]
    fn disabled_config_suppresses_actions() {
        let mut cfg = GestureConfig::default();
        cfg.enabled = false;
        assert_eq!(cfg.action_for(GestureTrigger::SwipeUp3), GestureAction::None);
    }
}
