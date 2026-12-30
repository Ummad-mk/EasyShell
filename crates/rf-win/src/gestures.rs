//! EasyGestures: full macOS-inspired Trackpad & Mouse gesture bindings with conflict avoidance
//! and cooldown debouncing.

use std::collections::HashMap;
use serde::{Deserialize, Serialize};

/// Number of fingers used for multi-finger desktop swipes (3 or 4 fingers to avoid conflicts).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwipeFingerCount {
    #[default]
    Three,
    Four,
}

/// Click firmness levels matching macOS Force Touch trackpad settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickFirmness {
    Light,
    #[default]
    Medium,
    Firm,
}

/// Trackpad and Magic Mouse preferences matching macOS System Settings > Trackpad / Mouse.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackpadSettings {
    pub natural_scrolling: bool,
    pub tap_to_click: bool,
    pub secondary_click_two_finger: bool,
    pub haptic_feedback: bool,
    pub click_firmness: ClickFirmness,
    /// When enabled, 3-finger swipes are reserved for dragging; `resolve_conflicts` moves desktop swipes to 4 fingers.
    pub three_finger_drag: bool,
    pub mission_swipe_fingers: SwipeFingerCount,
    pub space_swipe_fingers: SwipeFingerCount,
    /// Normalized tracking speed (`0..=100`).
    pub tracking_speed: u8,
}

impl Default for TrackpadSettings {
    fn default() -> Self {
        Self {
            natural_scrolling: true,
            tap_to_click: true,
            secondary_click_two_finger: true,
            haptic_feedback: true,
            click_firmness: ClickFirmness::Medium,
            three_finger_drag: false,
            mission_swipe_fingers: SwipeFingerCount::Three,
            space_swipe_fingers: SwipeFingerCount::Three,
            tracking_speed: 60,
        }
    }
}

impl TrackpadSettings {
    /// Prevents conflicts between Three Finger Drag and 3-finger Mission Control / Space swipes.
    pub fn resolve_conflicts(&mut self) {
        if self.three_finger_drag {
            self.mission_swipe_fingers = SwipeFingerCount::Four;
            self.space_swipe_fingers = SwipeFingerCount::Four;
        }
    }
}

/// Supported Trackpad and Mouse gesture triggers (macOS Sonoma / Sequoia / Tahoe inventory).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GestureTrigger {
    // Multi-finger swipes (Trackpad)
    SwipeLeft3,
    SwipeRight3,
    SwipeUp3,
    SwipeDown3,
    SwipeLeft4,
    SwipeRight4,
    SwipeUp4,
    SwipeDown4,
    // Point, Click & Zoom (Trackpad)
    TapLookUp3,
    ForceClick,
    SmartZoom2,
    PinchZoom,
    Rotate2,
    // Edge & Thumb gestures (Trackpad)
    SwipeEdgeRight2,
    SwipePageLeft2,
    SwipePageRight2,
    SpreadDesktop4,
    PinchLaunchpad4,
    // Magic Mouse equivalents
    MouseDoubleTap1,
    MouseSwipePage1,
    MouseSwipeSpace2,
    MouseDoubleTapMission2,
    // EasyShell bar/edge gestures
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
    AppExpose,
    EasySwitch,
    SwitchDesktopPrev,
    SwitchDesktopNext,
    NotificationCenter,
    Launchpad,
    LookUp,
    SmartZoom,
    PageBack,
    PageForward,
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
    pub trackpad: TrackpadSettings,
    #[serde(default)]
    pub bindings: HashMap<GestureTrigger, GestureAction>,
}

impl Default for GestureConfig {
    fn default() -> Self {
        let mut bindings = HashMap::new();
        // Trackpad defaults matching macOS muscle memory
        bindings.insert(GestureTrigger::SwipeUp3, GestureAction::EasyMission);
        bindings.insert(GestureTrigger::SwipeDown3, GestureAction::AppExpose);
        bindings.insert(GestureTrigger::SwipeLeft3, GestureAction::SwitchDesktopNext);
        bindings.insert(GestureTrigger::SwipeRight3, GestureAction::SwitchDesktopPrev);
        bindings.insert(GestureTrigger::SwipeUp4, GestureAction::EasyMission);
        bindings.insert(GestureTrigger::SwipeDown4, GestureAction::AppExpose);
        bindings.insert(GestureTrigger::SwipeLeft4, GestureAction::SwitchDesktopNext);
        bindings.insert(GestureTrigger::SwipeRight4, GestureAction::SwitchDesktopPrev);
        bindings.insert(GestureTrigger::SwipeEdgeRight2, GestureAction::NotificationCenter);
        bindings.insert(GestureTrigger::SpreadDesktop4, GestureAction::ShowDesktop);
        bindings.insert(GestureTrigger::PinchLaunchpad4, GestureAction::Launchpad);
        bindings.insert(GestureTrigger::TapLookUp3, GestureAction::LookUp);
        bindings.insert(GestureTrigger::SmartZoom2, GestureAction::SmartZoom);
        bindings.insert(GestureTrigger::SwipePageLeft2, GestureAction::PageBack);
        bindings.insert(GestureTrigger::SwipePageRight2, GestureAction::PageForward);
        // Magic Mouse defaults
        bindings.insert(GestureTrigger::MouseDoubleTap1, GestureAction::SmartZoom);
        bindings.insert(GestureTrigger::MouseSwipePage1, GestureAction::PageBack);
        bindings.insert(GestureTrigger::MouseSwipeSpace2, GestureAction::SwitchDesktopNext);
        bindings.insert(GestureTrigger::MouseDoubleTapMission2, GestureAction::EasyMission);
        // EasyBar
        bindings.insert(GestureTrigger::WheelOverBar, GestureAction::VolumeStep);
        Self {
            enabled: true,
            cooldown_ms: 250,
            trackpad: TrackpadSettings::default(),
            bindings,
        }
    }
}

impl GestureConfig {
    pub fn action_for(&self, trigger: GestureTrigger) -> GestureAction {
        if !self.enabled {
            return GestureAction::None;
        }
        // Avoid colliding with Three Finger Drag.
        if self.trackpad.three_finger_drag
            && matches!(
                trigger,
                GestureTrigger::SwipeLeft3
                    | GestureTrigger::SwipeRight3
                    | GestureTrigger::SwipeUp3
                    | GestureTrigger::SwipeDown3
            )
        {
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
        assert_eq!(cfg.action_for(GestureTrigger::SwipeDown3), GestureAction::AppExpose);
        assert_eq!(cfg.action_for(GestureTrigger::SwipeEdgeRight2), GestureAction::NotificationCenter);
        assert_eq!(cfg.action_for(GestureTrigger::SpreadDesktop4), GestureAction::ShowDesktop);
        assert_eq!(cfg.action_for(GestureTrigger::MouseDoubleTapMission2), GestureAction::EasyMission);

        let mut gate = GestureGate::default();
        assert_eq!(gate.dispatch(&cfg, GestureTrigger::SwipeUp3, 1_000), GestureAction::EasyMission);
        assert_eq!(gate.dispatch(&cfg, GestureTrigger::SwipeUp3, 1_100), GestureAction::None);
        assert_eq!(gate.dispatch(&cfg, GestureTrigger::SwipeUp3, 1_300), GestureAction::EasyMission);
        assert_eq!(gate.dispatch(&cfg, GestureTrigger::SwipeDown3, 1_350), GestureAction::AppExpose);
    }

    #[test]
    fn three_finger_drag_avoids_conflicts_by_moving_swipes_to_four_fingers() {
        let mut cfg = GestureConfig::default();
        cfg.trackpad.three_finger_drag = true;
        cfg.trackpad.resolve_conflicts();
        assert_eq!(cfg.trackpad.mission_swipe_fingers, SwipeFingerCount::Four);
        assert_eq!(cfg.trackpad.space_swipe_fingers, SwipeFingerCount::Four);
        assert_eq!(cfg.action_for(GestureTrigger::SwipeUp3), GestureAction::None);
        assert_eq!(cfg.action_for(GestureTrigger::SwipeUp4), GestureAction::EasyMission);
    }

    #[test]
    fn disabled_config_suppresses_actions() {
        let mut cfg = GestureConfig::default();
        cfg.enabled = false;
        assert_eq!(cfg.action_for(GestureTrigger::SwipeUp3), GestureAction::None);
    }
}
