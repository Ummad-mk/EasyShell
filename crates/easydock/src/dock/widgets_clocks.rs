//! Carbon-copy desktop Clock widgets (9 distinct standalone styles across 3 bespoke material collections):
//! - Cyber Steel: `CyberFlip` (Nexus Flip), `CyberAnalog` (Vortex Skeleton), `CyberHud` (Nova HUD)
//! - Brass & Charcoal: `BrassFlip` (Chronos Flip), `BrassAnalog` (Sovereign Tourbillon), `BrassTelemetry` (Atelier HUD)
//! - Iridescent Crystal: `PrismFlip` (Aether Flip), `PrismAnalog` (Celestial Prism), `PrismDigital` (Crystal Monolith)

use std::f32::consts::TAU;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::clock::ClockTime;

use crate::settings::EasyClockStyle;

pub fn clock_size(_style: EasyClockStyle) -> (f32, f32) {
    (228.0, 228.0)
}

/// Returns `(UPPER_WEEKDAY, SHORT_WEEKDAY, UPPER_MONTH, SHORT_MONTH)` via shared `clock::weekday_index`.
fn date_parts(year: u16, month: u8, day: u8) -> (&'static str, &'static str, &'static str, &'static str) {
    let m = (month as usize).clamp(1, 12);
    let w = rf_win::dock::clock::weekday_index(year, month, day);
    const W_FULL: [&str; 7] = ["SUNDAY", "MONDAY", "TUESDAY", "WEDNESDAY", "THURSDAY", "FRIDAY", "SATURDAY"];
    const W_SHORT: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
    const M_FULL: [&str; 12] = [
        "JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE",
        "JULY", "AUGUST", "SEPTEMBER", "OCTOBER", "NOVEMBER", "DECEMBER",
    ];
    const M_SHORT: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
    (W_FULL[w], W_SHORT[w], M_FULL[m - 1], M_SHORT[m - 1])
}

fn hour12(h24: u8) -> (u8, &'static str) {
    let pm = h24 >= 12;
    let h = match h24 % 12 {
        0 => 12,
        v => v,
    };
    (h, if pm { "PM" } else { "AM" })
}

fn paint_ring(window: &mut Window, cx_px: f32, cy_px: f32, r: f32, thick: f32, segs: usize, col: Hsla) {
    let mut pb = PathBuilder::stroke(px(thick));
    for i in 0..=segs {
        let a = (i as f32 / segs as f32) * TAU;
        let pt = point(px(cx_px + a.cos() * r), px(cy_px + a.sin() * r));
        if i == 0 {
            pb.move_to(pt);
        } else {
            pb.line_to(pt);
        }
    }
    if let Ok(p) = pb.build() {
        window.paint_path(p, col);
    }
}

fn paint_arc(window: &mut Window, cx_px: f32, cy_px: f32, r: f32, thick: f32, a0: f32, a1: f32, steps: usize, col: Hsla) {
    let mut pb = PathBuilder::stroke(px(thick));
    for i in 0..=steps {
        let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
        let pt = point(px(cx_px + a.sin() * r), px(cy_px - a.cos() * r));
        if i == 0 {
            pb.move_to(pt);
        } else {
            pb.line_to(pt);
        }
    }
    if let Ok(p) = pb.build() {
        window.paint_path(p, col);
    }
}

fn paint_hand(window: &mut Window, cx_px: f32, cy_px: f32, angle_rad: f32, len: f32, back: f32, thick: f32, col: Hsla) {
    let (dx, dy) = (angle_rad.sin(), -angle_rad.cos());
    let mut pb = PathBuilder::stroke(px(thick));
    pb.move_to(point(px(cx_px - dx * back), px(cy_px - dy * back)));
    pb.line_to(point(px(cx_px + dx * len), px(cy_px + dy * len)));
    if let Ok(p) = pb.build() {
        window.paint_path(p, col);
    }
}

pub fn paint_gear(window: &mut Window, cx_px: f32, cy_px: f32, r: f32, teeth: usize, phase: f32, rim: Hsla, spoke: Hsla) {
    paint_ring(window, cx_px, cy_px, r * 0.78, 2.2, 28, rim);
    paint_ring(window, cx_px, cy_px, r * 0.30, 1.8, 18, rim);
    for i in 0..teeth {
        let a = phase + (i as f32 / teeth as f32) * TAU;
        let mut t = PathBuilder::stroke(px(3.2));
        t.move_to(point(px(cx_px + a.cos() * (r * 0.76)), px(cy_px + a.sin() * (r * 0.76))));
        t.line_to(point(px(cx_px + a.cos() * r), px(cy_px + a.sin() * r)));
        if let Ok(p) = t.build() {
            window.paint_path(p, rim);
        }
    }
    for i in 0..5 {
        let a = phase + (i as f32 / 5.0) * TAU;
        let mut s = PathBuilder::stroke(px(1.5));
        s.move_to(point(px(cx_px + a.cos() * (r * 0.32)), px(cy_px + a.sin() * (r * 0.32))));
        s.line_to(point(px(cx_px + a.cos() * (r * 0.76)), px(cy_px + a.sin() * (r * 0.76))));
        if let Ok(p) = s.build() {
            window.paint_path(p, spoke);
        }
    }
}

fn screw_dot(size_px: f32, metal: Hsla, slot: Hsla) -> impl IntoElement {
    div()
        .size(px(size_px))
        .rounded_full()
        .bg(metal)
        .border_1()
        .border_color(rgba(0x00000066))
        .flex()
        .items_center()
        .justify_center()
        .child(div().w(px(size_px * 0.65)).h(px(1.4)).bg(slot))
}

#[derive(Clone, Copy)]
enum FlipPalette {
    Cyber,
    Brass,
    Prism,
}

fn flip_card(digits: String, text_col: Hsla, top_bg: Hsla, bot_bg: Hsla, hinge_col: Hsla, border_col: Hsla, prism: bool) -> impl IntoElement {
    div()
        .relative()
        .flex_1()
        .h(px(108.0))
        .rounded(px(11.0))
        .overflow_hidden()
        .border_1()
        .border_color(border_col)
        .flex()
        .flex_col()
        .child(div().w_full().flex_1().bg(top_bg))
        .child(div().w_full().h(px(2.0)).bg(rgba(0x000000AA)))
        .child(div().w_full().flex_1().bg(bot_bg))
        // Left & right cylindrical mechanical hinge pins
        .child(
            div()
                .absolute()
                .top(px(46.0))
                .left(px(0.0))
                .w(px(4.5))
                .h(px(16.0))
                .rounded_r(px(2.0))
                .bg(hinge_col),
        )
        .child(
            div()
                .absolute()
                .top(px(46.0))
                .right(px(0.0))
                .w(px(4.5))
                .h(px(16.0))
                .rounded_l(px(2.0))
                .bg(hinge_col),
        )
        .when(prism, |d| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .border_1()
                    .border_color(rgba(0xE0F2FE44))
                    .rounded(px(11.0)),
            )
        })
        // Bold centered flip digits + horizontal split line
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(49.0))
                .font_weight(FontWeight::BOLD)
                .text_color(text_col)
                .child(digits),
        )
        .child(
            div()
                .absolute()
                .top(px(53.0))
                .left(px(4.0))
                .right(px(4.0))
                .h(px(1.5))
                .bg(rgba(0x06080CBA)),
        )
}

fn render_flip_clock(kind: FlipPalette, lt: ClockTime, elapsed_s: f32) -> AnyElement {
    let (h, ampm) = hour12(lt.hour);
    let (w_full, _, m_full, _) = date_parts(lt.year, lt.month, lt.day);
    let date_label = format!("{w_full}, {m_full} {}, {}", lt.day, lt.year);
    let sec_frac = (f32::from(lt.second) + f32::from(lt.millisecond) / 1000.0) / 60.0;

    match kind {
        FlipPalette::Cyber => {
            let chassis: Hsla = rgb(0x52575E).into();
            let inner_well: Hsla = rgb(0x14171D).into();
            let tile_top = rgb(0x282C33).into();
            let tile_bot = rgb(0x1D2127).into();
            let cyan: Hsla = rgb(0x38BDF8).into();
            let ring_canvas = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                    let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                    let r = f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5 - 3.0;
                    paint_ring(window, cx_p, cy_p, r, 2.5, 28, rgba(0x0EA5E938).into());
                    paint_arc(window, cx_p, cy_p, r, 2.8, 0.0, sec_frac * TAU, 36, cyan);
                },
            )
            .size_full();

            div()
                .size_full()
                .relative()
                .rounded(px(22.0))
                .bg(chassis)
                .border_2()
                .border_color(rgba(0x94A3B888))
                .p(px(12.0))
                .flex()
                .flex_col()
                .justify_between()
                // Corner screws + glowing cyan chassis edge accents
                .child(div().absolute().top(px(7.0)).left(px(7.0)).child(screw_dot(7.0, rgb(0x94A3B8).into(), rgb(0x1E293B).into())))
                .child(div().absolute().top(px(7.0)).right(px(7.0)).child(screw_dot(7.0, rgb(0x94A3B8).into(), rgb(0x1E293B).into())))
                .child(div().absolute().bottom(px(7.0)).left(px(7.0)).child(screw_dot(7.0, rgb(0x94A3B8).into(), rgb(0x1E293B).into())))
                .child(div().absolute().bottom(px(7.0)).right(px(7.0)).child(screw_dot(7.0, rgb(0x94A3B8).into(), rgb(0x1E293B).into())))
                .child(div().absolute().top(px(0.0)).left(px(56.0)).right(px(56.0)).h(px(2.0)).bg(cyan))
                .child(div().absolute().bottom(px(0.0)).left(px(56.0)).right(px(56.0)).h(px(2.0)).bg(cyan))
                // Header PM chip
                .child(
                    h_flex()
                        .w_full()
                        .px(px(6.0))
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .px(px(7.0))
                                .py(px(2.0))
                                .gap(px(5.0))
                                .rounded(px(5.0))
                                .bg(rgb(0x1E242C))
                                .border_1()
                                .border_color(rgba(0x7DD3FC55))
                                .items_center()
                                .child(div().text_size(px(9.5)).font_weight(FontWeight::BOLD).text_color(rgb(0xE2E8F0)).child(ampm))
                                .child(div().size(px(4.5)).rounded_full().bg(cyan)),
                        )
                        .child(div().text_size(px(7.5)).font_weight(FontWeight::MEDIUM).text_color(rgba(0xE2E8F077)).child("NEXUS // 01")),
                )
                // Twin flip chamber
                .child(
                    h_flex()
                        .w_full()
                        .p(px(5.0))
                        .gap(px(6.0))
                        .rounded(px(14.0))
                        .bg(inner_well)
                        .border_1()
                        .border_color(rgba(0x00000099))
                        .child(flip_card(format!("{h:02}"), rgb(0xF1F5F9).into(), tile_top, tile_bot, rgb(0x64748B).into(), rgba(0x38BDF82A).into(), false))
                        .child(flip_card(format!("{:02}", lt.minute), rgb(0xF1F5F9).into(), tile_top, tile_bot, rgb(0x64748B).into(), rgba(0x38BDF82A).into(), false)),
                )
                // Bottom technical strip + date plate + rotary seconds ring
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.0))
                                .child(div().text_size(px(6.8)).text_color(rgba(0xCBD5E199)).child("FLIP MECHANISM // SYS COMPONENT 01"))
                                .child(
                                    div()
                                        .w_full()
                                        .px(px(6.0))
                                        .py(px(4.0))
                                        .rounded(px(5.0))
                                        .bg(rgb(0x14181F))
                                        .border_1()
                                        .border_color(rgba(0x64748B66))
                                        .text_size(px(8.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(0xE2E8F0))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(date_label),
                                ),
                        )
                        .child(
                            div()
                                .relative()
                                .size(px(42.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(rgb(0x11151C))
                                .border_1()
                                .border_color(rgb(0x64748B))
                                .child(ring_canvas)
                                .child(
                                    div()
                                        .size_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(0x7DD3FC))
                                        .child(format!("{:02}s", lt.second)),
                                ),
                        ),
                )
                .into_any_element()
        }
        FlipPalette::Brass => {
            let chassis: Hsla = rgb(0x3D403A).into();
            let brass: Hsla = rgb(0xC8A464).into();
            let amber: Hsla = rgb(0xFBBF77).into();
            let ivory: Hsla = rgb(0xF4F3EE).into();
            let tile_top = rgb(0x272824).into();
            let tile_bot = rgb(0x1E1F1B).into();
            let ring_canvas = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                    let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                    let r = f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5 - 3.0;
                    paint_ring(window, cx_p, cy_p, r, 2.0, 28, rgba(0xC8A46444).into());
                    paint_arc(window, cx_p, cy_p, r, 2.6, 0.0, sec_frac * TAU, 36, brass);
                },
            )
            .size_full();

            div()
                .size_full()
                .relative()
                .rounded(px(22.0))
                .bg(chassis)
                .border_2()
                .border_color(rgba(0xA8906066))
                .p(px(12.0))
                .flex()
                .flex_col()
                .justify_between()
                // Top & side brass knurled knobs accents
                .child(div().absolute().top(px(0.0)).left(px(138.0)).w(px(26.0)).h(px(3.5)).rounded_b(px(2.0)).bg(brass))
                .child(div().absolute().top(px(0.0)).left(px(170.0)).w(px(22.0)).h(px(3.5)).rounded_b(px(2.0)).bg(brass))
                .child(div().absolute().left(px(0.0)).top(px(88.0)).w(px(3.5)).h(px(28.0)).rounded_r(px(2.0)).bg(brass))
                .child(div().absolute().right(px(0.0)).top(px(88.0)).w(px(3.5)).h(px(28.0)).rounded_l(px(2.0)).bg(brass))
                // Header: brass PM nameplate + perforated speaker grille
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            h_flex()
                                .px(px(7.0))
                                .py(px(2.5))
                                .gap(px(4.0))
                                .rounded(px(4.0))
                                .bg(rgb(0x9E804C))
                                .border_1()
                                .border_color(brass)
                                .items_center()
                                .child(div().size(px(3.5)).rounded_full().bg(rgb(0x2B2418)))
                                .child(div().text_size(px(9.5)).font_weight(FontWeight::BOLD).text_color(rgb(0x1E1B16)).child(ampm))
                                .child(div().size(px(3.5)).rounded_full().bg(rgb(0x2B2418))),
                        )
                        .child(
                            h_flex()
                                .flex_1()
                                .flex_wrap()
                                .gap(px(2.5))
                                .child(div().w_full().h(px(3.0)).rounded(px(2.0)).bg(rgba(0x181816BB)))
                                .child(div().w_full().h(px(3.0)).rounded(px(2.0)).bg(rgba(0x18181688))),
                        ),
                )
                // Twin flip chamber (amber hours + ivory minutes)
                .child(
                    h_flex()
                        .w_full()
                        .p(px(5.0))
                        .gap(px(6.0))
                        .rounded(px(14.0))
                        .bg(rgb(0x191A17))
                        .border_1()
                        .border_color(rgba(0x00000099))
                        .child(flip_card(format!("{h:02}"), amber, tile_top, tile_bot, brass, rgba(0xC8A46444).into(), false))
                        .child(flip_card(format!("{:02}", lt.minute), ivory, tile_top, tile_bot, brass, rgba(0xC8A46444).into(), false)),
                )
                // Riveted brushed-brass plaque + knurled brass seconds ring
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .px(px(6.0))
                                .py(px(6.0))
                                .gap(px(4.0))
                                .rounded(px(5.0))
                                .bg(rgb(0x98825B))
                                .border_1()
                                .border_color(brass)
                                .items_center()
                                .child(div().size(px(3.5)).rounded_full().bg(rgb(0x2F291D)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(8.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(0x1E1B16))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(date_label),
                                )
                                .child(div().size(px(3.5)).rounded_full().bg(rgb(0x2F291D))),
                        )
                        .child(
                            div()
                                .relative()
                                .size(px(42.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(rgb(0x1D1E1A))
                                .border_2()
                                .border_color(brass)
                                .child(ring_canvas)
                                .child(
                                    div()
                                        .size_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ivory)
                                        .child(format!("{:02}s", lt.second)),
                                ),
                        ),
                )
                .into_any_element()
        }
        FlipPalette::Prism => {
            let cyan: Hsla = rgb(0x67E8F9).into();
            let violet: Hsla = rgb(0xC084FC).into();
            let gold: Hsla = rgb(0xD4AF37).into();
            let gear_angle = elapsed_s * 0.9;
            let center_gears = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                    let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                    paint_gear(window, cx_p, cy_p - 12.0, 12.0, 10, gear_angle, gold, rgba(0xD4AF37AA).into());
                    paint_gear(window, cx_p, cy_p + 12.0, 10.0, 8, -gear_angle * 1.25, rgb(0xF59E0B).into(), rgba(0xF59E0BAA).into());
                },
            )
            .size_full();
            let ring_canvas = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                    let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                    let r = f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5 - 3.0;
                    paint_ring(window, cx_p, cy_p, r, 2.0, 28, rgba(0xA855F744).into());
                    paint_arc(window, cx_p, cy_p, r, 2.8, 0.0, sec_frac * TAU, 36, cyan);
                },
            )
            .size_full();

            div()
                .size_full()
                .relative()
                .rounded(px(22.0))
                .bg(rgba(0x131624EC))
                .border_2()
                .border_color(rgba(0xA5F3FC66))
                .p(px(12.0))
                .flex()
                .flex_col()
                .justify_between()
                // Top & bottom dichroic prism structural rails
                .child(div().absolute().top(px(0.0)).left(px(16.0)).right(px(16.0)).h(px(3.5)).rounded_b(px(3.0)).bg(rgba(0xE0F2FEAA)))
                .child(div().absolute().bottom(px(0.0)).left(px(16.0)).right(px(16.0)).h(px(3.5)).rounded_t(px(3.0)).bg(rgba(0xC084FCAA)))
                // Hex prism PM badge
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(9.0))
                                .bg(rgba(0x38BDF824))
                                .border_1()
                                .border_color(rgba(0xA5F3FCAA))
                                .text_size(px(10.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xF8FAFC))
                                .child(ampm),
                        )
                        .child(div().text_size(px(8.0)).font_weight(FontWeight::MEDIUM).text_color(rgba(0xC4B5FDAA)).child("AETHER PRISM")),
                )
                // Twin iridescent crystal cards + center exposed brass gears
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(110.0))
                        .flex()
                        .items_center()
                        .gap(px(14.0))
                        .child(flip_card(format!("{h:02}"), rgb(0xE0F2FE).into(), rgba(0x38BDF822).into(), rgba(0x6366F128).into(), rgba(0xCBD5E1AA).into(), rgba(0xA5F3FC77).into(), true))
                        .child(flip_card(format!("{:02}", lt.minute), rgb(0xFDE68A).into(), rgba(0xC084FC24).into(), rgba(0xF59E0B22).into(), rgba(0xCBD5E1AA).into(), rgba(0xFDE68A66).into(), true))
                        .child(div().absolute().top(px(28.0)).bottom(px(28.0)).left(px(86.0)).right(px(86.0)).child(center_gears)),
                )
                // Lower crystal bar + orbital seconds jewel
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px(px(8.0))
                                .py(px(5.0))
                                .rounded(px(9.0))
                                .bg(rgba(0x1E293BAA))
                                .border_1()
                                .border_color(rgba(0xA5F3FC55))
                                .text_size(px(8.2))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(0xE2E8F0))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(format!("{}, {} {}, {}", w_full, m_full, lt.day, lt.year)),
                        )
                        .child(
                            div()
                                .relative()
                                .size(px(40.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(rgba(0x0F172ACC))
                                .border_1()
                                .border_color(violet)
                                .child(ring_canvas)
                                .child(
                                    div()
                                        .size_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(cyan)
                                        .child(format!("{:02}s", lt.second)),
                                ),
                        ),
                )
                .into_any_element()
        }
    }
}

#[derive(Clone, Copy)]
enum AnalogPalette {
    Cyber,
    Brass,
    Prism,
}

fn render_analog_clock(kind: AnalogPalette, lt: ClockTime, elapsed_s: f32) -> AnyElement {
    let sec_f = f32::from(lt.second) + f32::from(lt.millisecond) / 1000.0;
    let min_f = f32::from(lt.minute) + sec_f / 60.0;
    let hr_f = f32::from(lt.hour % 12) + min_f / 60.0;
    let h_ang = (hr_f / 12.0) * TAU;
    let m_ang = (min_f / 60.0) * TAU;
    let s_ang = (sec_f / 60.0) * TAU;
    let (_, w_short, _, m_short) = date_parts(lt.year, lt.month, lt.day);
    let date_sub = format!("{w_short} • {m_short} {}", lt.year);

    let (outer_bg, bezel_col, accent, alt_accent, hand_col, sub_bg): (Hsla, Hsla, Hsla, Hsla, Hsla, Hsla) = match kind {
        AnalogPalette::Cyber => (rgb(0x161B22).into(), rgb(0x64748B).into(), rgb(0x38BDF8).into(), rgb(0xE0F2FE).into(), rgb(0xCBD5E1).into(), rgb(0x0F172A).into()),
        AnalogPalette::Brass => (rgb(0x191A1C).into(), rgb(0xC5A059).into(), rgb(0xFBBF77).into(), rgb(0x67E8F9).into(), rgb(0xF3EAD8).into(), rgb(0x111214).into()),
        AnalogPalette::Prism => (rgb(0x0E1324).into(), rgb(0x9A8468).into(), rgb(0x67E8F9).into(), rgb(0xC084FC).into(), rgb(0xE0F2FE).into(), rgb(0x171F3A).into()),
    };

    let dial_canvas = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let r = f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5 - 8.0;

            // Fluted coin-edge outer ring ticks
            for i in 0..72 {
                let a = (i as f32 / 72.0) * TAU;
                let mut f = PathBuilder::stroke(px(1.8));
                f.move_to(point(px(cx_p + a.cos() * (r + 1.0)), px(cy_p + a.sin() * (r + 1.0))));
                f.line_to(point(px(cx_p + a.cos() * (r + 5.0)), px(cy_p + a.sin() * (r + 5.0))));
                if let Ok(p) = f.build() {
                    window.paint_path(p, Hsla { a: 0.65, ..bezel_col });
                }
            }
            paint_ring(window, cx_p, cy_p, r, 2.2, 64, bezel_col);
            paint_ring(window, cx_p, cy_p, r - 11.0, 1.0, 64, Hsla { a: 0.35, ..bezel_col });

            match kind {
                AnalogPalette::Cyber | AnalogPalette::Brass => {
                    // Counter-rotating mechanical skeleton gears inside inner skeleton bridge
                    let g_col = if matches!(kind, AnalogPalette::Brass) {
                        rgb(0xB49052).into()
                    } else {
                        rgb(0x64748B).into()
                    };
                    paint_ring(window, cx_p, cy_p, r * 0.52, 1.8, 48, Hsla { a: 0.5, ..accent });
                    paint_gear(window, cx_p - 18.0, cy_p - 10.0, 24.0, 12, elapsed_s * 0.55, g_col, Hsla { a: 0.55, ..g_col });
                    paint_gear(window, cx_p + 18.0, cy_p + 6.0, 20.0, 10, -elapsed_s * 0.66, g_col, Hsla { a: 0.55, ..g_col });
                    paint_gear(window, cx_p - 4.0, cy_p + 22.0, 14.0, 8, elapsed_s * 0.9, accent, Hsla { a: 0.4, ..accent });
                }
                AnalogPalette::Prism => {
                    // Starfield reticle + celestial gimbal rings + skeleton gold wheels
                    paint_ring(window, cx_p, cy_p, r * 0.62, 1.2, 48, Hsla { a: 0.45, ..accent });
                    paint_ring(window, cx_p, cy_p, r * 0.44, 1.2, 48, Hsla { a: 0.45, ..alt_accent });
                    let pts = [(-38.0, -34.0), (-12.0, -52.0), (24.0, -40.0), (42.0, -12.0), (-44.0, 18.0), (36.0, 26.0)];
                    let mut star = PathBuilder::stroke(px(0.9));
                    for (idx, (dx, dy)) in pts.iter().enumerate() {
                        let p = point(px(cx_p + *dx), px(cy_p + *dy));
                        if idx == 0 { star.move_to(p); } else { star.line_to(p); }
                    }
                    if let Ok(p) = star.build() {
                        window.paint_path(p, rgba(0xA5F3FC44));
                    }
                    paint_gear(window, cx_p, cy_p, 26.0, 12, elapsed_s * 0.45, rgb(0xD4AF37).into(), rgba(0xC084FC88).into());
                }
            }

            // 60 minute ticks + 12 luminous baton indices
            for i in 0..60 {
                let a = (i as f32 / 60.0) * TAU;
                let major = i % 5 == 0;
                let inner = r - if major { 21.0 } else { 15.0 };
                let outer = r - 12.0;
                let col = if major {
                    if matches!(kind, AnalogPalette::Brass) && i % 10 != 0 {
                        alt_accent
                    } else if matches!(kind, AnalogPalette::Brass) {
                        accent
                    } else {
                        alt_accent
                    }
                } else {
                    rgba(0xFFFFFF44).into()
                };
                let mut tick = PathBuilder::stroke(px(if major { 3.2 } else { 1.0 }));
                tick.move_to(point(px(cx_p + a.sin() * inner), px(cy_p - a.cos() * inner)));
                tick.line_to(point(px(cx_p + a.sin() * outer), px(cy_p - a.cos() * outer)));
                if let Ok(p) = tick.build() {
                    window.paint_path(p, col);
                }
            }

            // Precision tapered luminous hands
            paint_hand(window, cx_p, cy_p, h_ang, r * 0.46, 10.0, 5.2, hand_col);
            paint_hand(window, cx_p, cy_p, h_ang, r * 0.42, 4.0, 2.2, accent);
            paint_hand(window, cx_p, cy_p, m_ang, r * 0.72, 12.0, 3.8, hand_col);
            paint_hand(window, cx_p, cy_p, m_ang, r * 0.68, 6.0, 1.8, alt_accent);
            paint_hand(window, cx_p, cy_p, s_ang, r * 0.80, 18.0, 1.6, if matches!(kind, AnalogPalette::Prism) { alt_accent } else { accent });
        },
    )
    .size_full();

    div()
        .size_full()
        .relative()
        .rounded_full()
        .bg(outer_bg)
        .border_2()
        .border_color(bezel_col)
        .child(dial_canvas)
        // Cardinal prism lugs on PrismAnalog
        .when(matches!(kind, AnalogPalette::Prism), |d| {
            d.child(div().absolute().top(px(0.0)).left(px(108.0)).size(px(12.0)).rounded_full().bg(bezel_col))
                .child(div().absolute().bottom(px(0.0)).left(px(108.0)).size(px(12.0)).rounded_full().bg(bezel_col))
                .child(div().absolute().left(px(0.0)).top(px(108.0)).size(px(12.0)).rounded_full().bg(bezel_col))
                .child(div().absolute().right(px(0.0)).top(px(108.0)).size(px(12.0)).rounded_full().bg(bezel_col))
        })
        // Bottom day aperture + caption
        .child(
            div()
                .absolute()
                .bottom(px(28.0))
                .left(px(64.0))
                .w(px(100.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(2.0))
                .child(div().text_size(px(6.8)).font_weight(FontWeight::BOLD).text_color(rgba(0xCBD5E1BB)).child(date_sub))
                .child(
                    div()
                        .size(px(24.0))
                        .rounded(px(if matches!(kind, AnalogPalette::Prism) { 7.0 } else { 12.0 }))
                        .bg(sub_bg)
                        .border_1()
                        .border_color(bezel_col)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(alt_accent)
                        .child(format!("{}", lt.day)),
                ),
        )
        // Center jewel pivot pin
        .child(
            div()
                .absolute()
                .top(px(109.0))
                .left(px(109.0))
                .size(px(10.0))
                .rounded_full()
                .bg(bezel_col)
                .border_1()
                .border_color(accent),
        )
        .into_any_element()
}

#[derive(Clone, Copy)]
enum HudPalette {
    Cyber,
    Brass,
    Prism,
}

fn render_hud_clock(kind: HudPalette, lt: ClockTime, temp_str: String, bat_pct: Option<u8>) -> AnyElement {
    let (h, ampm) = hour12(lt.hour);
    let (w_full, _, m_full, _) = date_parts(lt.year, lt.month, lt.day);
    let date_line = format!("{w_full} • {m_full} {}, {}", lt.day, lt.year);
    let sec_i = lt.second.min(59) as usize;
    let bat_txt = bat_pct.map_or_else(|| String::from("--"), |p| format!("{p}%"));

    match kind {
        HudPalette::Cyber => {
            let cyan: Hsla = rgb(0x67E8F9).into();
            let active_segs = ((sec_i + 1) * 28 / 60).clamp(1, 28);
            div()
                .size_full()
                .relative()
                .rounded(px(22.0))
                .bg(rgba(0x161E2BE6))
                .border_2()
                .border_color(rgba(0x38BDF877))
                .p(px(14.0))
                .flex()
                .flex_col()
                .justify_between()
                // Neon edge light bars
                .child(div().absolute().left(px(1.0)).top(px(54.0)).bottom(px(54.0)).w(px(2.5)).rounded_full().bg(cyan))
                .child(div().absolute().right(px(1.0)).top(px(54.0)).bottom(px(54.0)).w(px(2.5)).rounded_full().bg(cyan))
                // Header digits + right PM pill + mechanical rolling sec drum
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .items_baseline()
                                .child(div().text_size(px(50.0)).font_weight(FontWeight::BOLD).text_color(rgb(0xE0F2FE)).child(format!("{h:02}:{:02}", lt.minute))),
                        )
                        .child(
                            v_flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .px(px(8.0))
                                        .py(px(2.0))
                                        .rounded_full()
                                        .bg(rgb(0x1E293B))
                                        .border_1()
                                        .border_color(cyan)
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(0xE0F2FE))
                                        .child(ampm),
                                )
                                .child(
                                    div()
                                        .w(px(34.0))
                                        .py(px(4.0))
                                        .rounded(px(6.0))
                                        .bg(rgb(0x0F172A))
                                        .border_1()
                                        .border_color(rgba(0x94A3B866))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(0xF8FAFC))
                                        .child(format!("{:02}", lt.second)),
                                ),
                        ),
                )
                // Middle segmented LED bar + "XXs" callout tag
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(4.0))
                        .child(
                            h_flex()
                                .w_full()
                                .justify_center()
                                .child(
                                    div()
                                        .px(px(8.0))
                                        .py(px(1.5))
                                        .rounded_full()
                                        .bg(rgb(0x0C4A6E))
                                        .border_1()
                                        .border_color(cyan)
                                        .text_size(px(9.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(0xE0F2FE))
                                        .child(format!("{:02}s", lt.second)),
                                ),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .p(px(3.0))
                                .gap(px(2.0))
                                .rounded_full()
                                .bg(rgb(0x0F172A))
                                .border_1()
                                .border_color(rgba(0x38BDF844))
                                .children((0..28).map(move |i| {
                                    let on = i < active_segs;
                                    let col: Hsla = if i + 1 == active_segs {
                                        rgb(0xE0F2FE).into()
                                    } else if on {
                                        cyan
                                    } else {
                                        rgba(0x33415555).into()
                                    };
                                    div().flex_1().h(px(7.0)).rounded(px(1.5)).bg(col)
                                })),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .text_size(px(8.0))
                                .text_color(rgba(0xCBD5E188))
                                .child("00s")
                                .child("60s"),
                        ),
                )
                // Footer date + temp + battery
                .child(
                    h_flex()
                        .w_full()
                        .pt(px(5.0))
                        .border_t_1()
                        .border_color(rgba(0x94A3B833))
                        .items_center()
                        .justify_between()
                        .gap(px(4.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(8.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(0xCBD5E1))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(date_line),
                        )
                        .child(
                            h_flex()
                                .gap(px(5.0))
                                .items_center()
                                .flex_shrink_0()
                                .child(Icon::new(L::Thermometer).size(px(10.0)).text_color(cyan))
                                .child(div().text_size(px(8.5)).text_color(rgb(0xE2E8F0)).child(temp_str))
                                .child(Icon::new(L::Battery).size(px(11.0)).text_color(rgba(0xCBD5E1BB)))
                                .child(div().text_size(px(8.0)).text_color(rgba(0xCBD5E1AA)).child(bat_txt)),
                        ),
                )
                .into_any_element()
        }
        HudPalette::Brass => {
            let brass: Hsla = rgb(0xC8A464).into();
            let amber: Hsla = rgb(0xFDBA74).into();
            let cyan: Hsla = rgb(0x67E8F9).into();
            let active_segs = ((sec_i + 1) * 28 / 60).clamp(1, 28);
            div()
                .size_full()
                .relative()
                .rounded(px(18.0))
                .bg(rgba(0x1E1F21EB))
                .border_2()
                .border_color(rgba(0x94805A88))
                .p(px(15.0))
                .flex()
                .flex_col()
                .justify_between()
                // 4 corner brass hex dome screws
                .child(div().absolute().top(px(7.0)).left(px(7.0)).child(screw_dot(8.0, brass, rgb(0x3B2E1A).into())))
                .child(div().absolute().top(px(7.0)).right(px(7.0)).child(screw_dot(8.0, brass, rgb(0x3B2E1A).into())))
                .child(div().absolute().bottom(px(7.0)).left(px(7.0)).child(screw_dot(8.0, brass, rgb(0x3B2E1A).into())))
                .child(div().absolute().bottom(px(7.0)).right(px(7.0)).child(screw_dot(8.0, brass, rgb(0x3B2E1A).into())))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .items_center()
                                .text_size(px(46.0))
                                .font_weight(FontWeight::BOLD)
                                .child(div().text_color(amber).child(format!("{h:02}")))
                                .child(div().text_color(cyan).child(":"))
                                .child(div().text_color(amber).child(format!("{:02}", lt.minute))),
                        )
                        .child(
                            v_flex()
                                .p(px(4.0))
                                .gap(px(4.0))
                                .rounded(px(8.0))
                                .bg(rgb(0x2B2822))
                                .border_1()
                                .border_color(brass)
                                .items_center()
                                .child(div().text_size(px(9.5)).font_weight(FontWeight::BOLD).text_color(amber).child(ampm))
                                .child(
                                    div()
                                        .w(px(30.0))
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .bg(rgb(0x141517))
                                        .border_1()
                                        .border_color(rgba(0xC8A46466))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(0xF8FAFC))
                                        .child(format!("{:02}", lt.second)),
                                ),
                        ),
                )
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(4.0))
                        .child(
                            h_flex()
                                .w_full()
                                .justify_center()
                                .child(div().text_size(px(9.0)).font_weight(FontWeight::BOLD).text_color(cyan).child(format!("{:02}s", lt.second))),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .p(px(2.5))
                                .gap(px(2.0))
                                .rounded(px(5.0))
                                .bg(rgb(0x121315))
                                .border_1()
                                .border_color(rgba(0xC8A46455))
                                .children((0..28).map(move |i| {
                                    let on = i < active_segs;
                                    let col: Hsla = if i + 1 == active_segs {
                                        cyan
                                    } else if on {
                                        amber
                                    } else {
                                        rgba(0x3F3F4655).into()
                                    };
                                    div().flex_1().h(px(6.5)).rounded(px(1.5)).bg(col)
                                })),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .text_size(px(7.5))
                                .text_color(rgba(0xD6D3CD88))
                                .child("00s")
                                .child("10s")
                                .child("20s")
                                .child("30s")
                                .child("40s")
                                .child("50s")
                                .child("60s"),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .pt(px(5.0))
                        .border_t_1()
                        .border_color(rgba(0xC8A46444))
                        .items_center()
                        .justify_between()
                        .gap(px(4.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(8.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(0xE7E5E4))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(date_line),
                        )
                        .child(
                            h_flex()
                                .gap(px(4.0))
                                .items_center()
                                .flex_shrink_0()
                                .child(Icon::new(L::Thermometer).size(px(10.0)).text_color(amber))
                                .child(div().text_size(px(8.5)).text_color(rgb(0xF5F5F4)).child(temp_str))
                                .child(Icon::new(L::Battery).size(px(11.0)).text_color(brass))
                                .child(div().text_size(px(8.0)).text_color(rgba(0xE7E5E4AA)).child(bat_txt)),
                        ),
                )
                .into_any_element()
        }
        HudPalette::Prism => {
            let cyan: Hsla = rgb(0x67E8F9).into();
            let violet: Hsla = rgb(0xE879F9).into();
            let sec_frac = f32::from(lt.second) / 60.0;
            // J-curved iridescent seconds plasma tube
            let j_bar = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    let pts = 24usize;
                    let path_pt = |t: f32| -> Point<Pixels> {
                        if t < 0.72 {
                            let u = t / 0.72;
                            point(px(ox + 12.0 + u * (w - 38.0)), px(oy + h - 8.0))
                        } else {
                            let u = (t - 0.72) / 0.28;
                            let cx_a = ox + w - 26.0;
                            let cy_a = oy + h - 22.0;
                            let ang = (1.0 - u) * (TAU * 0.25);
                            point(px(cx_a + ang.cos() * 14.0), px(cy_a + ang.sin() * 14.0 - u * 16.0))
                        }
                    };
                    let mut bg_pb = PathBuilder::stroke(px(5.0));
                    for i in 0..=pts {
                        let pt = path_pt(i as f32 / pts as f32);
                        if i == 0 { bg_pb.move_to(pt); } else { bg_pb.line_to(pt); }
                    }
                    if let Ok(p) = bg_pb.build() {
                        window.paint_path(p, rgba(0x33415588));
                    }
                    let lit = (sec_frac * pts as f32).round().max(1.0) as usize;
                    let mut fg_pb = PathBuilder::stroke(px(5.0));
                    for i in 0..=lit {
                        let pt = path_pt(i as f32 / pts as f32);
                        if i == 0 { fg_pb.move_to(pt); } else { fg_pb.line_to(pt); }
                    }
                    if let Ok(p) = fg_pb.build() {
                        window.paint_path(p, cyan);
                    }
                    let tip = path_pt(sec_frac.max(0.02));
                    let mut knob = PathBuilder::stroke(px(9.0));
                    knob.move_to(tip);
                    knob.line_to(point(tip.x + px(0.4), tip.y));
                    if let Ok(p) = knob.build() {
                        window.paint_path(p, rgb(0xFFFFFF));
                    }
                },
            )
            .w_full()
            .h(px(46.0));

            div()
                .size_full()
                .relative()
                .rounded(px(20.0))
                .bg(rgba(0x14182CEC))
                .border_2()
                .border_color(rgba(0xE0F2FE88))
                .p(px(14.0))
                .flex()
                .flex_col()
                .justify_between()
                .child(div().absolute().top(px(0.0)).left(px(0.0)).right(px(0.0)).h(px(3.0)).rounded_t(px(20.0)).bg(rgba(0xC084FCAA)))
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_start()
                        .child(
                            h_flex()
                                .items_baseline()
                                .gap(px(5.0))
                                .child(div().text_size(px(46.0)).font_weight(FontWeight::BOLD).text_color(rgb(0xF8FAFC)).child(format!("{h:02}:{:02}", lt.minute)))
                                .child(div().text_size(px(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(violet).child(format!("{:02}", lt.second))),
                        )
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(4.0))
                                .rounded(px(10.0))
                                .bg(rgba(0x38BDF824))
                                .border_1()
                                .border_color(rgba(0xA5F3FCAA))
                                .text_size(px(10.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xFFFFFF))
                                .child(ampm),
                        ),
                )
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(2.0))
                        .child(
                            h_flex()
                                .w_full()
                                .justify_center()
                                .child(div().text_size(px(9.5)).font_weight(FontWeight::BOLD).text_color(rgb(0xE0F2FE)).child(format!("{:02}s", lt.second))),
                        )
                        .child(j_bar)
                        .child(
                            h_flex()
                                .w_full()
                                .px(px(6.0))
                                .justify_between()
                                .text_size(px(7.5))
                                .text_color(rgba(0xCBD5E199))
                                .child("00s")
                                .child("20s")
                                .child("40s")
                                .child("60s"),
                        ),
                )
                // Crystal plinth pedestal base
                .child(
                    div()
                        .w_full()
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(8.0))
                        .bg(rgba(0x1E293BAA))
                        .border_1()
                        .border_color(rgba(0xA5F3FC66))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(8.2))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(0xE2E8F0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(date_line),
                )
                .into_any_element()
        }
    }
}

pub fn render_clock(style: EasyClockStyle, lt: ClockTime, elapsed_s: f32, temp_str: String, bat_pct: Option<u8>) -> AnyElement {
    match style {
        EasyClockStyle::CyberFlip => render_flip_clock(FlipPalette::Cyber, lt, elapsed_s),
        EasyClockStyle::BrassFlip => render_flip_clock(FlipPalette::Brass, lt, elapsed_s),
        EasyClockStyle::PrismFlip => render_flip_clock(FlipPalette::Prism, lt, elapsed_s),
        EasyClockStyle::CyberAnalog => render_analog_clock(AnalogPalette::Cyber, lt, elapsed_s),
        EasyClockStyle::BrassAnalog => render_analog_clock(AnalogPalette::Brass, lt, elapsed_s),
        EasyClockStyle::PrismAnalog => render_analog_clock(AnalogPalette::Prism, lt, elapsed_s),
        EasyClockStyle::CyberHud => render_hud_clock(HudPalette::Cyber, lt, temp_str, bat_pct),
        EasyClockStyle::BrassTelemetry => render_hud_clock(HudPalette::Brass, lt, temp_str, bat_pct),
        EasyClockStyle::PrismDigital => render_hud_clock(HudPalette::Prism, lt, temp_str, bat_pct),
    }
}
