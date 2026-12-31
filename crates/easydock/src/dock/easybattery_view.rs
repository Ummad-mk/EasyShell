//! EasyBattery view with Lenovo Conservation (Bypass Charging), Top Up Force Charging,
//! 40°C Heat Protection, luminous liquid-glass charge slider, detailed telemetry power-flow
//! hero card with live waveform sparkline, smooth curved Sankey ribbons with embedded
//! curved component gauges, expandable details drawer, and top energy consumers card.

use std::collections::VecDeque;
use std::f32::consts::TAU;

use crate::t;
use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::sysmon::{BatteryDetail, ConservationState, Snapshot};

use super::sysmon_panel::{AMBER_RGB, CYAN_RGB, GREEN_RGB, HEAT_LIMIT_C, RED_RGB, SysMonView, Tab, format_temp, ring_gauge, toggle_pill};

const EMERALD_RGB: u32 = 0x10B981;
const VIOLET_RGB: u32 = 0xA855F7;
const ORANGE_RGB: u32 = 0xF97316;

pub struct BatteryViewState<'a> {
    pub snap: &'a Snapshot,
    pub cpu_history: &'a VecDeque<(u8, u8)>,
    pub expanded: bool,
    pub details_open: bool,
    pub awake_on: bool,
    pub heat_protection: bool,
    pub heat_tripped: bool,
    pub top_up_force: bool,
    pub fahrenheit: bool,
}

fn lerp_rgb(a: u32, b: u32, t: f32, alpha: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    let ar = ((a >> 16) & 0xFF) as f32;
    let ag = ((a >> 8) & 0xFF) as f32;
    let ab = (a & 0xFF) as f32;
    let br = ((b >> 16) & 0xFF) as f32;
    let bg = ((b >> 8) & 0xFF) as f32;
    let bb = (b & 0xFF) as f32;
    let r = (ar + (br - ar) * t).round().clamp(0.0, 255.0) as u32;
    let g = (ag + (bg - ag) * t).round().clamp(0.0, 255.0) as u32;
    let bl = (ab + (bb - ab) * t).round().clamp(0.0, 255.0) as u32;
    let mut c: Hsla = rgb((r << 16) | (g << 8) | bl).into();
    c.a = alpha;
    c
}

fn paint_circle(window: &mut Window, cx: f32, cy: f32, r: f32, color: Hsla) {
    if r <= 0.25 {
        return;
    }
    let segs = 20usize;
    let mut pb = PathBuilder::fill();
    for i in 0..segs {
        let ang = (i as f32 / segs as f32) * TAU;
        let p = point(px(cx + r * ang.cos()), px(cy + r * ang.sin()));
        if i == 0 {
            pb.move_to(p);
        } else {
            pb.line_to(p);
        }
    }
    pb.close();
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

fn paint_ring(window: &mut Window, cx: f32, cy: f32, r: f32, stroke: f32, color: Hsla) {
    if r <= 0.25 {
        return;
    }
    let segs = 24usize;
    let mut pb = PathBuilder::stroke(px(stroke));
    for i in 0..=segs {
        let ang = (i as f32 / segs as f32) * TAU;
        let p = point(px(cx + r * ang.cos()), px(cy + r * ang.sin()));
        if i == 0 {
            pb.move_to(p);
        } else {
            pb.line_to(p);
        }
    }
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

/// How long is left: on the battery, until it is empty (Windows' own estimate); charging, until full, or until the 80 % limit,
/// worked out from the power going in.
fn time_left(b: &BatteryDetail, minutes_left: Option<u32>, limit_on: bool) -> Option<String> {
    let span = |m: u32| if m >= 60 { format!("{} h {} min", m / 60, m % 60) } else { format!("{m} min") };
    if b.discharging {
        return minutes_left.filter(|&m| m > 0).map(|m| format!("{} left", span(m)));
    }
    let goal = b.full_charged_wh * if limit_on { 0.8 } else { 1.0 };
    let minutes = (goal - b.remaining_wh) / b.power_w * 60.0;
    (b.charging && b.power_w > 0.5 && minutes >= 1.0)
        .then(|| format!("About {} to {}", span(minutes.round() as u32), if limit_on { "80 %" } else { "full" }))
}

/// A machine without a battery: there is nothing to draw but that, and what it is doing.
fn no_battery(s: &Snapshot, fg: Hsla, chip_bg: Hsla) -> AnyElement {
    let row = |label: &'static str, value: String| {
        h_flex()
            .w_full()
            .justify_between()
            .text_size(px(12.0))
            .child(div().text_color(Hsla { a: 0.72, ..fg }).child(label))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(value))
    };
    v_flex()
        .w_full()
        .gap(px(12.0))
        .child(
            v_flex()
                .w_full()
                .p(px(16.0))
                .gap(px(6.0))
                .items_center()
                .rounded(px(14.0))
                .bg(chip_bg)
                .child(Icon::new(L::Plug).size(px(28.0)).text_color(fg))
                .child(div().text_size(px(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(t!("Bu bilgisayarda pil yok")))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_center()
                        .text_color(Hsla { a: 0.72, ..fg })
                        .child(t!("Şebekeden çalıştığı için gösterilecek şarj, sağlık veya şarj sınırı yok.")),
                ),
        )
        .child(
            v_flex()
                .w_full()
                .p(px(14.0))
                .gap(px(6.0))
                .rounded(px(14.0))
                .bg(chip_bg)
                .child(row("Processor", format!("{}%", s.cpu_pct)))
                .child(row("Graphics", s.gpu_power_w.map_or_else(|| format!("{}%", s.gpu_util_pct.unwrap_or_default()), |w| format!("{w:.1} W"))))
                .child(row("Memory", format!("{}%", s.ram_pct))),
        )
        .into_any_element()
}

/// Luminous horizontal charge slider track: emerald -> teal -> cyan gradient fill,
/// optional 80% limit notch, and a glowing cyan-white orb thumb at the current charge level.
fn charge_slider_canvas(pct_frac: f32, cons_on: bool, low_battery: bool, dark: bool) -> impl IntoElement {
    let track_bg: Hsla = if dark { rgba(0xFFFFFF18).into() } else { rgba(0x00000016).into() };
    let track_rim: Hsla = if dark { rgba(0xFFFFFF24).into() } else { rgba(0x0000001E).into() };
    let (start_rgb, end_rgb) = if low_battery { (RED_RGB, AMBER_RGB) } else { (EMERALD_RGB, CYAN_RGB) };

    canvas(
        move |_, _, _| {},
        move |bounds, _, window, _| {
            let x0 = f32::from(bounds.origin.x) + 6.0;
            let w = (f32::from(bounds.size.width) - 12.0).max(16.0);
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let bar_h = 7.5_f32;
            let half = bar_h * 0.5;

            // Recessed pill track
            let mut tr = PathBuilder::stroke(px(bar_h));
            tr.move_to(point(px(x0), px(cy)));
            tr.line_to(point(px(x0 + w), px(cy)));
            if let Ok(p) = tr.build() {
                window.paint_path(p, track_bg);
            }
            paint_circle(window, x0, cy, half, track_bg);
            paint_circle(window, x0 + w, cy, half, track_bg);

            // Subtle upper rim highlight on track
            let mut rim = PathBuilder::stroke(px(0.8));
            rim.move_to(point(px(x0), px(cy - half)));
            rim.line_to(point(px(x0 + w), px(cy - half)));
            if let Ok(p) = rim.build() {
                window.paint_path(p, track_rim);
            }

            // Smooth multi-stop gradient fill up to pct_frac
            let fill_w = (w * pct_frac.clamp(0.0, 1.0)).max(2.0);
            let segs = 24usize;
            for i in 0..segs {
                let t0 = i as f32 / segs as f32;
                let t1 = (i + 1) as f32 / segs as f32;
                let sx0 = x0 + fill_w * t0;
                let sx1 = x0 + fill_w * t1 + 0.6;
                let col = lerp_rgb(start_rgb, end_rgb, (t0 + t1) * 0.5, 0.96);
                let mut seg = PathBuilder::stroke(px(bar_h));
                seg.move_to(point(px(sx0), px(cy)));
                seg.line_to(point(px(sx1), px(cy)));
                if let Ok(p) = seg.build() {
                    window.paint_path(p, col);
                }
            }
            paint_circle(window, x0, cy, half, lerp_rgb(start_rgb, end_rgb, 0.0, 0.96));

            // Soft 80% limit notch when Bypass / Conservation is active
            if cons_on {
                let lx = x0 + w * 0.80;
                let mut tick = PathBuilder::stroke(px(1.5));
                tick.move_to(point(px(lx), px(cy - 7.5)));
                tick.line_to(point(px(lx), px(cy + 7.5)));
                if let Ok(p) = tick.build() {
                    window.paint_path(p, if dark { rgba(0xFFFFFF66) } else { rgba(0x00000055) });
                }
            }

            // Glowing circular cyan-white orb thumb at pct_frac
            let tx = x0 + w * pct_frac.clamp(0.0, 1.0);
            let orb_col = end_rgb;
            paint_circle(window, tx, cy, 10.5, lerp_rgb(orb_col, orb_col, 1.0, 0.14));
            paint_circle(window, tx, cy, 8.0, lerp_rgb(orb_col, orb_col, 1.0, 0.28));
            paint_circle(window, tx, cy, 6.2, lerp_rgb(orb_col, 0xFFFFFF, 0.35, 0.95));
            paint_ring(window, tx, cy, 6.2, 1.4, Hsla { a: 0.92, ..rgb(0xE0F2FE).into() });
        },
    )
    .flex_1()
    .h(px(24.0))
}

/// Luminous horizontal flow beam with glowing orb (used inside the expanded center card).
fn flow_pulse_line(accent_rgb: u32, dark: bool) -> impl IntoElement {
    let track_col: Hsla = if dark { rgba(0xFFFFFF20).into() } else { rgba(0x00000018).into() };
    canvas(
        move |_, _, _| {},
        move |bounds, _, window, _| {
            let x0 = f32::from(bounds.origin.x) + 8.0;
            let w = (f32::from(bounds.size.width) - 16.0).max(16.0);
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;

            let mut bg = PathBuilder::stroke(px(2.0));
            bg.move_to(point(px(x0), px(cy)));
            bg.line_to(point(px(x0 + w), px(cy)));
            if let Ok(p) = bg.build() {
                window.paint_path(p, track_col);
            }

            // Glowing tapered beam from left to 78%
            let tip = x0 + w * 0.78;
            let steps = 14usize;
            for i in 0..steps {
                let t0 = i as f32 / steps as f32;
                let t1 = (i + 1) as f32 / steps as f32;
                let sx0 = x0 + (tip - x0) * t0;
                let sx1 = x0 + (tip - x0) * t1 + 0.5;
                let mut seg = PathBuilder::stroke(px(2.4));
                seg.move_to(point(px(sx0), px(cy)));
                seg.line_to(point(px(sx1), px(cy)));
                if let Ok(p) = seg.build() {
                    window.paint_path(p, lerp_rgb(accent_rgb, accent_rgb, 1.0, 0.15 + 0.85 * t1));
                }
            }
            paint_circle(window, tip, cy, 5.5, lerp_rgb(accent_rgb, accent_rgb, 1.0, 0.25));
            paint_circle(window, tip, cy, 3.2, lerp_rgb(accent_rgb, 0xFFFFFF, 0.25, 0.98));
        },
    )
    .w_full()
    .h(px(12.0))
}

/// Glowing horizontal energy arrow for the collapsed hero `AC -> Sys` display.
fn hero_flow_arrow(accent_rgb: u32) -> impl IntoElement {
    canvas(
        move |_, _, _| {},
        move |bounds, _, window, _| {
            let x0 = f32::from(bounds.origin.x) + 2.0;
            let x1 = x0 + (f32::from(bounds.size.width) - 4.0).max(16.0);
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;

            // Soft outer glow shaft
            let mut glow = PathBuilder::stroke(px(6.0));
            glow.move_to(point(px(x0), px(cy)));
            glow.line_to(point(px(x1 - 4.0), px(cy)));
            if let Ok(p) = glow.build() {
                window.paint_path(p, lerp_rgb(accent_rgb, CYAN_RGB, 0.5, 0.22));
            }

            // Crisp gradient shaft
            let steps = 12usize;
            for i in 0..steps {
                let t0 = i as f32 / steps as f32;
                let t1 = (i + 1) as f32 / steps as f32;
                let sx0 = x0 + (x1 - 3.0 - x0) * t0;
                let sx1 = x0 + (x1 - 3.0 - x0) * t1 + 0.5;
                let mut seg = PathBuilder::stroke(px(2.0));
                seg.move_to(point(px(sx0), px(cy)));
                seg.line_to(point(px(sx1), px(cy)));
                if let Ok(p) = seg.build() {
                    window.paint_path(p, lerp_rgb(accent_rgb, CYAN_RGB, t1, 0.35 + 0.65 * t1));
                }
            }

            // Luminous arrowhead chevron
            let mut head = PathBuilder::stroke(px(2.2));
            head.move_to(point(px(x1 - 7.5), px(cy - 5.0)));
            head.line_to(point(px(x1 - 1.5), px(cy)));
            head.line_to(point(px(x1 - 7.5), px(cy + 5.0)));
            if let Ok(p) = head.build() {
                window.paint_path(p, lerp_rgb(CYAN_RGB, 0xFFFFFF, 0.35, 0.96));
            }
        },
    )
    .w(px(36.0))
    .h(px(18.0))
}

/// Smooth live power/load waveform sparkline for the bottom of the collapsed hero card.
fn hero_waveform(history: &VecDeque<(u8, u8)>, accent_rgb: u32, dark: bool) -> impl IntoElement {
    let samples: Vec<f32> = if history.len() >= 4 {
        history.iter().rev().take(28).rev().map(|&(u, s)| (f32::from(u.saturating_add(s)).min(100.0)) / 100.0).collect()
    } else {
        vec![0.18, 0.22, 0.16, 0.28, 0.20, 0.35, 0.24, 0.42, 0.26, 0.19, 0.24, 0.18]
    };
    let grid_col: Hsla = if dark { rgba(0xFFFFFF18).into() } else { rgba(0x00000014).into() };

    canvas(
        move |_, _, _| {},
        move |bounds, _, window, _| {
            let x0 = f32::from(bounds.origin.x);
            let y0 = f32::from(bounds.origin.y);
            let w = f32::from(bounds.size.width).max(1.0);
            let h = f32::from(bounds.size.height).max(1.0);
            let mid_y = y0 + h * 0.56;

            // Subtle baseline
            let mut base = PathBuilder::stroke(px(0.8));
            base.move_to(point(px(x0), px(mid_y)));
            base.line_to(point(px(x0 + w), px(mid_y)));
            if let Ok(p) = base.build() {
                window.paint_path(p, grid_col);
            }

            if samples.len() < 2 {
                return;
            }
            let n = samples.len();
            let pts: Vec<(f32, f32)> = samples
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    let t = i as f32 / (n - 1) as f32;
                    // Smooth taper at left/right edges like an oscilloscope pulse
                    let env = (t * std::f32::consts::PI).sin().powf(0.45);
                    let amp = (0.12 + v * 0.88) * env;
                    let wave = (t * 14.0).sin() * 0.16 * env;
                    let y = (y0 + h * 0.86) - ((amp + wave).clamp(0.05, 0.98) * h * 0.72);
                    (x0 + w * t, y)
                })
                .collect();

            // Soft under-fill
            let mut area = PathBuilder::fill();
            area.move_to(point(px(pts[0].0), px(y0 + h)));
            for &(px_, py_) in &pts {
                area.line_to(point(px(px_), px(py_)));
            }
            area.line_to(point(px(pts[pts.len() - 1].0), px(y0 + h)));
            area.close();
            if let Ok(p) = area.build() {
                window.paint_path(p, lerp_rgb(accent_rgb, CYAN_RGB, 0.65, 0.12));
            }

            // Soft outer glow stroke
            let mut glow = PathBuilder::stroke(px(3.5));
            for (i, &(px_, py_)) in pts.iter().enumerate() {
                if i == 0 {
                    glow.move_to(point(px(px_), px(py_)));
                } else {
                    glow.line_to(point(px(px_), px(py_)));
                }
            }
            if let Ok(p) = glow.build() {
                window.paint_path(p, lerp_rgb(accent_rgb, CYAN_RGB, 0.65, 0.24));
            }

            // Crisp luminous core wave
            let mut line = PathBuilder::stroke(px(1.5));
            for (i, &(px_, py_)) in pts.iter().enumerate() {
                if i == 0 {
                    line.move_to(point(px(px_), px(py_)));
                } else {
                    line.line_to(point(px(px_), px(py_)));
                }
            }
            if let Ok(p) = line.build() {
                window.paint_path(p, lerp_rgb(CYAN_RGB, 0xFFFFFF, 0.25, 0.90));
            }
        },
    )
    .w_full()
    .h(px(24.0))
}

/// Three cleanly separated, high-resolution curved liquid-glass Sankey ribbons fanning from the
/// System pill into CPU (top), GPU/Display (thin middle), and RAM/Other (bottom), each with an
/// embedded curved progress track and glowing gradient fill matching the reference design.
#[allow(clippy::too_many_arguments)]
fn sankey_ribbons(
    top_lbl: String,
    mid_lbl: String,
    bot_lbl: String,
    cpu_frac: f32,
    gpu_frac: f32,
    ram_frac: f32,
    fg: Hsla,
    dark: bool,
) -> impl IntoElement {
    let top_fill: Hsla = if dark { rgba(0x38BDF82C).into() } else { rgba(0x2563EB24).into() };
    let mid_fill: Hsla = if dark { rgba(0x94A3B824).into() } else { rgba(0x64748B20).into() };
    let bot_fill: Hsla = if dark { rgba(0x818CF826).into() } else { rgba(0x6366F120).into() };
    let rim_col: Hsla = if dark { rgba(0xFFFFFF42).into() } else { rgba(0x00000024).into() };
    let track_col: Hsla = if dark { rgba(0xFFFFFF20).into() } else { rgba(0x0000001A).into() };
    let track_rim: Hsla = if dark { rgba(0xFFFFFF30).into() } else { rgba(0x00000022).into() };

    div()
        .relative()
        .flex_1()
        .h_full()
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let x0 = f32::from(bounds.origin.x);
                    let y0 = f32::from(bounds.origin.y);
                    let w = f32::from(bounds.size.width).max(1.0);
                    let h = f32::from(bounds.size.height).max(1.0);

                    // (left_top, left_bot, right_top, right_bot, fill, bar_y_bias, bar_frac, bar_h, col_a, col_b)
                    let bands = [
                        (0.10_f32, 0.48_f32, 0.00_f32, 0.38_f32, top_fill, 0.70_f32, cpu_frac.clamp(0.05, 1.0), 6.0_f32, CYAN_RGB, 0x60A5FA),
                        (0.52_f32, 0.60_f32, 0.46_f32, 0.55_f32, mid_fill, 0.50_f32, gpu_frac.clamp(0.04, 1.0), 4.5_f32, 0x60A5FA, AMBER_RGB),
                        (0.64_f32, 0.92_f32, 0.62_f32, 1.00_f32, bot_fill, 0.34_f32, ram_frac.clamp(0.05, 1.0), 6.0_f32, CYAN_RGB, VIOLET_RGB),
                    ];

                    let steps = 40usize;
                    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);

                    for (lt, lb, rt, rb, fill_col, y_bias, bar_frac, bar_h, col_a, col_b) in bands {
                        let (ly0, ly1) = (y0 + h * lt, y0 + h * lb);
                        let (ry0, ry1) = (y0 + h * rt, y0 + h * rb);

                        // Frosted glass ribbon body
                        let mut pb = PathBuilder::fill();
                        for i in 0..=steps {
                            let t = i as f32 / steps as f32;
                            let x = x0 + w * t;
                            let y = ly0 + (ry0 - ly0) * smooth(t);
                            if i == 0 {
                                pb.move_to(point(px(x), px(y)));
                            } else {
                                pb.line_to(point(px(x), px(y)));
                            }
                        }
                        for i in (0..=steps).rev() {
                            let t = i as f32 / steps as f32;
                            let x = x0 + w * t;
                            let y = ly1 + (ry1 - ly1) * smooth(t);
                            pb.line_to(point(px(x), px(y)));
                        }
                        pb.close();
                        if let Ok(path) = pb.build() {
                            window.paint_path(path, fill_col);
                        }

                        // Crisp glass edge highlights on top and bottom curves
                        let mut top_edge = PathBuilder::stroke(px(1.0));
                        let mut bot_edge = PathBuilder::stroke(px(1.0));
                        for i in 0..=steps {
                            let t = i as f32 / steps as f32;
                            let x = x0 + w * t;
                            let yt = ly0 + (ry0 - ly0) * smooth(t);
                            let yb = ly1 + (ry1 - ly1) * smooth(t);
                            if i == 0 {
                                top_edge.move_to(point(px(x), px(yt)));
                                bot_edge.move_to(point(px(x), px(yb)));
                            } else {
                                top_edge.line_to(point(px(x), px(yt)));
                                bot_edge.line_to(point(px(x), px(yb)));
                            }
                        }
                        if let Ok(p) = top_edge.build() {
                            window.paint_path(p, rim_col);
                        }
                        if let Ok(p) = bot_edge.build() {
                            window.paint_path(p, rim_col);
                        }

                        // Embedded curved progress track following the ribbon's curve
                        let pad_t = 0.05_f32;
                        let span_t = 1.0 - 2.0 * pad_t;
                        let curve_pt = |u: f32| {
                            let t = pad_t + u * span_t;
                            let s = smooth(t);
                            let yt = ly0 + (ry0 - ly0) * s;
                            let yb = ly1 + (ry1 - ly1) * s;
                            (x0 + w * t, yt + (yb - yt) * y_bias)
                        };

                        let mut tr = PathBuilder::stroke(px(bar_h));
                        let mut tr_hi = PathBuilder::stroke(px(bar_h + 1.4));
                        for i in 0..=28usize {
                            let u = i as f32 / 28.0;
                            let (px_, py_) = curve_pt(u);
                            if i == 0 {
                                tr.move_to(point(px(px_), px(py_)));
                                tr_hi.move_to(point(px(px_), px(py_)));
                            } else {
                                tr.line_to(point(px(px_), px(py_)));
                                tr_hi.line_to(point(px(px_), px(py_)));
                            }
                        }
                        if let Ok(p) = tr_hi.build() {
                            window.paint_path(p, track_rim);
                        }
                        if let Ok(p) = tr.build() {
                            window.paint_path(p, track_col);
                        }
                        let (sx, sy) = curve_pt(0.0);
                        let (ex, ey) = curve_pt(1.0);
                        paint_circle(window, sx, sy, bar_h * 0.5, track_col);
                        paint_circle(window, ex, ey, bar_h * 0.5, track_col);

                        // Glowing curved progress fill along the track
                        let fill_segs = 18usize;
                        for i in 0..fill_segs {
                            let u0 = (i as f32 / fill_segs as f32) * bar_frac;
                            let u1 = ((i + 1) as f32 / fill_segs as f32) * bar_frac;
                            let (ax, ay) = curve_pt(u0);
                            let (bx, by) = curve_pt(u1);
                            let mix = (i as f32 + 0.5) / fill_segs as f32;
                            let mut seg = PathBuilder::stroke(px(bar_h));
                            seg.move_to(point(px(ax), px(ay)));
                            seg.line_to(point(px(bx), px(by)));
                            if let Ok(p) = seg.build() {
                                window.paint_path(p, lerp_rgb(col_a, col_b, mix, 0.96));
                            }
                        }
                        let (tip_x, tip_y) = curve_pt(bar_frac);
                        paint_circle(window, sx, sy, bar_h * 0.5, lerp_rgb(col_a, col_b, 0.0, 0.96));
                        paint_circle(window, tip_x, tip_y, bar_h * 0.85, lerp_rgb(col_a, col_b, 1.0, 0.30));
                        paint_circle(window, tip_x, tip_y, bar_h * 0.52, lerp_rgb(col_b, 0xFFFFFF, 0.30, 0.98));
                    }
                },
            )
            .size_full(),
        )
        .child(
            // Cleanly positioned bold telemetry labels for each curved ribbon
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .absolute()
                        .top(px(12.0))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(fg)
                        .child(top_lbl),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(74.0))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(fg)
                        .child(mid_lbl),
                )
                .child(
                    div()
                        .absolute()
                        .bottom(px(10.0))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(fg)
                        .child(bot_lbl),
                ),
        )
}

pub fn render(
    st: BatteryViewState<'_>,
    fg: Hsla,
    chip_bg: Hsla,
    track: Hsla,
    sep: Hsla,
    dark: bool,
    cx: &mut Context<SysMonView>,
) -> AnyElement {
    let s = st.snap;
    let b = &s.battery;
    let c: ConservationState = s.conservation;
    let cons_on = c.conservation_on;
    if !b.present {
        return no_battery(s, fg, chip_bg);
    }
    let time = time_left(b, rf_win::sysstatus::power::read().minutes_left, cons_on);

    // Luminous frosted glass surface tokens
    let glass_bg: Hsla = if dark { rgba(0xFFFFFF14).into() } else { rgba(0x0000000C).into() };
    let glass_rim: Hsla = if dark { rgba(0xFFFFFF38).into() } else { rgba(0x00000022).into() };
    let flow_glass_bg: Hsla = if dark { rgba(0x0F172A58).into() } else { rgba(0x3B82F618).into() };

    let bypass_bg: Hsla = if cons_on { Hsla { a: 0.22, ..rgb(EMERALD_RGB).into() } } else { glass_bg };
    let bypass_rim: Hsla = if cons_on { Hsla { a: 0.78, ..rgb(EMERALD_RGB).into() } } else { glass_rim };
    let bypass_fg: Hsla = if cons_on { rgb(0x34D399).into() } else { fg };

    let topup_bg: Hsla = if st.top_up_force { Hsla { a: 0.24, ..rgb(AMBER_RGB).into() } } else { glass_bg };
    let topup_rim: Hsla = if st.top_up_force { Hsla { a: 0.75, ..rgb(AMBER_RGB).into() } } else { glass_rim };
    let topup_fg: Hsla = if st.top_up_force { rgb(AMBER_RGB).into() } else { fg };

    let pct_frac = (f32::from(b.pct.min(100)) / 100.0).clamp(0.0, 1.0);
    let low_battery = b.discharging && b.pct <= 20;

    let total_w = b.power_w.abs();
    let on_ac_bypass = b.present && b.on_ac && total_w < 0.1;
    let flow_accent_rgb = if st.heat_tripped {
        RED_RGB
    } else if st.top_up_force {
        AMBER_RGB
    } else if on_ac_bypass || (cons_on && b.on_ac) || b.charging {
        EMERALD_RGB
    } else if low_battery {
        RED_RGB
    } else {
        CYAN_RGB
    };

    let heat_limit_str = format_temp(HEAT_LIMIT_C, st.fahrenheit, true);
    let unsupported = (!c.supported).then(|| {
        let how = c.vendor.charge_tip();
        format!("Bypass, Top Up and Heat Guard need charge control, which EasySpace has on Lenovo only. {}.", how.trim_end_matches('.'))
    });

    let flow_sub: String = if !b.present {
        t!("Pil yok").into()
    } else if st.heat_tripped {
        format!("Heat Guard ≥{heat_limit_str}")
    } else if st.top_up_force {
        t!("Zorla şarj ediliyor").into()
    } else if cons_on && b.on_ac && !b.charging && !b.discharging {
        t!("Bypass açık").into()
    } else if b.charging {
        t!("Şarj oluyor").into()
    } else if b.discharging {
        t!("Pilden çalışıyor").into()
    } else {
        t!("Şebeke gücü").into()
    };

    let flow_main_expanded: String = if !b.present {
        t!("Şebeke gücü").into()
    } else if on_ac_bypass {
        "AC → Sys".into()
    } else {
        format!("{total_w:.1} W")
    };

    let gpu_pct = s.gpu_util_pct.unwrap_or_default();
    let (ribbon_top, ribbon_mid, ribbon_bot, cpu_frac, gpu_frac, ram_frac) = if on_ac_bypass {
        let mid = s.gpu_power_w.map_or_else(|| format!("{gpu_pct}% GPU"), |w| format!("{w:.1} W"));
        (
            format!("{}% CPU", s.cpu_pct),
            mid,
            format!("{}% RAM", s.ram_pct),
            f32::from(s.cpu_pct) / 100.0,
            f32::from(gpu_pct) / 100.0,
            f32::from(s.ram_pct) / 100.0,
        )
    } else {
        let gpu_w = s.gpu_power_w.unwrap_or((total_w * 0.14).max(0.0));
        let cpu_share = ((f32::from(s.cpu_pct.max(12)) / 100.0) * 0.65).clamp(0.25, 0.65);
        let cpu_w = (total_w - gpu_w).max(0.0) * cpu_share;
        let other_w = (total_w - gpu_w - cpu_w).max(0.0);
        let denom = total_w.max(1.0);
        (
            format!("{cpu_w:.1} W"),
            format!("{gpu_w:.2} W"),
            format!("{other_w:.1} W"),
            (cpu_w / denom).clamp(0.05, 1.0),
            (gpu_w / denom).clamp(0.04, 1.0),
            (other_w / denom).clamp(0.05, 1.0),
        )
    };

    let bat_temp_str = b.temp_c.map_or_else(
        || if st.fahrenheit { "--°F".into() } else { "--°C".into() },
        |t| {
            let formatted = format_temp(t, st.fahrenheit, true);
            if b.temp_from_hardware { formatted } else { format!("~{formatted}") }
        },
    );
    let bat_temp_warm = b.temp_c.is_some_and(|t| t >= 38.0);
    let bat_temp_hot = b.temp_from_hardware && b.temp_c.is_some_and(|t| t >= HEAT_LIMIT_C);
    let temp_pill_rgb = if st.heat_tripped || bat_temp_hot {
        RED_RGB
    } else if bat_temp_warm {
        ORANGE_RGB
    } else {
        CYAN_RGB
    };
    let heat_col_rgb = if st.heat_tripped {
        RED_RGB
    } else if st.top_up_force && bat_temp_hot {
        AMBER_RGB
    } else if st.heat_protection {
        CYAN_RGB
    } else {
        0x94A3B8
    };
    let health_col = if b.health_pct >= 80 { GREEN_RGB } else if b.health_pct >= 60 { AMBER_RGB } else { RED_RGB };

    let source_rim: Hsla = Hsla { a: if dark { 0.78 } else { 0.65 }, ..rgb(flow_accent_rgb).into() };
    let sys_rim: Hsla = Hsla { a: if dark { 0.78 } else { 0.65 }, ..rgb(CYAN_RGB).into() };
    let source_icon = if on_ac_bypass {
        L::Plug
    } else {
        super::cc_model::battery_icon(&rf_win::sysstatus::power::BatterySnapshot {
            present: b.present,
            percent: Some(b.pct),
            charging: b.charging,
            on_ac: b.on_ac,
            saver: false,
            minutes_left: None,
        })
    };

    let guard_status = if !c.supported {
        "Charging control unavailable"
    } else if c.access_denied {
        "Charging control access denied"
    } else if st.top_up_force {
        "Overridden by Top Up"
    } else if !b.temp_from_hardware {
        "Waiting for battery sensor"
    } else if st.heat_tripped {
        "Temperature limit reached"
    } else if st.heat_protection {
        "Monitoring battery temperature"
    } else {
        "Off"
    };
    let thermal = |label: &'static str, reading: String| {
        v_flex().gap(px(3.0)).flex_1().min_w_0()
            .child(div().text_xs().text_color(Hsla { a: 0.72, ..fg }).child(label))
            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(reading))
    };
    let sensor_text = |temp: Option<f32>| temp
        .map(|temp| format_temp(temp, st.fahrenheit, true))
        .unwrap_or_else(|| "Unavailable".into());
    let thermal_card = v_flex().w_full().gap(px(8.0)).p(px(10.0)).rounded(px(14.0))
        .bg(chip_bg).border_1().border_color(glass_rim)
        .child(h_flex().gap(px(8.0))
            .child(thermal("Battery", if b.temp_c.is_some() && !b.temp_from_hardware { "No sensor".into() } else { bat_temp_str.clone() }))
            .child(thermal("CPU", sensor_text(s.cpu_temp_c)))
            .child(thermal("GPU", sensor_text(s.gpu_temp_c))))
        .child(h_flex().id("easybattery-heat-toggle").gap(px(8.0)).items_center().justify_between()
            .border_t_1().border_color(sep).pt(px(7.0))
            .when(c.supported && !c.access_denied, |d| d.cursor_pointer().on_click(cx.listener(|me, _, _, cx| {
                me.toggle_heat_protection(cx);
            })))
            .child(v_flex().gap(px(2.0))
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg)
                    .child(format!("Heat Guard ? {heat_limit_str}")))
                .child(div().text_xs().text_color(Hsla { a: 0.72, ..fg }).child(guard_status)))
            .child(toggle_pill(st.heat_protection, heat_col_rgb, track)));

    v_flex()
        .w_full()
        .flex_1()
        .gap(px(11.0))
        // 1. Top Luminous Capsule Bar: [Limit: 80%]  [Bypass (-)] [Top Up (+)] [Grid]
        .child(
            h_flex()
                .w_full()
                .gap(px(6.0))
                .items_center()
                .child(
                    div()
                        .h(px(34.0))
                        .px(px(12.0))
                        .rounded_full()
                        .bg(glass_bg)
                        .border_1()
                        .border_color(glass_rim)
                        .flex()
                        .items_center()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(if cons_on { t!("Sınır: %80") } else { t!("Sınır: %100") }),
                )
                .child(div().flex_1())
                .child(
                    h_flex()
                        .id("easybattery-bypass-btn")
                        .h(px(34.0))
                        .px(px(11.0))
                        .gap(px(6.0))
                        .rounded_full()
                        .bg(bypass_bg)
                        .border_1()
                        .border_color(bypass_rim)
                        .items_center()
                        .when(!c.supported, |d| d.opacity(0.4))
                        .when(c.supported, |d| {
                            d.cursor_pointer().active(|s| s.opacity(super::motion::PRESS_OPACITY)).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|me, _, _, cx| {
                                    cx.stop_propagation();
                                    me.toggle_bypass(cx);
                                }),
                            )
                        })
                        .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(bypass_fg).child("Bypass"))
                        .child(
                            div()
                                .w(px(17.0))
                                .h(px(17.0))
                                .rounded_full()
                                .border_1()
                                .border_color(bypass_fg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(bypass_fg)
                                .child("−"),
                        ),
                )
                .child(
                    h_flex()
                        .id("easybattery-topup-btn")
                        .h(px(34.0))
                        .px(px(11.0))
                        .gap(px(6.0))
                        .rounded_full()
                        .bg(topup_bg)
                        .border_1()
                        .border_color(topup_rim)
                        .items_center()
                        .when(!c.supported, |d| d.opacity(0.4))
                        .when(c.supported, |d| {
                            d.cursor_pointer().active(|s| s.opacity(super::motion::PRESS_OPACITY)).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|me, _, _, cx| {
                                    cx.stop_propagation();
                                    me.toggle_top_up(cx);
                                }),
                            )
                        })
                        .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(topup_fg).child(t!("Tam doldur")))
                        .child(
                            div()
                                .w(px(17.0))
                                .h(px(17.0))
                                .rounded_full()
                                .border_1()
                                .border_color(topup_fg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(topup_fg)
                                .child("+"),
                        ),
                )
                .child(
                    div()
                        .id("easybattery-details-btn")
                        .w(px(34.0))
                        .h(px(34.0))
                        .rounded_full()
                        .bg(if st.details_open { Hsla { a: 0.24, ..rgb(CYAN_RGB).into() } } else { Hsla { a: 0.12, ..rgb(CYAN_RGB).into() } })
                        .border_1()
                        .border_color(if st.details_open { Hsla { a: 0.80, ..rgb(CYAN_RGB).into() } } else { Hsla { a: 0.48, ..rgb(CYAN_RGB).into() } })
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|me, _, _, cx| {
                                cx.stop_propagation();
                                me.battery_details_open = !me.battery_details_open;
                                cx.notify();
                            }),
                        )
                        .child(Icon::new(L::LayoutGrid).size(px(14.5)).text_color(rgb(CYAN_RGB))),
                ),
        )
        .when_some(time, |d, t| d.child(div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(Hsla { a: 0.82, ..fg }).child(t)))
        .when_some(unsupported, |d, why| d.child(div().text_size(px(11.0)).text_color(Hsla { a: 0.72, ..fg }).child(why)))
        // 2. Smooth Luminous Gradient Charge Slider Capsule: [ 79%  ━━━━●──  (🌡 ~44°C) ]
        .child(
            h_flex()
                .w_full()
                .h(px(36.0))
                .px(px(10.0))
                .gap(px(8.0))
                .rounded_full()
                .bg(glass_bg)
                .border_1()
                .border_color(glass_rim)
                .items_center()
                .child(
                    div()
                        .min_w(px(34.0))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(fg)
                        .child(format!("{}%", b.pct)),
                )
                .child(charge_slider_canvas(pct_frac, cons_on, low_battery, dark))
                .child(
                    h_flex()
                        .h(px(23.0))
                        .px(px(8.0))
                        .gap(px(4.0))
                        .rounded_full()
                        .bg(Hsla { a: 0.16, ..rgb(temp_pill_rgb).into() })
                        .border_1()
                        .border_color(Hsla { a: 0.55, ..rgb(temp_pill_rgb).into() })
                        .items_center()
                        .child(Icon::new(L::Thermometer).size(px(11.5)).text_color(rgb(temp_pill_rgb)))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if bat_temp_warm || st.heat_tripped { rgb(0xFDBA74).into() } else { fg })
                                .child(bat_temp_str.clone()),
                        ),
                ),
        )
        // 3. Hero Liquid-Glass Power Flow Card (Collapsed Detailed Telemetry / Expanded Curved Sankey)
        .child(
            h_flex()
                .w_full()
                .h(px(154.0))
                .gap(px(7.0))
                // Left AC / Battery Source Vertical Pill (click to toggle Battery Details drawer)
                .child(
                    v_flex()
                        .id("easybattery-source-btn")
                        .w(px(if st.expanded { 36.0 } else { 48.0 }))
                        .h_full()
                        .py(px(if st.expanded { 8.0 } else { 10.0 }))
                        .rounded(px(if st.expanded { 18.0 } else { 16.0 }))
                        .bg(Hsla { a: if dark { 0.10 } else { 0.08 }, ..rgb(flow_accent_rgb).into() })
                        .border_1()
                        .border_color(source_rim)
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .hover(move |s| s.bg(Hsla { a: 0.20, ..rgb(flow_accent_rgb).into() }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|me, _, _, cx| {
                                cx.stop_propagation();
                                me.battery_details_open = !me.battery_details_open;
                                cx.notify();
                            }),
                        )
                        .when(!st.expanded, |d| {
                            d.child(
                                div()
                                    .w(px(3.5))
                                    .h(px(22.0))
                                    .rounded_full()
                                    .bg(Hsla { a: 0.24, ..rgb(flow_accent_rgb).into() })
                                    .overflow_hidden()
                                    .flex()
                                    .items_end()
                                    .child(div().w_full().h(relative(pct_frac.max(0.18))).rounded_full().bg(rgb(flow_accent_rgb))),
                            )
                        })
                        .when(st.expanded, |d| d.justify_center())
                        .child(
                            div()
                                .w(px(if st.expanded { 26.0 } else { 32.0 }))
                                .h(px(if st.expanded { 26.0 } else { 32.0 }))
                                .rounded_full()
                                .when(!st.expanded, |d| {
                                    d.bg(Hsla { a: 0.16, ..rgb(flow_accent_rgb).into() })
                                        .border_1()
                                        .border_color(Hsla { a: 0.55, ..rgb(flow_accent_rgb).into() })
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(source_icon).size(px(16.5)).text_color(rgb(flow_accent_rgb))),
                        )
                        .when(!st.expanded, |d| {
                            d.child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(flow_accent_rgb))
                                    .child(if on_ac_bypass { "AC".to_string() } else { format!("{}%", b.pct) }),
                            )
                        }),
                )
                // Center Power Flow Card
                .child(
                    v_flex()
                        .when(!st.expanded, |d| d.flex_1())
                        .when(st.expanded, |d| d.w(px(90.0)))
                        .h_full()
                        .px(px(if st.expanded { 6.0 } else { 12.0 }))
                        .py(px(if st.expanded { 10.0 } else { 10.0 }))
                        .rounded(px(16.0))
                        .bg(flow_glass_bg)
                        .border_1()
                        .border_color(if st.expanded { glass_rim } else { Hsla { a: 0.42, ..rgb(CYAN_RGB).into() } })
                        .items_center()
                        .justify_between()
                        .when(!st.expanded, |d| {
                            let left_meta = if on_ac_bypass {
                                "Direct Power".to_string()
                            } else if b.voltage_v > 0.0 {
                                format!("{:.2} V", b.voltage_v)
                            } else {
                                format!("{}% Health", b.health_pct)
                            };
                            let right_meta = if on_ac_bypass {
                                "0% Drain".to_string()
                            } else if b.full_charged_wh > 0.0 {
                                format!("{:.0}/{:.0} Wh", b.remaining_wh, b.full_charged_wh)
                            } else {
                                format!("{}% CPU", s.cpu_pct)
                            };
                            d.child(
                                // Hero `AC ---> Sys` or wattage flow readout
                                h_flex()
                                    .w_full()
                                    .pt(px(6.0))
                                    .items_center()
                                    .justify_center()
                                    .gap(px(4.0))
                                    .when(on_ac_bypass, |r| {
                                        r.child(div().text_size(px(21.0)).font_weight(FontWeight::BOLD).text_color(fg).child("AC"))
                                            .child(hero_flow_arrow(flow_accent_rgb))
                                            .child(div().text_size(px(21.0)).font_weight(FontWeight::BOLD).text_color(fg).child("Sys"))
                                    })
                                    .when(!on_ac_bypass, |r| {
                                        r.child(div().text_size(px(21.0)).font_weight(FontWeight::BOLD).text_color(fg).child(format!("{total_w:.1} W")))
                                    }),
                            )
                            // Luminous status badge pill
                            .child(
                                h_flex()
                                    .px(px(10.0))
                                    .py(px(3.0))
                                    .gap(px(6.0))
                                    .rounded_full()
                                    .bg(Hsla { a: 0.16, ..rgb(flow_accent_rgb).into() })
                                    .border_1()
                                    .border_color(Hsla { a: 0.62, ..rgb(flow_accent_rgb).into() })
                                    .items_center()
                                    .child(div().w(px(6.5)).h(px(6.5)).rounded_full().bg(rgb(flow_accent_rgb)))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(fg)
                                            .child(flow_sub.clone()),
                                    ),
                            )
                            // Compact side telemetry row
                            .child(
                                h_flex()
                                    .w_full()
                                    .justify_between()
                                    .px(px(2.0))
                                    .text_size(px(11.0))
                                    .text_color(Hsla { a: 0.68, ..fg })
                                    .child(left_meta)
                                    .child(right_meta),
                            )
                            // Live waveform sparkline
                            .child(hero_waveform(st.cpu_history, flow_accent_rgb, dark))
                        })
                        .when(st.expanded, |d| {
                            d.justify_center()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .text_size(px(14.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(fg)
                                        .child(flow_main_expanded.clone()),
                                )
                                .child(flow_pulse_line(flow_accent_rgb, dark))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_center()
                                        .text_color(Hsla { a: 0.74, ..fg })
                                        .child(flow_sub.clone()),
                                )
                        }),
                )
                // System / Laptop Node Vertical Pill (click to expand/collapse curved Sankey!)
                .child(
                    div()
                        .id("easybattery-flow-expand")
                        .relative()
                        .w(px(if st.expanded { 34.0 } else { 48.0 }))
                        .h_full()
                        .rounded(px(if st.expanded { 17.0 } else { 16.0 }))
                        .bg(Hsla { a: if dark { 0.10 } else { 0.08 }, ..rgb(CYAN_RGB).into() })
                        .border_1()
                        .border_color(sys_rim)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(Hsla { a: 0.20, ..rgb(CYAN_RGB).into() }))
                        .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|me, _, _, cx| {
                                cx.stop_propagation();
                                me.battery_flow_expanded = !me.battery_flow_expanded;
                                cx.notify();
                            }),
                        )
                        .child(Icon::new(L::Monitor).size(px(17.5)).text_color(rgb(CYAN_RGB)))
                        .when(!st.expanded, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(-5.0))
                                    .right(px(-5.0))
                                    .w(px(19.0))
                                    .h(px(19.0))
                                    .rounded_full()
                                    .bg(rgb(CYAN_RGB))
                                    .border_1()
                                    .border_color(rgb(0xE0F2FE))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0x090D16))
                                    .child("3"),
                            )
                        }),
                )
                // Expanded Smooth Curved Sankey Ribbons + 3 Interactive Right Glass Pills
                .when(st.expanded, |d| {
                    let tile_hover = if dark { rgba(0xFFFFFF28) } else { rgba(0x0000001A) };
                    d.child(sankey_ribbons(ribbon_top, ribbon_mid, ribbon_bot, cpu_frac, gpu_frac, ram_frac, fg, dark)).child(
                        v_flex()
                            .w(px(36.0))
                            .h_full()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("easybattery-tile-cpu")
                                    .w_full()
                                    .h(px(56.0))
                                    .rounded(px(13.0))
                                    .bg(glass_bg)
                                    .border_1()
                                    .border_color(glass_rim)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(tile_hover))
                                    .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|me, _, _, cx| {
                                            cx.stop_propagation();
                                            me.tab = Tab::Cpu;
                                            cx.notify();
                                        }),
                                    )
                                    .child(Icon::new(L::Cpu).size(px(15.0)).text_color(rgb(CYAN_RGB))),
                            )
                            .child(
                                div()
                                    .id("easybattery-tile-display")
                                    .w_full()
                                    .h(px(24.0))
                                    .rounded(px(9.0))
                                    .bg(glass_bg)
                                    .border_1()
                                    .border_color(glass_rim)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(tile_hover))
                                    .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|me, _, _, cx| {
                                            cx.stop_propagation();
                                            me.tab = Tab::Sensors;
                                            cx.notify();
                                        }),
                                    )
                                    .child(Icon::new(L::Monitor).size(px(12.5)).text_color(rgb(AMBER_RGB))),
                            )
                            .child(
                                div()
                                    .id("easybattery-tile-other")
                                    .w_full()
                                    .flex_1()
                                    .rounded(px(13.0))
                                    .bg(glass_bg)
                                    .border_1()
                                    .border_color(glass_rim)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(tile_hover))
                                    .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|me, _, _, cx| {
                                            cx.stop_propagation();
                                            me.tab = Tab::Memory;
                                            cx.notify();
                                        }),
                                    )
                                    .child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).text_color(Hsla { a: 0.82, ..fg }).child("•••")),
                            ),
                    )
                }),
        )
        .child(thermal_card)
        // 4. Optional Details Drawer (toggled by Grid icon: Health, Cycles, Capacity, Heat Guard 40°C, EasyAwake)
        .when(st.details_open, |d| {
            d.child(
                v_flex()
                    .w_full()
                    .p(px(10.0))
                    .gap(px(8.0))
                    .rounded(px(14.0))
                    .bg(chip_bg)
                    .border_1()
                    .border_color(glass_rim)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                h_flex()
                                    .gap(px(6.0))
                                    .items_center()
                                    .child(ring_gauge(
                                        30.0,
                                        3.0,
                                        vec![(f32::from(b.health_pct) / 100.0, health_col)],
                                        track,
                                        format!("{}%", b.health_pct),
                                        None,
                                        fg,
                                        8.0,
                                        0.0,
                                    ))
                                    .child(
                                        v_flex()
                                            .child(div().text_size(px(11.0)).text_color(Hsla { a: 0.65, ..fg }).child(t!("Sağlık")))
                                            .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("{}%", b.health_pct))),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .child(div().text_size(px(11.0)).text_color(Hsla { a: 0.65, ..fg }).child(t!("Döngü")))
                                    .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(b.cycle_count.map_or_else(|| "--".into(), |n| n.to_string()))),
                            )
                            .child(
                                v_flex()
                                    .child(div().text_size(px(11.0)).text_color(Hsla { a: 0.65, ..fg }).child(t!("Kapasite")))
                                    .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(if b.full_charged_wh > 0.0 { format!("{:.0}/{:.0} Wh", b.remaining_wh, b.full_charged_wh) } else { "--".into() })),
                            )
                            .child(
                                v_flex()
                                    .child(div().text_size(px(11.0)).text_color(Hsla { a: 0.65, ..fg }).child(t!("Gerilim")))
                                    .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(if b.voltage_v > 0.0 { format!("{:.2} V", b.voltage_v) } else { "--".into() })),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("easybattery-awake-toggle")
                            .w_full()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(sep)
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|me, _, _, cx| {
                                    cx.stop_propagation();
                                    me.toggle_awake(cx);
                                }),
                            )
                            .child(
                                h_flex()
                                    .gap(px(6.0))
                                    .items_center()
                                    .child(Icon::new(L::Coffee).size(px(13.0)).text_color(if st.awake_on { rgb(AMBER_RGB).into() } else { fg }))
                                    .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child("EasyAwake")),
                            )
                            .child(toggle_pill(st.awake_on, AMBER_RGB, track)),
                    ),
            )
        })
        // 5. Spacious Top Energy Consumers Glass Card
        .child(
            v_flex()
                .w_full()
                .flex_1()
                .p(px(13.0))
                .gap(px(8.0))
                .rounded(px(16.0))
                .bg(glass_bg)
                .border_1()
                .border_color(glass_rim)
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Hsla { a: 0.72, ..fg })
                        .child(t!("Çok enerji kullananlar")),
                )
                .child(div().text_xs().text_color(Hsla { a: 0.62, ..fg }).child("Ranked by recent CPU activity"))
                .when(s.top_cpu_procs.iter().all(|p| p.cpu_pct < 0.1), |d| {
                    d.child(div().text_xs().text_color(fg).child("No recent CPU activity reported"))
                })
                .children(s.top_cpu_procs.iter().filter(|p| p.cpu_pct >= 0.1).take(4).map(|p| {
                    h_flex()
                        .w_full()
                        .gap(px(8.0))
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .flex_1()
                                .gap(px(9.0))
                                .items_center()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .rounded_full()
                                        .bg(track)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .flex_shrink_0()
                                        .child(Icon::new(L::AppWindow).size(px(11.5)).text_color(rgb(CYAN_RGB))),
                                )
                                .child(div().flex_1().overflow_hidden().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(p.name.clone())),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(Hsla { a: 0.72, ..fg })
                                .child(format!("{:.1}% CPU", p.cpu_pct)),
                        )
                })),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn the_time_left_is_told_both_ways_and_left_out_when_unknown() {
        let b = BatteryDetail { present: true, full_charged_wh: 60.0, remaining_wh: 30.0, power_w: 30.0, ..Default::default() };
        let charging = BatteryDetail { charging: true, ..b.clone() };
        assert_eq!(time_left(&charging, None, false).as_deref(), Some("About 1 h 0 min to full"));
        assert_eq!(time_left(&charging, None, true).as_deref(), Some("About 36 min to 80 %"));
        let on_battery = BatteryDetail { discharging: true, ..b.clone() };
        assert_eq!(time_left(&on_battery, Some(135), false).as_deref(), Some("2 h 15 min left"));
        assert_eq!(time_left(&on_battery, None, false), None);
        assert_eq!(time_left(&b, Some(135), false), None, "neither charging nor discharging");
        let past = BatteryDetail { remaining_wh: 55.0, ..charging };
        assert_eq!(time_left(&past, None, true), None, "already past the limit");
    }
}
