//! Genuine macOS Sonoma / Sequoia style Widgets (`ClockTicks`, `MonthCalendar`, `Batteries`,
//! `WorldClock`, `ScreenTime`, `Weather`), shared between the Notification Center drawer and Desktop Pinned mode.

use std::f32::consts::{FRAC_PI_2, TAU};

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::calendar;
use rf_win::dock::clock::ClockTime;
use rf_win::sysstatus::bt_battery::{DeviceBattery, DeviceKind};
use rf_win::sysstatus::screentime::ScreenTimeSnapshot;
use rf_win::sysstatus::world_clock::WorldCityTime;
use rf_win::weather::{HourlyWeather, Observation};

use super::plan::{WeatherPicture, weather_picture};
use crate::settings::MacWidgetId;

#[derive(Clone)]
pub struct MacWidgetFeed {
    pub local: ClockTime,
    pub batteries: Vec<DeviceBattery>,
    pub world: Vec<WorldCityTime>,
    pub screen_time: ScreenTimeSnapshot,
    pub obs: Option<Observation>,
    pub city: String,
    pub high_c: Option<f32>,
    pub low_c: Option<f32>,
    pub hourly: Vec<HourlyWeather>,
    pub temp_f: bool,
    pub dark: bool,
}

fn card_surface(dark: bool) -> (Hsla, Hsla, Hsla, Hsla) {
    if dark {
        (
            rgba(0x141519DE).into(),
            rgba(0xFFFFFF1F).into(),
            rgb(0xFFFFFF).into(),
            rgba(0xFFFFFF99).into(),
        )
    } else {
        (
            rgba(0xF6F7FBE2).into(),
            rgba(0x00000018).into(),
            rgb(0x111827).into(),
            rgba(0x11182799).into(),
        )
    }
}

pub fn mac_card(id: MacWidgetId, dark: bool, width: f32, height: f32, body: AnyElement) -> AnyElement {
    let (bg, border, fg, _) = card_surface(dark);
    div()
        .id(("mac-widget", id.index()))
        .w(px(width))
        .h(px(height))
        .rounded(px(20.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_color(fg)
        .overflow_hidden()
        .child(body)
        .into_any_element()
}

pub fn render_widget(id: MacWidgetId, feed: &MacWidgetFeed) -> AnyElement {
    let (w, h) = id.size();
    let body = match id {
        MacWidgetId::DigitalClock => render_digital_clock(feed),
        MacWidgetId::MonthCalendar => render_month_calendar(feed),
        MacWidgetId::Batteries => render_batteries(feed),
        MacWidgetId::WorldClock => render_world_clock(feed),
        MacWidgetId::ScreenTime => render_screen_time(feed),
        MacWidgetId::Weather => render_weather(feed),
    };
    mac_card(id, feed.dark, w, h, body)
}

// ------------------------------------------------------------------ 1. Digital Clock (60 perimeter ticks)

fn render_digital_clock(feed: &MacWidgetFeed) -> AnyElement {
    let (_, _, fg, _) = card_surface(feed.dark);
    let dim_tick: Hsla = Hsla { a: 0.24, ..fg };
    let sec = feed.local.second;
    let time_str = format!("{}:{:02}", if feed.local.hour == 0 { 12 } else if feed.local.hour > 12 { feed.local.hour - 12 } else { feed.local.hour }, feed.local.minute);

    div()
        .relative()
        .size_full()
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let x0 = f32::from(bounds.origin.x);
                    let y0 = f32::from(bounds.origin.y);
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    let cx_p = x0 + w * 0.5;
                    let cy_p = y0 + h * 0.5;
                    let rx = w * 0.5 - 11.0;
                    let ry = h * 0.5 - 11.0;
                    for t in 0..60u8 {
                        // Perimeter ticks arranged on a smooth squircle around the rounded square edge.
                        let a = -FRAC_PI_2 + TAU * (f32::from(t) / 60.0);
                        let (ca, sa) = (a.cos(), a.sin());
                        let norm = (ca.abs().powf(4.0) + sa.abs().powf(4.0)).powf(-0.25);
                        let px_out = cx_p + ca * norm * rx;
                        let py_out = cy_p + sa * norm * ry;
                        let tick_len = if t == sec { 8.0 } else if t % 5 == 0 { 7.0 } else { 5.5 };
                        let px_in = cx_p + ca * norm * (rx - tick_len);
                        let py_in = cy_p + sa * norm * (ry - tick_len);

                        let active = t == sec;
                        let col = if active { fg } else if t < sec { Hsla { a: 0.42, ..fg } } else { dim_tick };
                        let mut pb = PathBuilder::stroke(px(if active { 2.4 } else { 1.7 }));
                        pb.move_to(point(px(px_in), px(py_in)));
                        pb.line_to(point(px(px_out), px(py_out)));
                        if let Ok(path) = pb.build() {
                            window.paint_path(path, col);
                        }
                    }
                },
            )
            .size_full(),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(46.0))
                .font_weight(FontWeight::BOLD)
                .text_color(fg)
                .child(time_str),
        )
        .into_any_element()
}

// ------------------------------------------------------------------ 2. Month Calendar

fn render_month_calendar(feed: &MacWidgetFeed) -> AnyElement {
    let (_, _, fg, muted) = card_surface(feed.dark);
    let y = i32::from(feed.local.year);
    let m = feed.local.month;
    let d = feed.local.day;
    let today = calendar::Date::new(y, m, d).unwrap_or_else(calendar::Date::first);
    let cells = calendar::month_grid(y, m, 0, Some(today)); // Monday first, matching M T W T F S S

    const MONTHS: [&str; 12] = [
        "JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE",
        "JULY", "AUGUST", "SEPTEMBER", "OCTOBER", "NOVEMBER", "DECEMBER",
    ];
    let month_name = MONTHS.get(usize::from(m.saturating_sub(1))).copied().unwrap_or("MONTH");
    let day_hdr = ["M", "T", "W", "T", "F", "S", "S"];

    let today_bg: Hsla = if feed.dark { rgb(0xFFFFFF).into() } else { rgb(0x111827).into() };
    let today_fg: Hsla = if feed.dark { rgb(0x111216).into() } else { rgb(0xFFFFFF).into() };

    v_flex()
        .size_full()
        .px(px(14.0))
        .py(px(12.0))
        .gap(px(5.0))
        .child(div().text_size(px(10.0)).font_weight(FontWeight::BOLD).text_color(fg).child(month_name))
        .child(
            h_flex().w_full().justify_between().children(day_hdr.iter().map(|l| {
                div().w(px(18.0)).flex().justify_center().text_size(px(9.0)).font_weight(FontWeight::SEMIBOLD).text_color(muted).child(*l)
            })),
        )
        .child(
            v_flex()
                .flex_1()
                .justify_between()
                .children(cells.iter().map(|week| {
                    h_flex().w_full().justify_between().items_center().children(week.iter().map(|cell| {
                        let is_today = cell.today && cell.in_month;
                        let lbl = if cell.in_month { format!("{}", cell.date.day) } else { String::new() };
                        div()
                            .w(px(18.0))
                            .h(px(16.0))
                            .rounded_full()
                            .when(is_today, |el| el.bg(today_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(10.0))
                            .font_weight(if is_today { FontWeight::BOLD } else { FontWeight::MEDIUM })
                            .text_color(if is_today { today_fg } else { fg })
                            .child(lbl)
                    }))
                })),
        )
        .into_any_element()
}

// ------------------------------------------------------------------ 3. Batteries (4-Ring Circular Gauges)

fn paint_battery_arc(window: &mut Window, cx_p: f32, cy_p: f32, r: f32, frac: f32, track: Hsla, arc_col: Hsla) {
    let segs = 36usize;
    let mut draw = |from: f32, span: f32, col: Hsla| {
        if span <= 0.01 {
            return;
        }
        let n = ((span * segs as f32).ceil() as usize).max(2);
        let mut pb = PathBuilder::stroke(px(4.5));
        for i in 0..=n {
            let a = -FRAC_PI_2 + TAU * (from + span * (i as f32 / n as f32));
            let pt = point(px(cx_p + r * a.cos()), px(cy_p + r * a.sin()));
            if i == 0 { pb.move_to(pt); } else { pb.line_to(pt); }
        }
        if let Ok(path) = pb.build() {
            window.paint_path(path, col);
        }
    };
    draw(0.0, 1.0, track);
    draw(0.0, frac.clamp(0.0, 1.0), arc_col);
}

fn device_icon(kind: DeviceKind) -> L {
    match kind {
        DeviceKind::Laptop => L::Laptop,
        DeviceKind::Earbuds | DeviceKind::Headphones => L::Headphones,
        DeviceKind::ChargingCase => L::BatteryCharging,
        DeviceKind::Mouse => L::Mouse,
        DeviceKind::Keyboard => L::Keyboard,
        DeviceKind::Gamepad => L::Gamepad2,
        DeviceKind::Device => L::Bluetooth,
    }
}

fn render_batteries(feed: &MacWidgetFeed) -> AnyElement {
    let (_, _, fg, muted) = card_surface(feed.dark);
    let track: Hsla = if feed.dark { rgba(0xFFFFFF26).into() } else { rgba(0x0000001C).into() };
    let green: Hsla = rgb(0x30D158).into();
    let amber: Hsla = rgb(0xF59E0B).into();

    h_flex()
        .size_full()
        .px(px(18.0))
        .py(px(14.0))
        .items_center()
        .justify_between()
        .children((0..4usize).map(|idx| {
            if let Some(dev) = feed.batteries.get(idx) {
                let frac = f32::from(dev.percent) / 100.0;
                let ring_col = if dev.charging || idx == 0 {
                    if dev.percent <= 20 && !dev.charging { amber } else { green }
                } else {
                    fg
                };
                let icon = device_icon(dev.kind);
                v_flex()
                    .w(px(68.0))
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .relative()
                            .size(px(58.0))
                            .child(
                                canvas(
                                    move |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                                        let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                                        let r = f32::from(bounds.size.width) * 0.5 - 4.0;
                                        paint_battery_arc(window, cx_p, cy_p, r, frac, track, ring_col);
                                    },
                                )
                                .size_full(),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(Icon::new(icon).size(px(21.0)).text_color(fg)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child(format!("{}%", dev.percent)),
                    )
            } else {
                v_flex()
                    .w(px(68.0))
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div().size(px(58.0)).child(
                            canvas(
                                move |_, _, _| {},
                                move |bounds, _, window, _| {
                                    let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                                    let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                                    let r = f32::from(bounds.size.width) * 0.5 - 4.0;
                                    paint_battery_arc(window, cx_p, cy_p, r, 0.0, track, track);
                                },
                            )
                            .size_full(),
                        ),
                    )
                    .child(div().text_size(px(12.5)).text_color(muted).child(" "))
            }
        }))
        .into_any_element()
}

// ------------------------------------------------------------------ 4. World Clock (4 Analog City Dials)

fn render_world_clock(feed: &MacWidgetFeed) -> AnyElement {
    let (_, _, fg, muted) = card_surface(feed.dark);
    let orange: Hsla = rgb(0xFF9F0A).into();

    h_flex()
        .size_full()
        .px(px(12.0))
        .py(px(12.0))
        .items_center()
        .justify_between()
        .children(feed.world.iter().take(4).map(|city| {
            let h12 = f32::from(city.hour % 12) + f32::from(city.minute) / 60.0;
            let m_f = f32::from(city.minute) + f32::from(city.second) / 60.0;
            let sec_f = f32::from(city.second) / 60.0;
            let is_day = city.is_day;
            let dial_bg: Hsla = if is_day { rgb(0xE5E7EB).into() } else { rgba(0x2C2D33FF).into() };
            let hand_col: Hsla = if is_day { rgb(0x111827).into() } else { rgb(0xFFFFFF).into() };
            let tick_col: Hsla = if is_day { rgba(0x11182755).into() } else { rgba(0xFFFFFF55).into() };

            v_flex()
                .w(px(74.0))
                .items_center()
                .gap(px(5.0))
                .child(
                    div().size(px(62.0)).rounded_full().bg(dial_bg).child(
                        canvas(
                            move |_, _, _| {},
                            move |bounds, _, window, _| {
                                let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                                let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                                let r = f32::from(bounds.size.width) * 0.5 - 3.5;

                                for i in 0..12 {
                                    let a = -FRAC_PI_2 + TAU * (i as f32 / 12.0);
                                    let mut pb = PathBuilder::stroke(px(1.2));
                                    pb.move_to(point(px(cx_p + (r - 4.0) * a.cos()), px(cy_p + (r - 4.0) * a.sin())));
                                    pb.line_to(point(px(cx_p + r * a.cos()), px(cy_p + r * a.sin())));
                                    if let Ok(path) = pb.build() {
                                        window.paint_path(path, tick_col);
                                    }
                                }
                                let mut draw_hand = |angle_frac: f32, len: f32, width: f32, col: Hsla| {
                                    let a = -FRAC_PI_2 + TAU * angle_frac;
                                    let mut pb = PathBuilder::stroke(px(width));
                                    pb.move_to(point(px(cx_p), px(cy_p)));
                                    pb.line_to(point(px(cx_p + len * a.cos()), px(cy_p + len * a.sin())));
                                    if let Ok(path) = pb.build() {
                                        window.paint_path(path, col);
                                    }
                                };
                                draw_hand(h12 / 12.0, r * 0.52, 2.2, hand_col);
                                draw_hand(m_f / 60.0, r * 0.78, 1.7, hand_col);
                                draw_hand(sec_f, r * 0.84, 0.9, orange);
                            },
                        )
                        .size_full(),
                    ),
                )
                .child(
                    v_flex()
                        .items_center()
                        .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().child(city.city.clone()))
                        .child(div().text_size(px(9.5)).text_color(muted).child(city.day_label))
                        .child(div().text_size(px(9.5)).text_color(muted).child(city.offset_label.clone())),
                )
        }))
        .into_any_element()
}

// ------------------------------------------------------------------ 5. Screen Time

fn render_screen_time(feed: &MacWidgetFeed) -> AnyElement {
    let (_, sep, fg, muted) = card_surface(feed.dark);
    let st = &feed.screen_time;
    let total_str = format!("{}h {}m", st.total_minutes / 60, st.total_minutes % 60);
    let bars = st.hourly_minutes;
    let grid_col: Hsla = Hsla { a: 0.25, ..sep };
    let bar_col: Hsla = if feed.dark { rgb(0xE5E7EB).into() } else { rgb(0x2563EB).into() };

    h_flex()
        .size_full()
        .px(px(14.0))
        .py(px(12.0))
        .gap(px(12.0))
        .child(
            v_flex()
                .flex_1()
                .h_full()
                .justify_between()
                .child(
                    h_flex()
                        .gap(px(8.0))
                        .items_center()
                        .child(
                            div()
                                .size(px(26.0))
                                .rounded_full()
                                .bg(rgba(0x3B82F633))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(L::User).size(px(14.0)).text_color(fg)),
                        )
                        .child(div().text_size(px(20.0)).font_weight(FontWeight::BOLD).text_color(fg).child(total_str)),
                )
                .child(
                    div().w_full().h(px(62.0)).child(
                        canvas(
                            move |_, _, _| {},
                            move |bounds, _, window, _| {
                                let x0 = f32::from(bounds.origin.x);
                                let y0 = f32::from(bounds.origin.y);
                                let w = f32::from(bounds.size.width);
                                let h = f32::from(bounds.size.height);
                                for frac in [0.0f32, 0.5, 1.0] {
                                    window.paint_quad(fill(
                                        Bounds::new(point(px(x0), px(y0 + frac * (h - 1.0))), size(px(w), px(1.0))),
                                        grid_col,
                                    ));
                                }
                                let slot = w / 24.0;
                                let bw = (slot - 2.0).max(2.0);
                                for (i, &mins) in bars.iter().enumerate() {
                                    let bh = (f32::from(mins.min(60)) / 60.0) * h;
                                    if bh > 1.0 {
                                        window.paint_quad(fill(
                                            Bounds::new(point(px(x0 + i as f32 * slot), px(y0 + h - bh)), size(px(bw), px(bh))),
                                            bar_col,
                                        ));
                                    }
                                }
                            },
                        )
                        .size_full(),
                    ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .text_size(px(9.0))
                        .text_color(muted)
                        .child("12 AM")
                        .child("6 AM")
                        .child("12 PM")
                        .child("6 PM"),
                ),
        )
        .child(
            v_flex()
                .w(px(92.0))
                .h_full()
                .justify_center()
                .gap(px(7.0))
                .when(st.top_apps.is_empty(), |d| {
                    d.child(div().text_size(px(10.5)).text_color(muted).child("Collecting activity..."))
                })
                .children(st.top_apps.iter().take(4).map(|app| {
                    let badge = app.name.chars().next().unwrap_or('A').to_uppercase().to_string();
                    h_flex()
                        .w_full()
                        .gap(px(6.0))
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .size(px(18.0))
                                .rounded(px(4.5))
                                .bg(rgba(0xFFFFFF24))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(9.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(fg)
                                .child(badge),
                        )
                        .child(div().flex_1().truncate().text_size(px(10.5)).text_color(fg).child(app.name.clone()))
                        .child(div().text_size(px(10.5)).text_color(muted).child(format!("{}m", app.minutes)))
                })),
        )
        .into_any_element()
}

// ------------------------------------------------------------------ 6. Weather (6-Hour Strip)

fn wx_icon(code: u8, is_day: bool) -> L {
    match weather_picture(code, is_day) {
        WeatherPicture::Sun => L::Sun,
        WeatherPicture::Moon => L::Moon,
        WeatherPicture::CloudSun => L::CloudSun,
        WeatherPicture::CloudMoon => L::CloudMoon,
        WeatherPicture::Cloud => L::Cloud,
        WeatherPicture::Fog => L::CloudFog,
        WeatherPicture::Drizzle => L::CloudDrizzle,
        WeatherPicture::Rain => L::CloudRain,
        WeatherPicture::Snow => L::CloudSnow,
        WeatherPicture::Thunder => L::CloudLightning,
        WeatherPicture::Hail => L::CloudHail,
    }
}

fn fmt_deg(c: f32, temp_f: bool) -> String {
    let v = if temp_f { c * 9.0 / 5.0 + 32.0 } else { c };
    format!("{v:.0}°")
}

fn render_weather(feed: &MacWidgetFeed) -> AnyElement {
    let (_, _, fg, muted) = card_surface(feed.dark);
    let city = if feed.city.trim().is_empty() { "Local Weather" } else { feed.city.trim() };
    let cur_temp = feed.obs.map_or_else(|| "--°".into(), |o| fmt_deg(o.temp_c, feed.temp_f));
    let cur_is_day = feed.obs.is_none_or(|o| o.is_day);
    let cur_code = feed.obs.map_or(0, |o| o.code);
    let cur_word = rf_win::weather::condition(cur_code);
    let cond_label = format!("{cur_word:?}");
    let hl_str = match (feed.high_c, feed.low_c) {
        (Some(hi), Some(lo)) => format!("H:{}  L:{}", fmt_deg(hi, feed.temp_f), fmt_deg(lo, feed.temp_f)),
        _ => String::new(),
    };

    v_flex()
        .size_full()
        .px(px(16.0))
        .py(px(12.0))
        .justify_between()
        .child(
            h_flex()
                .w_full()
                .items_start()
                .justify_between()
                .child(
                    v_flex()
                        .child(
                            h_flex()
                                .gap(px(4.0))
                                .items_center()
                                .child(div().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(city.to_string()))
                                .child(Icon::new(L::Navigation).size(px(11.0)).text_color(fg)),
                        )
                        .child(div().text_size(px(34.0)).line_height(px(38.0)).font_weight(FontWeight::LIGHT).text_color(fg).child(cur_temp)),
                )
                .child(
                    v_flex()
                        .items_end()
                        .child(Icon::new(wx_icon(cur_code, cur_is_day)).size(px(18.0)).text_color(fg))
                        .child(div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(fg).child(cond_label))
                        .when(!hl_str.is_empty(), |d| d.child(div().text_size(px(10.5)).text_color(muted).child(hl_str))),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .children(feed.hourly.iter().take(6).map(|hr| {
                    v_flex()
                        .w(px(46.0))
                        .items_center()
                        .gap(px(3.0))
                        .child(div().text_size(px(9.5)).font_weight(FontWeight::MEDIUM).text_color(muted).child(hr.hour_label.clone()))
                        .child(Icon::new(wx_icon(hr.code, hr.is_day)).size(px(14.0)).text_color(fg))
                        .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(fmt_deg(hr.temp_c, feed.temp_f)))
                })),
        )
        .into_any_element()
}

/// Background-fetched widget snapshot (WinRT Bluetooth, registry time zones, disk-backed screen time).
#[derive(Clone, Default)]
pub struct BgWidgetSnapshot {
    pub batteries: Vec<rf_win::sysstatus::bt_battery::DeviceBattery>,
    pub world: Vec<rf_win::sysstatus::world_clock::WorldCityTime>,
    pub screen_time: rf_win::sysstatus::screentime::ScreenTimeSnapshot,
}

/// Reads heavy widget feeds off the UI thread.
pub fn read_bg_snapshot(city_idxs: [u8; 4]) -> BgWidgetSnapshot {
    let presets = rf_win::sysstatus::world_clock::preset_cities();
    let chosen: Vec<_> = city_idxs
        .iter()
        .map(|&i| presets.get(usize::from(i)).cloned().unwrap_or_else(|| presets[0].clone()))
        .collect();
    BgWidgetSnapshot {
        batteries: rf_win::sysstatus::bt_battery::read_devices(),
        world: rf_win::sysstatus::world_clock::now_for(&chosen),
        screen_time: rf_win::sysstatus::screentime::snapshot(),
    }
}

/// Pure UI-thread assembly from a [`BgWidgetSnapshot`] plus in-memory `WeatherState` and `Settings`.
pub fn assemble_feed(dark: bool, bg: BgWidgetSnapshot, cx: &App) -> MacWidgetFeed {
    let s = cx.try_global::<crate::settings::Settings>();
    let temp_f = s.is_some_and(|st| st.temp_unit_fahrenheit);
    let ws = cx.try_global::<super::weather_state::WeatherState>();
    let obs = ws.and_then(|w| w.observation);
    let ext = ws.and_then(|w| w.extended.as_ref());
    let city = ws
        .map(|w| w.city.clone())
        .filter(|c| !c.is_empty())
        .or_else(|| s.map(|st| st.dock_weather_city.clone()))
        .unwrap_or_default();

    MacWidgetFeed {
        local: rf_win::dock::clock::local_time(),
        batteries: bg.batteries,
        world: bg.world,
        screen_time: bg.screen_time,
        obs,
        city,
        high_c: ext.and_then(|e| e.high_c),
        low_c: ext.and_then(|e| e.low_c),
        hourly: ext.map(|e| e.hourly.clone()).unwrap_or_default(),
        temp_f,
        dark,
    }
}

/// Non-blocking fallback feed for first-frame render before the background snapshot arrives.
pub fn cached_fallback_feed(dark: bool, cx: &App) -> MacWidgetFeed {
    assemble_feed(dark, BgWidgetSnapshot::default(), cx)
}

/// Builds a snapshot of all widget feeds synchronously (prefer [`read_bg_snapshot`] + [`assemble_feed`] on background tasks).
#[allow(dead_code)]
pub fn snapshot_feed(dark: bool, cx: &App) -> MacWidgetFeed {
    let city_idxs = cx
        .try_global::<crate::settings::Settings>()
        .map_or([0, 10, 11, 3], |st| st.dock_widgets.world_cities);
    assemble_feed(dark, read_bg_snapshot(city_idxs), cx)
}

#[cfg(test)]
mod tests {
    use super::MacWidgetId;

    #[test]
    fn all_six_mac_widgets_have_distinct_indices_and_valid_sizes() {
        let mut bits = 0u8;
        for id in MacWidgetId::ALL {
            assert_eq!(bits & id.bit(), 0);
            bits |= id.bit();
            let (w, h) = id.size();
            assert!(w >= 160.0 && h >= 130.0);
        }
        assert_eq!(bits, 0b0011_1111);
    }
}
