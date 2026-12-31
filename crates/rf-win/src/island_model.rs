//! Pure state model, priority queue, and motion geometry for **EasyIsland**
//! (EasyShell's macOS/iOS-style Dynamic Island).
//!
//! Covers every form factor:
//! - `Idle`: compact capsule (optional subtle usage / clock / status indicator)
//! - `Compact`: single active live activity (Media, Timer, or Token Usage)
//! - `Split`: two simultaneous live activities (e.g., Media pill + detached Timer mini-bubble)
//! - `Transient`: short-lived preempting alert morph (Volume, Brightness, Caps/Num/Scroll Lock,
//!   Power Mode, Screenshot taken, incoming app notification)
//! - `Expanded`: full interactive 4-tab card (`Media · Timer · Usage · Alerts`)

use serde::{Deserialize, Serialize};

/// Visual form factor of EasyIsland (mirrors Apple Dynamic Island presentations).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum IslandForm {
    #[default]
    Idle,
    Compact,
    Split,
    Transient,
    Expanded,
}

/// Interactive tabs inside the expanded EasyIsland card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IslandTab {
    #[default]
    Media,
    Timer,
    Usage,
    GitHub,
    Alerts,
}

impl IslandTab {
    pub const ALL: [Self; 5] = [Self::Media, Self::Timer, Self::Usage, Self::GitHub, Self::Alerts];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Media => "Media",
            Self::Timer => "Timer",
            Self::Usage => "Usage",
            Self::GitHub => "GitHub",
            Self::Alerts => "Alerts",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Media => Self::Timer,
            Self::Timer => Self::Usage,
            Self::Usage => Self::GitHub,
            Self::GitHub => Self::Alerts,
            Self::Alerts => Self::Media,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            Self::Media => Self::Alerts,
            Self::Timer => Self::Media,
            Self::Usage => Self::Timer,
            Self::GitHub => Self::Usage,
            Self::Alerts => Self::GitHub,
        }
    }
}

/// Visual theme override for EasyIsland.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IslandStyle {
    /// Adapts smoothly to EasyShell's active theme (glass, acrylic, translucent, dark, light, Emperor).
    #[default]
    Adaptive,
    /// Crisp pure-black iOS Dynamic Island capsule regardless of EasyShell's theme.
    ClassicBlack,
}

/// Controls what EasyIsland shows when relaxed (no active media, timer, or alert).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IslandIdlePin {
    /// Automatically shows AI token usage if available, otherwise the minimal dot capsule.
    #[default]
    Auto,
    /// Always shows the clean minimal Dynamic Island dot capsule when idle.
    Minimal,
    /// Pins the live clock time in the relaxed pill.
    Clock,
    /// Pins the current weather temperature & icon in the relaxed pill.
    Weather,
    /// Pins AI token usage (or the user's chosen pinned account) in the relaxed pill.
    Usage,
    /// Pins GitHub month commits & green dot in the relaxed pill.
    GitHub,
    /// Pins the media widget even when paused.
    Media,
    /// Pins the timer widget.
    Timer,
}

impl IslandIdlePin {
    pub const ALL: [Self; 8] = [
        Self::Auto,
        Self::Minimal,
        Self::Clock,
        Self::Weather,
        Self::Usage,
        Self::GitHub,
        Self::Media,
        Self::Timer,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Minimal => "Minimal dot",
            Self::Clock => "Clock",
            Self::Weather => "Weather",
            Self::Usage => "AI usage",
            Self::GitHub => "GitHub",
            Self::Media => "Media",
            Self::Timer => "Timer",
        }
    }
}

/// Priority ordering when multiple events compete for EasyIsland.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum IslandPriority {
    Idle = 0,
    Usage = 10,
    Media = 20,
    Timer = 30,
    TransientOsd = 80,
    TransientNotif = 90,
    Critical = 100,
}

/// Compact capsule target geometry `(width, height, corner_radius)` in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IslandGeom {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    /// Gap between primary capsule and detached minimal bubble in `Split` mode.
    pub split_gap: f32,
    /// Diameter of the detached minimal bubble in `Split` mode.
    pub bubble_size: f32,
}

impl IslandForm {
    /// Logical bar-capsule dimensions aligned with Apple Dynamic Island proportions.
    pub const fn bar_geom(self) -> IslandGeom {
        match self {
            Self::Idle => IslandGeom { width: 68.0, height: 20.0, radius: 10.0, split_gap: 0.0, bubble_size: 0.0 },
            Self::Compact => IslandGeom { width: 218.0, height: 24.0, radius: 12.0, split_gap: 0.0, bubble_size: 0.0 },
            Self::Split => IslandGeom { width: 190.0, height: 24.0, radius: 12.0, split_gap: 8.0, bubble_size: 24.0 },
            Self::Transient => IslandGeom { width: 304.0, height: 26.0, radius: 13.0, split_gap: 0.0, bubble_size: 0.0 },
            Self::Expanded => IslandGeom { width: 218.0, height: 24.0, radius: 12.0, split_gap: 0.0, bubble_size: 0.0 },
        }
    }

    /// Expanded floating panel dimensions `(width, height, radius)` tailored per tab
    /// so Media & Timer feel tight and horizontal like Apple's Dynamic Island.
    pub const fn expanded_panel_geom_for(tab: IslandTab) -> (f32, f32, f32) {
        match tab {
            IslandTab::Media => (446.0, 214.0, 30.0),
            IslandTab::Timer => (446.0, 186.0, 30.0),
            IslandTab::Usage => (446.0, 336.0, 28.0),
            IslandTab::GitHub => (446.0, 290.0, 28.0),
            IslandTab::Alerts => (446.0, 294.0, 28.0),
        }
    }

    /// Default expanded floating panel dimensions `(width, height, radius)`.
    pub const fn expanded_panel_geom() -> (f32, f32, f32) {
        Self::expanded_panel_geom_for(IslandTab::Media)
    }

    /// Critically damped Apple HIG spring config `(response_ms, bounce)`.
    pub const fn spring_params(self) -> (f32, f32) {
        match self {
            Self::Idle => (300.0, 0.0),
            Self::Compact => (320.0, 0.0),
            Self::Split => (340.0, 0.06),
            Self::Transient => (260.0, 0.08),
            Self::Expanded => (360.0, 0.05),
        }
    }
}

/// Computes normalized bar heights (`0.22..=1.0`) for the 5-bar Dynamic Island audio waveform.
pub fn waveform_bars(phase_secs: f32, playing: bool) -> [f32; 5] {
    if !playing {
        return [0.22, 0.22, 0.22, 0.22, 0.22];
    }
    let freqs = [5.1_f32, 7.3, 6.2, 8.1, 5.7];
    let offsets = [0.0_f32, 1.1, 2.3, 3.7, 4.9];
    let mut out = [0.22_f32; 5];
    for i in 0..5 {
        let wave = ((phase_secs * freqs[i] + offsets[i]).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
        out[i] = 0.24 + wave * 0.76;
    }
    out
}

/// Short iOS-style countdown formatting (`4:49`, `0:08`, `1:02:03`) without unnecessary leading zero.
pub fn format_countdown_short(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Summary of the primary/secondary live activities used to resolve EasyIsland's presentation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IslandSignals {
    pub has_media: bool,
    pub media_playing: bool,
    pub has_active_timer: bool,
    pub has_token_usage: bool,
    pub transient_is_critical: bool,
    pub transient_is_osd: bool,
    pub transient_is_notification: bool,
    pub dnd_on: bool,
    pub expanded: bool,
}

/// Resolved presentation mode with primary and optional split secondary tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IslandResolution {
    pub form: IslandForm,
    pub primary: IslandTab,
    pub secondary: Option<IslandTab>,
    pub priority: IslandPriority,
}

/// Pure resolver deciding which form factor and live activity(ies) EasyIsland displays.
pub fn resolve_presentation(sig: &IslandSignals) -> IslandResolution {
    resolve_presentation_with_pin(sig, IslandIdlePin::Auto)
}

/// Pure resolver honoring the user's relaxed (`Idle`) pin preference.
pub fn resolve_presentation_with_pin(sig: &IslandSignals, pin: IslandIdlePin) -> IslandResolution {
    let notif_allowed = sig.transient_is_notification && (!sig.dnd_on || sig.transient_is_critical);

    if sig.expanded {
        let primary = if sig.has_active_timer && !sig.media_playing {
            IslandTab::Timer
        } else if sig.has_media {
            IslandTab::Media
        } else if sig.has_active_timer {
            IslandTab::Timer
        } else if sig.has_token_usage {
            IslandTab::Usage
        } else {
            IslandTab::Alerts
        };
        return IslandResolution {
            form: IslandForm::Expanded,
            primary,
            secondary: None,
            priority: IslandPriority::Critical,
        };
    }

    if sig.transient_is_critical {
        return IslandResolution {
            form: IslandForm::Transient,
            primary: IslandTab::Alerts,
            secondary: None,
            priority: IslandPriority::Critical,
        };
    }

    if notif_allowed {
        return IslandResolution {
            form: IslandForm::Transient,
            primary: IslandTab::Alerts,
            secondary: None,
            priority: IslandPriority::TransientNotif,
        };
    }

    if sig.transient_is_osd {
        return IslandResolution {
            form: IslandForm::Transient,
            primary: IslandTab::Alerts,
            secondary: None,
            priority: IslandPriority::TransientOsd,
        };
    }

    // Two concurrent live activities -> Split (primary capsule + detached minimal bubble).
    if sig.has_active_timer && sig.has_media {
        let (primary, secondary) = if sig.media_playing {
            (IslandTab::Media, IslandTab::Timer)
        } else {
            (IslandTab::Timer, IslandTab::Media)
        };
        return IslandResolution {
            form: IslandForm::Split,
            primary,
            secondary: Some(secondary),
            priority: IslandPriority::Timer,
        };
    }

    if sig.has_active_timer {
        return IslandResolution {
            form: IslandForm::Compact,
            primary: IslandTab::Timer,
            secondary: None,
            priority: IslandPriority::Timer,
        };
    }

    if sig.has_media {
        return IslandResolution {
            form: IslandForm::Compact,
            primary: IslandTab::Media,
            secondary: None,
            priority: IslandPriority::Media,
        };
    }

    if sig.has_token_usage && pin == IslandIdlePin::Auto {
        return IslandResolution {
            form: IslandForm::Compact,
            primary: IslandTab::Usage,
            secondary: None,
            priority: IslandPriority::Usage,
        };
    }

    match pin {
        IslandIdlePin::Usage => {
            return IslandResolution {
                form: IslandForm::Compact,
                primary: IslandTab::Usage,
                secondary: None,
                priority: IslandPriority::Usage,
            };
        }
        IslandIdlePin::GitHub => {
            return IslandResolution {
                form: IslandForm::Compact,
                primary: IslandTab::GitHub,
                secondary: None,
                priority: IslandPriority::Usage,
            };
        }
        IslandIdlePin::Media if sig.has_media => {
            return IslandResolution {
                form: IslandForm::Compact,
                primary: IslandTab::Media,
                secondary: None,
                priority: IslandPriority::Media,
            };
        }
        IslandIdlePin::Timer => {
            return IslandResolution {
                form: IslandForm::Compact,
                primary: IslandTab::Timer,
                secondary: None,
                priority: IslandPriority::Timer,
            };
        }
        IslandIdlePin::Clock | IslandIdlePin::Weather => {
            return IslandResolution {
                form: IslandForm::Compact,
                primary: IslandTab::Alerts,
                secondary: None,
                priority: IslandPriority::Idle,
            };
        }
        _ => {}
    }

    IslandResolution {
        form: IslandForm::Idle,
        primary: IslandTab::Media,
        secondary: None,
        priority: IslandPriority::Idle,
    }
}

/// Formats seconds as `MM:SS` or `H:MM:SS`.
pub fn format_duration(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// Compact human-friendly token formatter (`950`, `12.4K`, `2.1M`).
pub fn format_tokens(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}K", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_idle_compact_split_and_transient_priorities() {
        assert_eq!(resolve_presentation(&IslandSignals::default()).form, IslandForm::Idle);

        let media_only = IslandSignals { has_media: true, media_playing: true, ..Default::default() };
        let res = resolve_presentation(&media_only);
        assert_eq!(res.form, IslandForm::Compact);
        assert_eq!(res.primary, IslandTab::Media);

        let split = IslandSignals { has_media: true, media_playing: true, has_active_timer: true, ..Default::default() };
        let res = resolve_presentation(&split);
        assert_eq!(res.form, IslandForm::Split);
        assert_eq!(res.primary, IslandTab::Media);
        assert_eq!(res.secondary, Some(IslandTab::Timer));

        let osd_preempts = IslandSignals { transient_is_osd: true, ..split };
        assert_eq!(resolve_presentation(&osd_preempts).form, IslandForm::Transient);
        assert_eq!(resolve_presentation(&osd_preempts).priority, IslandPriority::TransientOsd);
    }

    #[test]
    fn dnd_suppresses_non_critical_notifications_but_allows_critical() {
        let suppressed = IslandSignals {
            has_media: true,
            transient_is_notification: true,
            dnd_on: true,
            ..Default::default()
        };
        assert_eq!(resolve_presentation(&suppressed).form, IslandForm::Compact);

        let critical = IslandSignals { transient_is_critical: true, ..suppressed };
        assert_eq!(resolve_presentation(&critical).form, IslandForm::Transient);
        assert_eq!(resolve_presentation(&critical).priority, IslandPriority::Critical);
    }

    #[test]
    fn tab_cycling_and_formatters_work() {
        assert_eq!(IslandTab::Media.next(), IslandTab::Timer);
        assert_eq!(IslandTab::Alerts.next(), IslandTab::Media);
        assert_eq!(IslandTab::Media.prev(), IslandTab::Alerts);
        assert_eq!(format_duration(75), "01:15");
        assert_eq!(format_duration(3723), "1:02:03");
        assert_eq!(format_tokens(450), "450");
        assert_eq!(format_tokens(12_450), "12.4K");
        assert_eq!(format_tokens(2_350_000), "2.4M");
        assert_eq!(format_countdown_short(289), "4:49");
        assert_eq!(format_countdown_short(8), "0:08");
        assert_eq!(waveform_bars(1.0, false), [0.22; 5]);
        assert!(waveform_bars(1.0, true).iter().all(|&h| (0.24..=1.0).contains(&h)));
        assert!(IslandForm::expanded_panel_geom_for(IslandTab::Timer).1 < IslandForm::expanded_panel_geom_for(IslandTab::Usage).1);
    }

    #[test]
    fn idle_pin_controls_relaxed_capsule_without_blocking_alerts() {
        let usage_only = IslandSignals { has_token_usage: true, ..Default::default() };
        assert_eq!(resolve_presentation_with_pin(&usage_only, IslandIdlePin::Auto).primary, IslandTab::Usage);
        assert_eq!(resolve_presentation_with_pin(&usage_only, IslandIdlePin::Minimal).form, IslandForm::Idle);
        assert_eq!(resolve_presentation_with_pin(&usage_only, IslandIdlePin::Clock).form, IslandForm::Compact);

        let osd_over_minimal = IslandSignals { transient_is_osd: true, ..usage_only };
        assert_eq!(resolve_presentation_with_pin(&osd_over_minimal, IslandIdlePin::Minimal).form, IslandForm::Transient);
    }
}
