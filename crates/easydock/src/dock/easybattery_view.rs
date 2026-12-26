//! Clean AlDente-inspired EasyBattery view with Lenovo Conservation (Bypass Charging),
//! Top Up Force Charging, 40°C Heat Protection, true separated curved Sankey Power Flow
//! ribbons, expandable Grid details drawer, and Using Significant Energy card.

use crate::t;
use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::sysmon::{BatteryDetail, ConservationState, Snapshot};

use super::sysmon_panel::{AMBER_RGB, CYAN_RGB, GREEN_RGB, HEAT_LIMIT_C, RED_RGB, SysMonView, Tab, format_temp, ring_gauge, toggle_pill};

pub struct BatteryViewState<'a> {
    pub snap: &'a Snapshot,
    pub expanded: bool,
    pub details_open: bool,
    pub awake_on: bool,
    pub heat_protection: bool,
    pub heat_tripped: bool,
    pub top_up_force: bool,
    pub fahrenheit: bool,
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
                .child(row("Graphics", s.gpu_power_w.map_or_else(|| format!("{}%", s.gpu_util_pct.unwrap_or(s.gpu_pct)), |w| format!("{w:.1} W"))))
                .child(row("Memory", format!("{}%", s.ram_pct))),
        )
        .into_any_element()
}

/// Three genuinely separated curved glass Sankey ribbons fanning from the Laptop node into
/// CPU (top), Display/GPU (thin middle), and Other (bottom), matching Screenshot 3.
fn sankey_ribbons(top_lbl: String, mid_lbl: String, bot_lbl: String, fg: Hsla, dark: bool) -> impl IntoElement {
    let ribbon_fill: Hsla = if dark { rgba(0x7CB3FF42).into() } else { rgba(0x3B82F632).into() };
    let rim_col: Hsla = if dark { rgba(0xFFFFFF44).into() } else { rgba(0x00000024).into() };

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

                    // Distinct curved bands with clean dark whitespace between them:
                    // (left_top_frac, left_bot_frac, right_top_frac, right_bot_frac)
                    let bands = [
                        (0.10_f32, 0.48_f32, 0.00_f32, 0.38_f32), // Top: CPU/SoC curving UP
                        (0.51_f32, 0.58_f32, 0.46_f32, 0.54_f32), // Mid: Display/GPU thin stream
                        (0.61_f32, 0.90_f32, 0.62_f32, 1.00_f32), // Bot: Other curving DOWN
                    ];

                    let steps = 24usize;
                    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);

                    for (lt, lb, rt, rb) in bands {
                        let (ly0, ly1) = (y0 + h * lt, y0 + h * lb);
                        let (ry0, ry1) = (y0 + h * rt, y0 + h * rb);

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
                            window.paint_path(path, ribbon_fill);
                        }

                        // Subtle glass edge highlights on top and bottom curve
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
                    }
                },
            )
            .size_full(),
        )
        .child(
            v_flex()
                .absolute()
                .inset_0()
                .justify_between()
                .py(px(14.0))
                .items_center()
                .child(div().text_size(px(11.0)).font_weight(FontWeight::BOLD).text_color(fg).child(top_lbl))
                .child(div().text_size(px(11.0)).font_weight(FontWeight::BOLD).text_color(fg).child(mid_lbl))
                .child(div().text_size(px(11.0)).font_weight(FontWeight::BOLD).text_color(fg).child(bot_lbl)),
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

    // Calm frosted AlDente glass surface tokens
    let glass_bg: Hsla = if dark { rgba(0xFFFFFF16).into() } else { rgba(0x0000000E).into() };
    let glass_rim: Hsla = if dark { rgba(0xFFFFFF32).into() } else { rgba(0x0000001E).into() };
    let flow_glass_bg: Hsla = if dark { rgba(0x8BB9F826).into() } else { rgba(0x3B82F620).into() };

    let bypass_bg: Hsla = if cons_on { Hsla { a: 0.22, ..rgb(GREEN_RGB).into() } } else { glass_bg };
    let bypass_rim: Hsla = if cons_on { Hsla { a: 0.60, ..rgb(GREEN_RGB).into() } } else { glass_rim };
    let bypass_fg: Hsla = if cons_on { rgb(GREEN_RGB).into() } else { fg };

    let topup_bg: Hsla = if st.top_up_force { Hsla { a: 0.24, ..rgb(AMBER_RGB).into() } } else { glass_bg };
    let topup_rim: Hsla = if st.top_up_force { Hsla { a: 0.65, ..rgb(AMBER_RGB).into() } } else { glass_rim };
    let topup_fg: Hsla = if st.top_up_force { rgb(AMBER_RGB).into() } else { fg };

    let pct_frac = (f32::from(b.pct.min(100)) / 100.0).clamp(0.0, 1.0);
    let slider_fill: Hsla = if dark { rgba(0xFFFFFF2E).into() } else { rgba(0x00000022).into() };

    let total_w = b.power_w.abs();
    let on_ac_bypass = b.present && b.on_ac && total_w < 0.1;
    let flow_main: String = if !b.present {
        t!("Şebeke gücü").into()
    } else if on_ac_bypass {
        t!("Şebeke → Sistem").into()
    } else {
        format!("{total_w:.1} W")
    };
    let heat_limit_str = format_temp(HEAT_LIMIT_C, st.fahrenheit, true);
    // what the charge controls cannot do here is said, instead of buttons that do nothing
    let unsupported = (!c.supported).then(|| {
        let how = c.vendor.charge_tip();
        format!("Bypass, Top Up and Heat Guard need charge control, which EasyShell has on Lenovo only. {}.", how.trim_end_matches('.'))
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

    let (ribbon_top, ribbon_mid, ribbon_bot) = if on_ac_bypass {
        let mid = s.gpu_power_w.map_or_else(|| format!("{}% GPU", s.gpu_util_pct.unwrap_or(s.gpu_pct)), |w| format!("{w:.1} W"));
        (format!("{}% CPU", s.cpu_pct), mid, format!("{}% RAM", s.ram_pct))
    } else {
        let gpu_w = s.gpu_power_w.unwrap_or((total_w * 0.14).max(0.0));
        let cpu_share = ((f32::from(s.cpu_pct.max(12)) / 100.0) * 0.65).clamp(0.25, 0.65);
        let cpu_w = (total_w - gpu_w).max(0.0) * cpu_share;
        let other_w = (total_w - gpu_w - cpu_w).max(0.0);
        (format!("{cpu_w:.1} W"), format!("{gpu_w:.2} W"), format!("{other_w:.1} W"))
    };

    let bat_temp_str = b.temp_c.map_or_else(
        || if st.fahrenheit { "--°F".into() } else { "--°C".into() },
        |t| {
            let formatted = format_temp(t, st.fahrenheit, true);
            if b.temp_from_hardware { formatted } else { format!("~{formatted}") }
        },
    );
    let bat_temp_hot = b.temp_from_hardware && b.temp_c.is_some_and(|t| t >= HEAT_LIMIT_C);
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

    v_flex()
        .w_full()
        .flex_1()
        .gap(px(12.0))
        // 1. Top AlDente Capsule Bar: [Limit: 80%]  [Bypass] [Top Up (+)] [Grid]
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
                            d.cursor_pointer().on_mouse_down(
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
                            d.cursor_pointer().on_mouse_down(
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
                        .bg(if st.details_open { Hsla { a: 0.24, ..rgb(CYAN_RGB).into() } } else { glass_bg })
                        .border_1()
                        .border_color(if st.details_open { Hsla { a: 0.65, ..rgb(CYAN_RGB).into() } } else { glass_rim })
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|me, _, _, cx| {
                                cx.stop_propagation();
                                me.battery_details_open = !me.battery_details_open;
                                cx.notify();
                            }),
                        )
                        .child(Icon::new(L::LayoutGrid).size(px(14.5)).text_color(if st.details_open { rgb(CYAN_RGB).into() } else { fg })),
                ),
        )
        .when_some(time, |d, t| d.child(div().text_size(px(12.0)).font_weight(FontWeight::MEDIUM).text_color(fg).child(t)))
        .when_some(unsupported, |d, why| d.child(div().text_size(px(11.0)).text_color(Hsla { a: 0.72, ..fg }).child(why)))
        // 2. Clean AlDente Charge Slider Bar with tall white 80% handle
        .child(
            div()
                .relative()
                .w_full()
                .h(px(34.0))
                .py(px(4.0))
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h_full()
                        .rounded_full()
                        .bg(track)
                        .border_1()
                        .border_color(glass_rim)
                        .overflow_hidden()
                        .child(div().h_full().w(relative(pct_frac)).bg(slider_fill).rounded_full())
                        .child(
                            h_flex()
                                .absolute()
                                .inset_0()
                                .px(px(12.0))
                                .items_center()
                                .justify_between()
                                .child(div().text_size(px(12.0)).font_weight(FontWeight::BOLD).text_color(fg).child(format!("{}%", b.pct)))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(Hsla { a: 0.85, ..fg })
                                        .child(if b.charging { "+" } else if b.discharging { "−" } else { "•" }),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if bat_temp_hot { rgb(AMBER_RGB).into() } else { Hsla { a: 0.72, ..fg } })
                                        .child(bat_temp_str.clone()),
                                ),
                        ),
                )
                .when(cons_on, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(0.0))
                            .bottom(px(0.0))
                            .left(relative(0.80))
                            .w(px(5.0))
                            .rounded_full()
                            .bg(rgb(0xFFFFFF)),
                    )
                }),
        )
        // 3. Hero AlDente Power Flow Card (Collapsed / Expanded Curved Sankey!)
        .child(
            h_flex()
                .w_full()
                .h(px(142.0))
                .gap(px(7.0))
                // Battery source capsule (click to toggle Battery Details drawer)
                .child(
                    div()
                        .id("easybattery-source-btn")
                        .w(px(if st.expanded { 36.0 } else { 48.0 }))
                        .h_full()
                        .rounded(px(16.0))
                        .bg(glass_bg)
                        .border_1()
                        .border_color(if st.details_open { Hsla { a: 0.65, ..rgb(GREEN_RGB).into() } } else { glass_rim })
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(if dark { rgba(0xFFFFFF26) } else { rgba(0x00000018) }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|me, _, _, cx| {
                                cx.stop_propagation();
                                me.battery_details_open = !me.battery_details_open;
                                cx.notify();
                            }),
                        )
                        .child(Icon::new(super::cc_model::battery_icon(&rf_win::sysstatus::power::BatterySnapshot {
                            present: b.present,
                            percent: Some(b.pct),
                            charging: b.charging,
                            on_ac: b.on_ac,
                            saver: false,
                            minutes_left: None,
                        })).size(px(18.0)).text_color(fg)),
                )
                // Center Power Flow block
                .child(
                    v_flex()
                        .when(!st.expanded, |d| d.flex_1())
                        .when(st.expanded, |d| d.w(px(86.0)))
                        .h_full()
                        .rounded(px(12.0))
                        .bg(flow_glass_bg)
                        .border_1()
                        .border_color(glass_rim)
                        .items_center()
                        .justify_center()
                        .gap(px(2.0))
                        .child(div().text_size(px(if st.expanded { 14.0 } else { 17.0 })).font_weight(FontWeight::BOLD).text_color(fg).child(flow_main))
                        .child(div().text_size(px(11.0)).text_color(Hsla { a: 0.72, ..fg }).child(flow_sub)),
                )
                // Laptop node (click to expand/collapse curved Sankey!)
                .child(
                    div()
                        .id("easybattery-flow-expand")
                        .relative()
                        .w(px(if st.expanded { 34.0 } else { 48.0 }))
                        .h_full()
                        .rounded(px(16.0))
                        .bg(glass_bg)
                        .border_1()
                        .border_color(if st.expanded { Hsla { a: 0.65, ..rgb(CYAN_RGB).into() } } else { glass_rim })
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|me, _, _, cx| {
                                cx.stop_propagation();
                                me.battery_flow_expanded = !me.battery_flow_expanded;
                                cx.notify();
                            }),
                        )
                        .child(Icon::new(L::Monitor).size(px(18.0)).text_color(rgb(CYAN_RGB)))
                        .when(!st.expanded, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(-4.0))
                                    .right(px(-4.0))
                                    .w(px(18.0))
                                    .h(px(18.0))
                                    .rounded_full()
                                    .bg(rgb(CYAN_RGB))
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
                // Expanded Curved Sankey Ribbons + 3 Interactive Right Icon Tiles
                .when(st.expanded, |d| {
                    let tile_hover = if dark { rgba(0xFFFFFF26) } else { rgba(0x00000018) };
                    d.child(sankey_ribbons(ribbon_top, ribbon_mid, ribbon_bot, fg, dark)).child(
                        v_flex()
                            .w(px(36.0))
                            .h_full()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("easybattery-tile-cpu")
                                    .w_full()
                                    .h(px(52.0))
                                    .rounded(px(11.0))
                                    .bg(glass_bg)
                                    .border_1()
                                    .border_color(glass_rim)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(tile_hover))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|me, _, _, cx| {
                                            cx.stop_propagation();
                                            me.tab = Tab::Cpu;
                                            cx.notify();
                                        }),
                                    )
                                    .child(Icon::new(L::Cpu).size(px(14.0)).text_color(rgb(CYAN_RGB))),
                            )
                            .child(
                                div()
                                    .id("easybattery-tile-display")
                                    .w_full()
                                    .h(px(22.0))
                                    .rounded(px(8.0))
                                    .bg(glass_bg)
                                    .border_1()
                                    .border_color(glass_rim)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(tile_hover))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|me, _, _, cx| {
                                            cx.stop_propagation();
                                            me.tab = Tab::Sensors;
                                            cx.notify();
                                        }),
                                    )
                                    .child(Icon::new(L::Monitor).size(px(12.0)).text_color(rgb(AMBER_RGB))),
                            )
                            .child(
                                div()
                                    .id("easybattery-tile-other")
                                    .w_full()
                                    .flex_1()
                                    .rounded(px(11.0))
                                    .bg(glass_bg)
                                    .border_1()
                                    .border_color(glass_rim)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(tile_hover))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|me, _, _, cx| {
                                            cx.stop_propagation();
                                            me.tab = Tab::Memory;
                                            cx.notify();
                                        }),
                                    )
                                    .child(div().text_size(px(13.0)).font_weight(FontWeight::BOLD).text_color(Hsla { a: 0.78, ..fg }).child("...")),
                            ),
                    )
                }),
        )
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
                            .id("easybattery-heat-toggle")
                            .w_full()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(sep)
                            .items_center()
                            .justify_between()
                            .when(!c.supported, |d| d.opacity(0.4))
                            .when(c.supported, |d| {
                                d.cursor_pointer().on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|me, _, _, cx| {
                                        cx.stop_propagation();
                                        me.toggle_heat_protection(cx);
                                    }),
                                )
                            })
                            .child(
                                h_flex()
                                    .gap(px(6.0))
                                    .items_center()
                                    .child(Icon::new(L::Thermometer).size(px(13.0)).text_color(rgb(heat_col_rgb)))
                                    .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(if b.temp_from_hardware {
                                        format!("Heat Guard {heat_limit_str} ({bat_temp_str})")
                                    } else {
                                        format!("Heat Guard (No Battery Sensor · {bat_temp_str})")
                                    })),
                            )
                            .child(toggle_pill(st.heat_protection, heat_col_rgb, track)),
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
        // 5. Spacious AlDente t!("Çok enerji kullananlar") Glass Card
        .child(
            v_flex()
                .w_full()
                .flex_1()
                .p(px(14.0))
                .gap(px(8.0))
                .rounded(px(18.0))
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
                .children(s.top_cpu_procs.iter().take(if st.details_open { 2 } else { 4 }).map(|p| {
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
                                .child(div().flex_1().overflow_hidden().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(p.name.clone())),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(Hsla { a: 0.72, ..fg })
                                .child(format!("{:.1}%", p.cpu_pct)),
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
