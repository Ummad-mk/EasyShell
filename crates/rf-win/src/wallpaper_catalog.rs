//! macOS-inspired wallpaper catalog, shuffle, solar phase selection, framing, and energy controls.

use std::path::PathBuf;
use serde::{Deserialize, Serialize};

/// Supported wallpaper types (System Settings > Wallpaper parity).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperKind {
    #[default]
    Photo,
    DynamicSolar,
    AerialVideo,
    Gradient,
    FolderShuffle,
}

/// Visual framing options for non-matching aspect ratios.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperFit {
    #[default]
    Fill,
    Fit,
    Stretch,
    Center,
}

/// Automatic wallpaper shuffle intervals.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShuffleInterval {
    #[default]
    Off,
    Minutes(u32),
    Hourly,
    Daily,
    Weekly,
    Monthly,
    Annually,
    Continuously,
}

impl ShuffleInterval {
    pub fn secs(self) -> Option<u64> {
        match self {
            Self::Off => None,
            Self::Continuously => Some(15),
            Self::Minutes(m) => Some(u64::from(m.max(1)) * 60),
            Self::Hourly => Some(3_600),
            Self::Daily => Some(86_400),
            Self::Weekly => Some(604_800),
            Self::Monthly => Some(2_592_000),
            Self::Annually => Some(31_536_000),
        }
    }
}

/// Time-of-day solar phase for dynamic wallpapers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SolarPhase {
    Dawn,
    Day,
    Dusk,
    Night,
}

/// Maps local 24-hour clock hour (`0..=23`) to a [`SolarPhase`].
pub fn solar_phase_for_hour(hour: u8) -> SolarPhase {
    match hour % 24 {
        5..=7 => SolarPhase::Dawn,
        8..=16 => SolarPhase::Day,
        17..=19 => SolarPhase::Dusk,
        _ => SolarPhase::Night,
    }
}

/// Full wallpaper configuration persisted by EasyShell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WallpaperConfig {
    pub kind: WallpaperKind,
    pub fit: WallpaperFit,
    /// Apply the same wallpaper across every virtual desktop Space and display.
    pub show_on_all_spaces: bool,
    /// Link the active wallpaper/aerial to the screen saver.
    pub link_screen_saver: bool,
    pub shuffle_interval: ShuffleInterval,
    pub random_order: bool,
    pub pause_on_battery: bool,
    pub pause_on_fullscreen: bool,
    pub pause_on_sleep: bool,
    #[serde(default)]
    pub active_path: Option<PathBuf>,
    #[serde(default)]
    pub folder_path: Option<PathBuf>,
    #[serde(default = "default_grad_from")]
    pub gradient_from: u32,
    #[serde(default = "default_grad_to")]
    pub gradient_to: u32,
}

fn default_grad_from() -> u32 {
    0x1D3557
}

fn default_grad_to() -> u32 {
    0x457B9D
}

impl Default for WallpaperConfig {
    fn default() -> Self {
        Self {
            kind: WallpaperKind::Photo,
            fit: WallpaperFit::Fill,
            show_on_all_spaces: true,
            link_screen_saver: false,
            shuffle_interval: ShuffleInterval::Off,
            random_order: true,
            pause_on_battery: true,
            pause_on_fullscreen: true,
            pause_on_sleep: true,
            active_path: None,
            folder_path: None,
            gradient_from: default_grad_from(),
            gradient_to: default_grad_to(),
        }
    }
}

/// Decides whether an aerial/video wallpaper should pause to conserve battery and GPU.
pub fn should_pause_video(
    cfg: &WallpaperConfig,
    on_battery: bool,
    fullscreen: bool,
    sleeping: bool,
    reduce_motion: bool,
) -> bool {
    reduce_motion
        || (cfg.pause_on_sleep && sleeping)
        || (cfg.pause_on_fullscreen && fullscreen)
        || (cfg.pause_on_battery && on_battery)
}

/// Picks the next wallpaper index, avoiding immediate repetition when `len >= 2`.
pub fn next_shuffle_index(len: usize, current: usize, random: bool, seed: u64) -> Option<usize> {
    if len == 0 {
        return None;
    }
    if len == 1 {
        return Some(0);
    }
    if !random {
        return Some((current + 1) % len);
    }
    let pick = (seed as usize) % (len - 1);
    Some(if pick >= current % len { pick + 1 } else { pick })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solar_phase_maps_hours_cleanly() {
        assert_eq!(solar_phase_for_hour(6), SolarPhase::Dawn);
        assert_eq!(solar_phase_for_hour(12), SolarPhase::Day);
        assert_eq!(solar_phase_for_hour(18), SolarPhase::Dusk);
        assert_eq!(solar_phase_for_hour(23), SolarPhase::Night);
    }

    #[test]
    fn video_pause_respects_battery_fullscreen_sleep_and_reduce_motion() {
        let cfg = WallpaperConfig::default();
        assert!(!should_pause_video(&cfg, false, false, false, false));
        assert!(should_pause_video(&cfg, true, false, false, false));
        assert!(should_pause_video(&cfg, false, true, false, false));
        assert!(should_pause_video(&cfg, false, false, true, false));
        assert!(should_pause_video(&cfg, false, false, false, true));
    }

    #[test]
    fn shuffle_never_repeats_immediately_when_multiple_exist() {
        assert_eq!(next_shuffle_index(0, 0, true, 7), None);
        assert_eq!(next_shuffle_index(1, 0, true, 7), Some(0));
        assert_eq!(next_shuffle_index(4, 3, false, 0), Some(0));
        for seed in 0..20 {
            let next = next_shuffle_index(5, 2, true, seed).unwrap();
            assert_ne!(next, 2);
            assert!(next < 5);
        }
    }
}
