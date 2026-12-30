//! Adaptive accent colours & wallpaper tinting inspired by macOS Appearance (Sonoma / Sequoia / Tahoe 26).
//!
//! Features:
//! - 9 macOS accent presets (`Multicolor`, `Blue`, `Purple`, `Pink`, `Red`, `Orange`, `Yellow`, `Green`, `Graphite`)
//!   plus `AdaptiveWallpaper` (live OKLab/OKLCH extraction from the active wallpaper).
//! - Liquid Glass style (`Clear` vs `Tinted`) and accessibility overrides (`reduce_transparency`,
//!   `increase_contrast`, `differentiate_without_color`).
//! - Low-chroma wallpaper tinting for window/panel chrome (`Allow wallpaper tinting in windows`)
//!   with WCAG luminance clamping so Light stays light and Dark stays dark.
//! - Smooth RGB crossfade and hysteresis helpers matching `easydock::dock::tone`.

use std::path::Path;
use serde::{Deserialize, Serialize};

/// macOS-style accent presets plus wallpaper-adaptive extraction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MacAccentPreset {
    #[default]
    Multicolor,
    AdaptiveWallpaper,
    Blue,
    Purple,
    Pink,
    Red,
    Orange,
    Yellow,
    Green,
    Graphite,
}

impl MacAccentPreset {
    pub const ALL: &[Self] = &[
        Self::Multicolor,
        Self::AdaptiveWallpaper,
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Graphite,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Multicolor => "Multicolor",
            Self::AdaptiveWallpaper => "Adaptive (Wallpaper)",
            Self::Blue => "Blue",
            Self::Purple => "Purple",
            Self::Pink => "Pink",
            Self::Red => "Red",
            Self::Orange => "Orange",
            Self::Yellow => "Yellow",
            Self::Green => "Green",
            Self::Graphite => "Graphite",
        }
    }

    /// Fixed RGB hex value for static macOS presets (`None` for Multicolor / AdaptiveWallpaper).
    pub fn fixed_rgb(self) -> Option<u32> {
        match self {
            Self::Multicolor | Self::AdaptiveWallpaper => None,
            Self::Blue => Some(0x007AFF),
            Self::Purple => Some(0xAF52DE),
            Self::Pink => Some(0xFF2D55),
            Self::Red => Some(0xFF3B30),
            Self::Orange => Some(0xFF9500),
            Self::Yellow => Some(0xFFCC00),
            Self::Green => Some(0x34C759),
            Self::Graphite => Some(0x8E8E93),
        }
    }
}

/// Liquid Glass presentation style (macOS Tahoe 26 parity).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlassStyle {
    #[default]
    Clear,
    Tinted,
}

/// Accessibility overrides that adjust translucency, borders, and status indicators.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AppearanceAccessibility {
    pub reduce_transparency: bool,
    pub increase_contrast: bool,
    pub differentiate_without_color: bool,
}

/// Combined EasyShell appearance preferences matching macOS Appearance settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdaptiveAppearanceConfig {
    pub accent_preset: MacAccentPreset,
    pub allow_wallpaper_tinting: bool,
    pub glass_style: GlassStyle,
    #[serde(default)]
    pub highlight_color_override: Option<u32>,
    #[serde(default)]
    pub accessibility: AppearanceAccessibility,
}

impl Default for AdaptiveAppearanceConfig {
    fn default() -> Self {
        Self {
            accent_preset: MacAccentPreset::AdaptiveWallpaper,
            allow_wallpaper_tinting: true,
            glass_style: GlassStyle::Clear,
            highlight_color_override: None,
            accessibility: AppearanceAccessibility::default(),
        }
    }
}

/// Extracted adaptive colors derived from a wallpaper image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdaptivePalette {
    /// Dominant vivid accent for Dark surfaces (higher lightness for contrast).
    pub accent_dark: u32,
    /// Dominant vivid accent for Light surfaces (lower lightness for contrast).
    pub accent_light: u32,
    /// Subtle low-chroma ambient window/chrome tint for Dark Mode.
    pub window_tint_dark: u32,
    /// Subtle low-chroma ambient window/chrome tint for Light Mode.
    pub window_tint_light: u32,
    /// Text selection highlight color.
    pub highlight: u32,
    /// True if the wallpaper had enough chromatic pixels to yield a true hue (false → neutral Graphite).
    pub chromatic: bool,
}

impl AdaptivePalette {
    pub fn neutral() -> Self {
        Self {
            accent_dark: 0x64D2FF,
            accent_light: 0x0066CC,
            window_tint_dark: 0x16181F,
            window_tint_light: 0xF5F7FA,
            highlight: 0x0A84FF,
            chromatic: false,
        }
    }

    pub fn accent_for(self, dark: bool) -> u32 {
        if dark { self.accent_dark } else { self.accent_light }
    }

    pub fn window_tint_for(self, dark: bool) -> u32 {
        if dark { self.window_tint_dark } else { self.window_tint_light }
    }
}

// ------------------------------------------------------------------ OKLab / OKLCH math (pure, zero deps)

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

fn rgb_to_oklab(rgb: u32) -> (f32, f32, f32) {
    let r = srgb_to_linear(((rgb >> 16) & 0xFF) as f32 / 255.0);
    let g = srgb_to_linear(((rgb >> 8) & 0xFF) as f32 / 255.0);
    let b = srgb_to_linear((rgb & 0xFF) as f32 / 255.0);

    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();

    (
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    )
}

fn oklch_to_rgb(l: f32, c: f32, h_rad: f32) -> u32 {
    let a = c * h_rad.cos();
    let b = c * h_rad.sin();

    let l_ = l + 0.3963377774 * a + 0.2158037573 * b;
    let m_ = l - 0.1055613458 * a - 0.0638541728 * b;
    let s_ = l - 0.0894841775 * a - 1.2914855480 * b;

    let l3 = l_ * l_ * l_;
    let m3 = m_ * m_ * m_;
    let s3 = s_ * s_ * s_;

    let r = linear_to_srgb(4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3);
    let g = linear_to_srgb(-1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3);
    let b = linear_to_srgb(-0.0041960863 * l3 - 0.7034186147 * m3 + 1.7076147010 * s3);

    ((r * 255.0).round() as u32) << 16
        | ((g * 255.0).round() as u32) << 8
        | ((b * 255.0).round() as u32)
}

/// Extracts an adaptive macOS-style palette from raw RGBA8 pixels.
///
/// Downsamples conceptually via stride sampling, masks near-black/near-white/grey pixels,
/// picks the dominant hue bucket (weighted by chroma), and clamps lightness/chroma for WCAG contrast.
pub fn extract_wallpaper_accent(rgba: &[u8], width: u32, height: u32) -> AdaptivePalette {
    let total_px = (width as usize).saturating_mul(height as usize);
    if total_px == 0 || rgba.len() < total_px * 4 {
        return AdaptivePalette::neutral();
    }

    // 24 hue buckets (15° each) across the OKLCH hue circle.
    const BUCKETS: usize = 24;
    let mut weight = [0.0f32; BUCKETS];
    let mut sum_a = [0.0f32; BUCKETS];
    let mut sum_b = [0.0f32; BUCKETS];

    let step = (total_px / 4096).max(1);
    let mut idx = 0usize;
    while idx < total_px {
        let o = idx * 4;
        let alpha = rgba[o + 3];
        if alpha >= 128 {
            let rgb = ((rgba[o] as u32) << 16) | ((rgba[o + 1] as u32) << 8) | (rgba[o + 2] as u32);
            let (l, a, b) = rgb_to_oklab(rgb);
            let c = (a * a + b * b).sqrt();
            // Mask near-black, near-white, and desaturated neutral pixels.
            if (0.18..=0.88).contains(&l) && c >= 0.045 {
                let mut h = b.atan2(a);
                if h < 0.0 {
                    h += std::f32::consts::TAU;
                }
                let bucket = ((h / std::f32::consts::TAU) * BUCKETS as f32) as usize % BUCKETS;
                let w = c * (1.0 - (l - 0.55).abs()).max(0.2);
                weight[bucket] += w;
                sum_a[bucket] += a * w;
                sum_b[bucket] += b * w;
            }
        }
        idx += step;
    }

    let (best, &best_w) = weight
        .iter()
        .enumerate()
        .max_by(|x, y| x.1.partial_cmp(y.1).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or((0, &0.0));

    if best_w < 0.1 {
        return AdaptivePalette::neutral();
    }

    let avg_a = sum_a[best] / best_w;
    let avg_b = sum_b[best] / best_w;
    let hue = avg_b.atan2(avg_a);
    let dom_c = (avg_a * avg_a + avg_b * avg_b).sqrt();

    AdaptivePalette {
        accent_dark: oklch_to_rgb(0.74, dom_c.clamp(0.11, 0.19), hue),
        accent_light: oklch_to_rgb(0.49, dom_c.clamp(0.12, 0.21), hue),
        // Very subtle ambient hue bleed matching macOS "Allow wallpaper tinting in windows".
        window_tint_dark: oklch_to_rgb(0.19, dom_c.clamp(0.012, 0.032), hue),
        window_tint_light: oklch_to_rgb(0.96, dom_c.clamp(0.008, 0.022), hue),
        highlight: oklch_to_rgb(0.62, dom_c.clamp(0.13, 0.20), hue),
        chromatic: true,
    }
}

/// Loads a wallpaper file, downsamples it to at most `64×64`, and extracts its [`AdaptivePalette`].
pub fn extract_from_wallpaper_file(path: &Path) -> Option<AdaptivePalette> {
    let img = image::open(path).ok()?.thumbnail(64, 64).to_rgba8();
    let (w, h) = img.dimensions();
    Some(extract_wallpaper_accent(img.as_raw(), w, h))
}

/// Linear RGB crossfade between two `0xRRGGBB` colors for smooth ~300ms theme transitions.
pub fn lerp_rgb(from: u32, to: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |shift: u32| {
        let a = ((from >> shift) & 0xFF) as f32;
        let b = ((to >> shift) & 0xFF) as f32;
        ((a + (b - a) * t).round() as u32).min(255) << shift
    };
    ch(16) | ch(8) | ch(0)
}

/// Hysteresis guard: returns `true` only when the extracted color shifted meaningfully
/// to avoid flicker on near-threshold wallpaper frames.
pub fn should_update_tint(prev: u32, next: u32, min_delta: u32) -> bool {
    let dr = (((prev >> 16) & 0xFF) as i32 - ((next >> 16) & 0xFF) as i32).unsigned_abs();
    let dg = (((prev >> 8) & 0xFF) as i32 - ((next >> 8) & 0xFF) as i32).unsigned_abs();
    let db = ((prev & 0xFF) as i32 - (next & 0xFF) as i32).unsigned_abs();
    dr.max(dg).max(db) >= min_delta
}

/// Resolves the active accent & chrome tint given config, dark mode, and optional extracted wallpaper palette.
pub fn resolve_colors(
    cfg: &AdaptiveAppearanceConfig,
    dark: bool,
    wallpaper_palette: Option<AdaptivePalette>,
) -> (u32, Option<u32>, f32) {
    let accent = match cfg.accent_preset {
        MacAccentPreset::AdaptiveWallpaper => {
            wallpaper_palette.unwrap_or_else(AdaptivePalette::neutral).accent_for(dark)
        }
        MacAccentPreset::Multicolor => {
            wallpaper_palette.unwrap_or_else(AdaptivePalette::neutral).accent_for(dark)
        }
        preset => preset.fixed_rgb().unwrap_or(0x007AFF),
    };
    let tint = if cfg.allow_wallpaper_tinting && !cfg.accessibility.reduce_transparency {
        wallpaper_palette.map(|p| p.window_tint_for(dark))
    } else {
        None
    };
    let surface_alpha = if cfg.accessibility.reduce_transparency {
        1.0
    } else {
        match cfg.glass_style {
            GlassStyle::Clear => if dark { 0.78 } else { 0.82 },
            GlassStyle::Tinted => if dark { 0.88 } else { 0.91 },
        }
    };
    (accent, tint, surface_alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_rgba(r: u8, g: u8, b: u8, n: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(n * 4);
        for _ in 0..n {
            out.extend_from_slice(&[r, g, b, 255]);
        }
        out
    }

    #[test]
    fn extracts_dominant_hue_for_red_blue_and_falls_back_for_grey() {
        let blue = extract_wallpaper_accent(&solid_rgba(20, 120, 240, 64), 8, 8);
        assert!(blue.chromatic);
        let b_ch = blue.accent_dark & 0xFF;
        let r_ch = (blue.accent_dark >> 16) & 0xFF;
        assert!(b_ch > r_ch, "expected blue-dominant accent, got {:06X}", blue.accent_dark);

        let red = extract_wallpaper_accent(&solid_rgba(235, 50, 45, 64), 8, 8);
        assert!(red.chromatic);
        let red_r = (red.accent_dark >> 16) & 0xFF;
        let red_b = red.accent_dark & 0xFF;
        assert!(red_r > red_b, "expected red-dominant accent, got {:06X}", red.accent_dark);

        let grey = extract_wallpaper_accent(&solid_rgba(128, 128, 128, 64), 8, 8);
        assert!(!grey.chromatic);
        assert_eq!(grey, AdaptivePalette::neutral());
    }

    #[test]
    fn resolve_colors_respects_clear_tinted_and_reduce_transparency() {
        let wp = AdaptivePalette::neutral();
        let mut cfg = AdaptiveAppearanceConfig::default();
        let (_, tint_clear, alpha_clear) = resolve_colors(&cfg, true, Some(wp));
        assert!(tint_clear.is_some());
        cfg.glass_style = GlassStyle::Tinted;
        let (_, _, alpha_tinted) = resolve_colors(&cfg, true, Some(wp));
        assert!(alpha_tinted > alpha_clear);

        cfg.accessibility.reduce_transparency = true;
        let (_, tint_rt, alpha_rt) = resolve_colors(&cfg, true, Some(wp));
        assert_eq!(tint_rt, None);
        assert_eq!(alpha_rt, 1.0);
    }

    #[test]
    fn lerp_and_hysteresis_behave_smoothly() {
        assert_eq!(lerp_rgb(0x000000, 0xFFFFFF, 0.0), 0x000000);
        assert_eq!(lerp_rgb(0x000000, 0xFFFFFF, 1.0), 0xFFFFFF);
        assert!(!should_update_tint(0x101010, 0x121212, 8));
        assert!(should_update_tint(0x101010, 0x201010, 8));
    }
}
