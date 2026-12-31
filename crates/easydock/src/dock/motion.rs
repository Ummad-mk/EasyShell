//! Shared Apple-design motion primitives for EasyShell surfaces.
//!
//! Principles (WWDC *Designing Fluid Interfaces*):
//! - Critically damped curves (`ease_out_quint`, no gratuitous bounce) for panels, sheets, tabs, and popovers.
//! - Instant pointer-down response via [`PRESS_OPACITY`] and [`PRESS_TILE_OPACITY`].
//! - Strict reduced-motion compliance: every helper checks [`crate::settings::animations`] first.
//! - Spatial consistency: subtle rise/settle anchored to the surface's entry direction.

use std::time::Duration;

use gpui_kit::*;

/// Critically damped settle duration for panels and sheets.
#[allow(dead_code)]
pub const PANEL_MS: u64 = 200;
/// Crisp entrance duration for contextual menus and popovers.
#[allow(dead_code)]
pub const POPOVER_MS: u64 = 155;
/// Smooth duration for switching tabs, subtabs, and panel pages.
pub const TAB_MS: u64 = 185;
/// Soft settle duration for desktop widgets and hover previews.
pub const WIDGET_MS: u64 = 210;

/// Instant pointer-down opacity for pills, buttons, and menu rows.
pub const PRESS_OPACITY: f32 = 0.74;
/// Slightly firmer pointer-down opacity for large tiles and cards.
pub const PRESS_CARD_OPACITY: f32 = 0.80;

/// Smooth entrance for switching tabs, pages, or filtered grids.
pub fn enter_tab(el: impl IntoElement + 'static, key: impl Into<ElementId>, rise_px: f32) -> AnyElement {
    if !crate::settings::animations() {
        return el.into_any_element();
    }
    let anim = Animation::new(Duration::from_millis(TAB_MS)).with_easing(ease_out_quint());
    div()
        .w_full()
        .child(el)
        .with_animation(key, anim, move |d, t| {
            d.relative().top(px((1.0 - t) * rise_px)).opacity(0.32 + 0.68 * t)
        })
        .into_any_element()
}

/// Flex-filling variant of [`enter_tab`] for scrollable or `flex_1` panel bodies.
pub fn enter_tab_flex(el: impl IntoElement + 'static, key: impl Into<ElementId>, rise_px: f32) -> AnyElement {
    if !crate::settings::animations() {
        return el.into_any_element();
    }
    let anim = Animation::new(Duration::from_millis(TAB_MS)).with_easing(ease_out_quint());
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(el)
        .with_animation(key, anim, move |d, t| {
            d.relative().top(px((1.0 - t) * rise_px)).opacity(0.32 + 0.68 * t)
        })
        .into_any_element()
}

/// Gentle reveal for desktop widgets and window hover previews.
pub fn enter_widget(el: impl IntoElement + 'static, key: impl Into<ElementId>) -> AnyElement {
    if !crate::settings::animations() {
        return el.into_any_element();
    }
    let anim = Animation::new(Duration::from_millis(WIDGET_MS)).with_easing(ease_out_quint());
    div()
        .size_full()
        .child(el)
        .with_animation(key, anim, |d, t| {
            d.relative().top(px((1.0 - t) * 6.0)).opacity(0.25 + 0.75 * t)
        })
        .into_any_element()
}

/// Computes the vertical offset and opacity for a critically damped rise curve at progress `t` in `0..=1`.
/// Pure helper exposed for unit testing.
pub fn rise_curve(t: f32, rise_px: f32, min_opacity: f32) -> (f32, f32) {
    let u = t.clamp(0.0, 1.0);
    let min_a = min_opacity.clamp(0.0, 1.0);
    ((1.0 - u) * rise_px, min_a + (1.0 - min_a) * u)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn durations_follow_apple_hig_tiers() {
        assert!(POPOVER_MS < TAB_MS && TAB_MS <= PANEL_MS && PANEL_MS <= WIDGET_MS);
        assert!((0.6..=0.9).contains(&PRESS_OPACITY));
        assert!(PRESS_CARD_OPACITY > PRESS_OPACITY);
    }

    #[::core::prelude::v1::test]
    fn rise_curve_starts_offset_and_settles_exact() {
        let (y0, a0) = rise_curve(0.0, 8.0, 0.28);
        assert!((y0 - 8.0).abs() < 1e-4 && (a0 - 0.28).abs() < 1e-4);
        let (y1, a1) = rise_curve(1.0, 8.0, 0.28);
        assert!(y1.abs() < 1e-4 && (a1 - 1.0).abs() < 1e-4);
        // Clamps out-of-range inputs cleanly.
        assert_eq!(rise_curve(-0.5, 6.0, 0.3), rise_curve(0.0, 6.0, 0.3));
        assert_eq!(rise_curve(1.4, 6.0, 0.3), rise_curve(1.0, 6.0, 0.3));
    }
}
