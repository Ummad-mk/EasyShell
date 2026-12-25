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
use crate::settings::{MacWidgetId, ThemePref};

#[derive(Clone)]
pub struct MacWidgetFeed {
    pub local: ClockTime,
    pub batteries: Vec<DeviceBattery>,
    pub world: Vec<WorldCityTime>,
    pub screen_time: ScreenTimeSnapshot,
    pub obs: Option<Observation>,
    pub city: String,
    pub feels_like_c: Option<f32>,
    pub humidity_pct: Option<u8>,
    pub wind_kph: Option<f32>,
    pub precip_prob: Option<u8>,
    pub uv_index: Option<f32>,
    pub high_c: Option<f32>,
    pub low_c: Option<f32>,
    pub hourly: Vec<HourlyWeather>,
    pub temp_f: bool,
    pub dark: bool,
    pub theme: ThemePref,
    pub opacity: f32,
}

impl MacWidgetFeed {
    /// Whether the widget `id` draws something else from this feed than from `old`. (The digital clock reads the time when it is
    /// drawn: it is drawn every time and not asked about here.)
    pub fn differs_for(&self, old: &MacWidgetFeed, id: MacWidgetId) -> bool {
        if (self.dark, self.theme, self.opacity) != (old.dark, old.theme, old.opacity) {
            return true;
        }
        let day = |f: &MacWidgetFeed| (f.local.year, f.local.month, f.local.day);
        match id {
            MacWidgetId::DigitalClock => false,
            MacWidgetId::MonthCalendar => day(self) != day(old),
            MacWidgetId::Batteries => self.batteries != old.batteries,
            MacWidgetId::WorldClock => self.world != old.world,
            MacWidgetId::ScreenTime => self.screen_time != old.screen_time,
            MacWidgetId::Weather => {
                (self.obs != old.obs || self.city != old.city || self.hourly != old.hourly || self.temp_f != old.temp_f || self.local.hour != old.local.hour)
                    || (self.feels_like_c, self.humidity_pct, self.wind_kph) != (old.feels_like_c, old.humidity_pct, old.wind_kph)
                    || (self.precip_prob, self.uv_index, self.high_c, self.low_c) != (old.precip_prob, old.uv_index, old.high_c, old.low_c)
            }
        }
    }
}

#[derive(Clone, Copy)]
struct WidgetSurface {
    bg: Hsla,
    border: Hsla,
    sub_card: Hsla,
    fg: Hsla,
    muted: Hsla,
    accent: Hsla,
    accent_fg: Hsla,
    is_dark: bool,
}

fn widget_surface(feed: &MacWidgetFeed) -> WidgetSurface {
    let gold: Hsla = rgb(super::look::EMPEROR_GOLD).into();
    let is_dark = match feed.theme {
        ThemePref::Light | ThemePref::Emperor => false,
        ThemePref::Dark | ThemePref::Black | ThemePref::EmperorDark => true,
        ThemePref::System | ThemePref::Translucent | ThemePref::Acrylic => feed.dark,
    };
    let sys_accent = if is_dark {
        crate::theme::Palette::dark().accent
    } else {
        crate::theme::Palette::light().accent
    };
    match feed.theme {
        ThemePref::Emperor => WidgetSurface {
            bg: rgb(0xFFFFFF).into(),
            border: gold,
            sub_card: rgba(0xD4AF3712).into(),
            fg: rgb(0x1A1A1A).into(),
            muted: rgb(0x6E5D38).into(),
            accent: rgb(0xC59B27).into(),
            accent_fg: rgb(0xFFFFFF).into(),
            is_dark: false,
        },
        ThemePref::EmperorDark => WidgetSurface {
            bg: rgb(0x09090B).into(),
            border: gold,
            sub_card: rgba(0xD4AF3714).into(),
            fg: rgb(0xFFFFFF).into(),
            muted: rgb(0xD4C59A).into(),
            accent: gold,
            accent_fg: rgb(0x09090B).into(),
            is_dark: true,
        },
        ThemePref::Black => WidgetSurface {
            bg: rgb(0x000000).into(),
            border: rgba(0xFFFFFF2A).into(),
            sub_card: rgba(0xFFFFFF0D).into(),
            fg: rgb(0xFFFFFF).into(),
            muted: rgba(0xFFFFFFA8).into(),
            accent: sys_accent,
            accent_fg: rgb(0x000000).into(),
            is_dark: true,
        },
        ThemePref::Translucent | ThemePref::Acrylic => {
            let mut bg = super::look::fallback_fill_for(is_dark, feed.theme, feed.opacity, false).hsla();
            bg.a = (bg.a + 0.36).clamp(0.58, 0.92);
            if is_dark {
                WidgetSurface {
                    bg,
                    border: rgba(0xFFFFFF28).into(),
                    sub_card: rgba(0xFFFFFF0E).into(),
                    fg: rgb(0xF8FAFC).into(),
                    muted: rgba(0xFFFFFF99).into(),
                    accent: sys_accent,
                    accent_fg: rgb(0x09090B).into(),
                    is_dark: true,
                }
            } else {
                WidgetSurface {
                    bg,
                    border: rgba(0x0F172A1E).into(),
                    sub_card: rgba(0x0F172A0A).into(),
                    fg: rgb(0x111827).into(),
                    muted: rgba(0x11182796).into(),
                    accent: sys_accent,
                    accent_fg: rgb(0xFFFFFF).into(),
                    is_dark: false,
                }
            }
        }
        ThemePref::Light | ThemePref::Dark | ThemePref::System => {
            if is_dark {
                WidgetSurface {
                    bg: rgba(0x16181FE4).into(),
                    border: rgba(0xFFFFFF22).into(),
                    sub_card: rgba(0xFFFFFF0C).into(),
                    fg: rgb(0xFFFFFF).into(),
                    muted: rgba(0xFFFFFF99).into(),
                    accent: sys_accent,
                    accent_fg: rgb(0x09090B).into(),
                    is_dark: true,
                }
            } else {
                WidgetSurface {
                    bg: rgba(0xF7F8FCE8).into(),
                    border: rgba(0x00000018).into(),
                    sub_card: rgba(0x00000008).into(),
                    fg: rgb(0x111827).into(),
                    muted: rgba(0x11182799).into(),
                    accent: sys_accent,
                    accent_fg: rgb(0xFFFFFF).into(),
                    is_dark: false,
                }
            }
        }
    }
}

pub fn mac_card_themed(id: MacWidgetId, feed: &MacWidgetFeed, width: f32, height: f32, body: AnyElement) -> AnyElement {
    let s = widget_surface(feed);
    div()
        .id(("mac-widget", id.index()))
        .w(px(width))
        .h(px(height))
        .rounded(px(20.0))
        .bg(s.bg)
        .border_1()
        .border_color(s.border)
        .text_color(s.fg)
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
    mac_card_themed(id, feed, w, h, body)
}

/// Sakamoto's day-of-week (`0 = Sun .. 6 = Sat`).
fn weekday_index(y: u16, m: u8, d: u8) -> usize {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let mut year = i32::from(y);
    let mon = usize::from(m.clamp(1, 12));
    if mon < 3 {
        year -= 1;
    }
    ((year + year / 4 - year / 100 + year / 400 + T[mon - 1] + i32::from(d)).rem_euclid(7)) as usize
}

// ------------------------------------------------------------------ 1. Digital Clock (60 perimeter ticks + date & AM/PM)

fn render_digital_clock(feed: &MacWidgetFeed) -> AnyElement {
    let s = widget_surface(feed);
    let dim_tick: Hsla = Hsla { a: 0.22, ..s.fg };
    let sec = feed.local.second;
    let h12 = if feed.local.hour == 0 {
        12
    } else if feed.local.hour > 12 {
        feed.local.hour - 12
    } else {
        feed.local.hour
    };
    let am_pm = if feed.local.hour < 12 { "AM" } else { "PM" };
    let time_str = format!("{h12}:{:02}", feed.local.minute);
    const WDAYS: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
    const MONS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
    let wd = WDAYS[weekday_index(feed.local.year, feed.local.month, feed.local.day)];
    let mn = MONS.get(usize::from(feed.local.month.saturating_sub(1))).copied().unwrap_or("DEC");
    let date_str = format!("{wd} · {mn} {}", feed.local.day);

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
                        let a = -FRAC_PI_2 + TAU * (f32::from(t) / 60.0);
                        let (ca, sa) = (a.cos(), a.sin());
                        let norm = (ca.abs().powf(4.0) + sa.abs().powf(4.0)).powf(-0.25);
                        let px_out = cx_p + ca * norm * rx;
                        let py_out = cy_p + sa * norm * ry;
                        let cardinal = t % 15 == 0;
                        let tick_len = if t == sec {
                            9.5
                        } else if cardinal {
                            8.5
                        } else if t % 5 == 0 {
                            7.0
                        } else {
                            5.0
                        };
                        let px_in = cx_p + ca * norm * (rx - tick_len);
                        let py_in = cy_p + sa * norm * (ry - tick_len);

                        let active = t == sec;
                        let col = if active {
                            s.accent
                        } else if t < sec {
                            Hsla { a: if cardinal { 0.65 } else { 0.42 }, ..s.fg }
                        } else if cardinal {
                            Hsla { a: 0.45, ..s.fg }
                        } else {
                            dim_tick
                        };
                        let stroke = if active { 2.6 } else if cardinal { 2.1 } else { 1.5 };
                        let mut pb = PathBuilder::stroke(px(stroke));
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
            v_flex()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .gap(px(2.0))
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded_full()
                        .bg(s.sub_card)
                        .text_size(px(8.5))
                        .line_height(px(10.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(s.accent)
                        .child(am_pm),
                )
                .child(
                    div()
                        .text_size(px(40.0))
                        .line_height(px(42.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(s.fg)
                        .child(time_str),
                )
                .child(
                    div()
                        .text_size(px(9.5))
                        .line_height(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(s.muted)
                        .child(date_str),
                ),
        )
        .into_any_element()
}

// ------------------------------------------------------------------ 2. Month Calendar (Header badge + weekday bar + highlighted today)

fn render_month_calendar(feed: &MacWidgetFeed) -> AnyElement {
    let s = widget_surface(feed);
    let y = i32::from(feed.local.year);
    let m = feed.local.month;
    let d = feed.local.day;
    let today = calendar::Date::new(y, m, d).unwrap_or_else(calendar::Date::first);
    let cells = calendar::month_grid(y, m, 0, Some(today));

    const MONTHS: [&str; 12] = [
        "JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE",
        "JULY", "AUGUST", "SEPTEMBER", "OCTOBER", "NOVEMBER", "DECEMBER",
    ];
    let month_name = MONTHS.get(usize::from(m.saturating_sub(1))).copied().unwrap_or("MONTH");
    let day_hdr = ["M", "T", "W", "T", "F", "S", "S"];

    v_flex()
        .size_full()
        .px(px(14.0))
        .py(px(11.0))
        .gap(px(4.0))
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_size(px(10.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(s.accent)
                        .child(format!("{month_name} {y}")),
                )
                .child(
                    div()
                        .px(px(5.5))
                        .py(px(1.0))
                        .rounded_full()
                        .bg(s.sub_card)
                        .text_size(px(8.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(s.muted)
                        .child(format!("{d}")),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .pb(px(3.0))
                .border_b_1()
                .border_color(Hsla { a: 0.25, ..s.border })
                .justify_between()
                .children(day_hdr.iter().enumerate().map(|(i, l)| {
                    let weekend = i >= 5;
                    div()
                        .w(px(18.0))
                        .flex()
                        .justify_center()
                        .text_size(px(8.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(if weekend { Hsla { a: 0.65, ..s.muted } } else { s.muted })
                        .child(*l)
                })),
        )
        .child(
            v_flex()
                .flex_1()
                .justify_between()
                .children(cells.iter().map(|week| {
                    h_flex().w_full().justify_between().items_center().children(week.iter().enumerate().map(|(i, cell)| {
                        let is_today = cell.today && cell.in_month;
                        let weekend = i >= 5;
                        let lbl = if cell.in_month { format!("{}", cell.date.day) } else { String::new() };
                        div()
                            .w(px(18.0))
                            .h(px(16.0))
                            .rounded_full()
                            .when(is_today, |el| el.bg(s.accent))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(9.5))
                            .font_weight(if is_today { FontWeight::BOLD } else { FontWeight::MEDIUM })
                            .text_color(if is_today {
                                s.accent_fg
                            } else if weekend {
                                s.muted
                            } else {
                                s.fg
                            })
                            .child(lbl)
                    }))
                })),
        )
        .into_any_element()
}

// ------------------------------------------------------------------ 3. Batteries (4-Ring Circular Gauges + Device Names & Charge Badges)

fn paint_battery_arc(window: &mut Window, cx_p: f32, cy_p: f32, r: f32, frac: f32, track: Hsla, arc_col: Hsla) {
    let segs = 36usize;
    let mut draw = |from: f32, span: f32, col: Hsla| {
        if span <= 0.01 {
            return;
        }
        let n = ((span * segs as f32).ceil() as usize).max(2);
        let mut pb = PathBuilder::stroke(px(4.8));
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

fn short_device_label(dev: &DeviceBattery) -> String {
    let raw = dev.name.trim();
    if !raw.is_empty() {
        return raw.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    }
    match dev.kind {
        DeviceKind::Laptop => "Laptop".into(),
        DeviceKind::Earbuds => "Earbuds".into(),
        DeviceKind::Headphones => "Audio".into(),
        DeviceKind::ChargingCase => "Case".into(),
        DeviceKind::Mouse => "Mouse".into(),
        DeviceKind::Keyboard => "Keyboard".into(),
        DeviceKind::Gamepad => "Controller".into(),
        DeviceKind::Device => "Device".into(),
    }
}

fn render_batteries(feed: &MacWidgetFeed) -> AnyElement {
    let s = widget_surface(feed);
    let track: Hsla = if s.is_dark { rgba(0xFFFFFF24).into() } else { rgba(0x00000018).into() };
    let green: Hsla = rgb(0x30D158).into();
    let amber: Hsla = rgb(0xF59E0B).into();
    let red: Hsla = rgb(0xEF4444).into();

    h_flex()
        .size_full()
        .px(px(14.0))
        .py(px(12.0))
        .items_center()
        .justify_between()
        .children((0..4usize).map(|idx| {
            if let Some(dev) = feed.batteries.get(idx) {
                let frac = f32::from(dev.percent) / 100.0;
                let ring_col = if dev.charging {
                    green
                } else if dev.percent <= 10 {
                    red
                } else if dev.percent <= 25 {
                    amber
                } else if idx == 0 {
                    green
                } else {
                    s.accent
                };
                let icon = device_icon(dev.kind);
                let name = short_device_label(dev);
                v_flex()
                    .w(px(74.0))
                    .items_center()
                    .gap(px(5.0))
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
                                    .child(Icon::new(icon).size(px(20.0)).text_color(s.fg)),
                            )
                            .when(dev.charging, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .right(px(0.0))
                                        .bottom(px(0.0))
                                        .size(px(16.0))
                                        .rounded_full()
                                        .bg(green)
                                        .border_1()
                                        .border_color(s.bg)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(Icon::new(L::Zap).size(px(9.0)).text_color(rgb(0x09090B))),
                                )
                            }),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .items_center()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .line_height(px(14.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(s.fg)
                                    .child(format!("{}%", dev.percent)),
                            )
                            .child(
                                div()
                                    .max_w(px(72.0))
                                    .truncate()
                                    .text_size(px(9.0))
                                    .line_height(px(10.5))
                                    .text_color(s.muted)
                                    .child(name),
                            ),
                    )
            } else {
                v_flex()
                    .w(px(74.0))
                    .items_center()
                    .gap(px(5.0))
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
                                        paint_battery_arc(window, cx_p, cy_p, r, 0.0, track, track);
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
                                    .child(Icon::new(L::Bluetooth).size(px(16.0)).text_color(Hsla { a: 0.28, ..s.muted })),
                            ),
                    )
                    .child(
                        v_flex()
                            .items_center()
                            .gap(px(1.0))
                            .child(div().text_size(px(12.0)).text_color(Hsla { a: 0.45, ..s.muted }).child("--"))
                            .child(div().text_size(px(9.0)).text_color(Hsla { a: 0.45, ..s.muted }).child("Empty")),
                    )
            }
        }))
        .into_any_element()
}

// ------------------------------------------------------------------ 4. World Clock (4 Analog Dials + Digital Times + Day/Night Badge)

fn render_world_clock(feed: &MacWidgetFeed) -> AnyElement {
    let s = widget_surface(feed);
    let orange: Hsla = rgb(0xFF9F0A).into();

    h_flex()
        .size_full()
        .px(px(10.0))
        .py(px(10.0))
        .items_center()
        .justify_between()
        .children(feed.world.iter().take(4).map(|city| {
            let h12 = f32::from(city.hour % 12) + f32::from(city.minute) / 60.0;
            let m_f = f32::from(city.minute) + f32::from(city.second) / 60.0;
            let sec_f = f32::from(city.second) / 60.0;
            let is_day = city.is_day;
            let dial_bg: Hsla = if is_day { rgb(0xEEF2F7).into() } else { rgb(0x1C1E26).into() };
            let dial_border: Hsla = if is_day { rgba(0x00000018).into() } else { rgba(0xFFFFFF22).into() };
            let hand_col: Hsla = if is_day { rgb(0x111827).into() } else { rgb(0xF8FAFC).into() };
            let tick_col: Hsla = if is_day { rgba(0x11182766).into() } else { rgba(0xFFFFFF66).into() };
            let digital = format!("{:02}:{:02}", city.hour, city.minute);

            v_flex()
                .w(px(76.0))
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .relative()
                        .size(px(58.0))
                        .rounded_full()
                        .bg(dial_bg)
                        .border_1()
                        .border_color(dial_border)
                        .child(
                            canvas(
                                move |_, _, _| {},
                                move |bounds, _, window, _| {
                                    let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                                    let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                                    let r = f32::from(bounds.size.width) * 0.5 - 3.5;

                                    for i in 0..12 {
                                        let a = -FRAC_PI_2 + TAU * (i as f32 / 12.0);
                                        let major = i % 3 == 0;
                                        let len = if major { 5.0 } else { 3.0 };
                                        let mut pb = PathBuilder::stroke(px(if major { 1.6 } else { 1.1 }));
                                        pb.move_to(point(px(cx_p + (r - len) * a.cos()), px(cy_p + (r - len) * a.sin())));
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
                                    draw_hand(h12 / 12.0, r * 0.50, 2.2, hand_col);
                                    draw_hand(m_f / 60.0, r * 0.76, 1.6, hand_col);
                                    draw_hand(sec_f, r * 0.84, 1.0, orange);
                                },
                            )
                            .size_full(),
                        )
                        .child(
                            div()
                                .absolute()
                                .right(px(1.0))
                                .bottom(px(1.0))
                                .size(px(14.0))
                                .rounded_full()
                                .bg(if is_day { rgb(0xFEF3C7) } else { rgb(0x312E81) })
                                .border_1()
                                .border_color(s.bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(if is_day { L::Sun } else { L::Moon })
                                        .size(px(8.0))
                                        .text_color(if is_day { rgb(0xD97706) } else { rgb(0xC7D2FE) }),
                                ),
                        ),
                )
                .child(
                    v_flex()
                        .w_full()
                        .items_center()
                        .gap(px(1.0))
                        .child(div().max_w(px(74.0)).truncate().text_size(px(11.0)).line_height(px(12.5)).font_weight(FontWeight::BOLD).text_color(s.fg).child(city.city.clone()))
                        .child(div().text_size(px(10.0)).line_height(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(s.accent).child(digital))
                        .child(div().text_size(px(8.5)).line_height(px(10.0)).text_color(s.muted).child(format!("{} · {}", city.day_label, city.offset_label))),
                )
        }))
        .into_any_element()
}

// ------------------------------------------------------------------ 5. Screen Time (Total + Yesterday Delta + Hourly Bars + Top Apps Progress)

fn format_mins(m: u32) -> String {
    if m >= 60 {
        format!("{}h {}m", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

fn render_screen_time(feed: &MacWidgetFeed) -> AnyElement {
    let s = widget_surface(feed);
    let st = &feed.screen_time;
    let total_str = format!("{}h {}m", st.total_minutes / 60, st.total_minutes % 60);
    let bars = st.hourly_minutes;
    let grid_col: Hsla = Hsla { a: 0.25, ..s.border };
    let bar_col: Hsla = s.accent;
    let max_app_mins = st.top_apps.first().map_or(1, |a| a.minutes.max(1));

    let delta_badge = st.delta_vs_yesterday_pct.map(|pct| {
        let up = pct > 0;
        let col: Hsla = if up { rgb(0xF59E0B).into() } else { rgb(0x22C55E).into() };
        let bg: Hsla = Hsla { a: 0.16, ..col };
        let txt = if up { format!("↑{pct}%") } else { format!("↓{}%", pct.abs()) };
        (txt, col, bg)
    });

    h_flex()
        .size_full()
        .px(px(14.0))
        .py(px(11.0))
        .gap(px(12.0))
        .child(
            v_flex()
                .flex_1()
                .h_full()
                .justify_between()
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(
                            h_flex()
                                .gap(px(7.0))
                                .items_center()
                                .child(
                                    div()
                                        .size(px(24.0))
                                        .rounded_full()
                                        .bg(Hsla { a: 0.18, ..s.accent })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(Icon::new(L::User).size(px(13.0)).text_color(s.accent)),
                                )
                                .child(div().text_size(px(18.5)).font_weight(FontWeight::BOLD).text_color(s.fg).child(total_str)),
                        )
                        .when_some(delta_badge, |d, (txt, col, bg)| {
                            d.child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.5))
                                    .rounded_full()
                                    .bg(bg)
                                    .text_size(px(8.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(col)
                                    .child(txt),
                            )
                        }),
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
                                let bw = (slot - 2.0).max(2.2);
                                for (i, &mins) in bars.iter().enumerate() {
                                    let bh = (f32::from(mins.min(60)) / 60.0) * h;
                                    if bh > 1.0 {
                                        window.paint_quad(
                                            fill(
                                                Bounds::new(point(px(x0 + i as f32 * slot), px(y0 + h - bh)), size(px(bw), px(bh))),
                                                bar_col,
                                            )
                                            .corner_radii(Corners::all(px(1.5))),
                                        );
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
                        .text_size(px(8.5))
                        .text_color(s.muted)
                        .child("12 AM")
                        .child("6 AM")
                        .child("12 PM")
                        .child("6 PM")
                        .child("12 AM"),
                ),
        )
        .child(
            v_flex()
                .w(px(106.0))
                .h_full()
                .pl(px(10.0))
                .border_l_1()
                .border_color(Hsla { a: 0.28, ..s.border })
                .justify_center()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(px(8.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(s.muted)
                        .child("TOP APPS"),
                )
                .when(st.top_apps.is_empty(), |d| {
                    d.child(div().text_size(px(10.0)).text_color(s.muted).child("Collecting activity..."))
                })
                .children(st.top_apps.iter().take(4).map(|app| {
                    let badge = app.name.chars().next().unwrap_or('A').to_uppercase().to_string();
                    let frac = (app.minutes as f32 / max_app_mins as f32).clamp(0.08, 1.0);
                    v_flex()
                        .w_full()
                        .gap(px(2.5))
                        .child(
                            h_flex()
                                .w_full()
                                .gap(px(5.0))
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .size(px(16.0))
                                        .rounded(px(4.0))
                                        .bg(s.sub_card)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(8.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(s.accent)
                                        .child(badge),
                                )
                                .child(div().flex_1().truncate().text_size(px(10.0)).text_color(s.fg).child(app.name.clone()))
                                .child(div().text_size(px(9.5)).text_color(s.muted).child(format_mins(app.minutes))),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(2.5))
                                .rounded_full()
                                .bg(s.sub_card)
                                .child(div().h_full().w(relative(frac)).rounded_full().bg(s.accent)),
                        )
                })),
        )
        .into_any_element()
}

// ------------------------------------------------------------------ 6. Weather (Conditions, Feels Like, Wind/Humidity/Rain, 6-Hour Card)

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

fn wx_icon_color(code: u8, is_day: bool, fallback: Hsla) -> Hsla {
    match weather_picture(code, is_day) {
        WeatherPicture::Sun | WeatherPicture::CloudSun => rgb(0xFBBF24).into(),
        WeatherPicture::Moon | WeatherPicture::CloudMoon => rgb(0x818CF8).into(),
        WeatherPicture::Drizzle | WeatherPicture::Rain | WeatherPicture::Hail => rgb(0x38BDF8).into(),
        WeatherPicture::Thunder => rgb(0xF59E0B).into(),
        _ => fallback,
    }
}

fn fmt_deg(c: f32, temp_f: bool) -> String {
    let v = if temp_f { c * 9.0 / 5.0 + 32.0 } else { c };
    format!("{v:.0}°")
}

fn render_weather(feed: &MacWidgetFeed) -> AnyElement {
    let s = widget_surface(feed);
    let city = if feed.city.trim().is_empty() { "Local Weather" } else { feed.city.trim() };
    let cur_temp = feed.obs.map_or_else(|| "--°".into(), |o| fmt_deg(o.temp_c, feed.temp_f));
    let cur_is_day = feed.obs.is_none_or(|o| o.is_day);
    let cur_code = feed.obs.map_or(0, |o| o.code);
    // (before the first reading there is no code: 0 would read as a clear sky)
    let cond_label = feed.obs.and_then(|o| super::weather_text::code_label(o.code)).unwrap_or(if feed.obs.is_some() { "" } else { "No weather yet" });
    let hl_str = match (feed.high_c, feed.low_c) {
        (Some(hi), Some(lo)) => format!("H:{}  L:{}", fmt_deg(hi, feed.temp_f), fmt_deg(lo, feed.temp_f)),
        _ => String::new(),
    };
    let feels_str = feed.feels_like_c.map(|f| format!("Feels {}", fmt_deg(f, feed.temp_f)));

    v_flex()
        .size_full()
        .px(px(14.0))
        .py(px(10.0))
        .justify_between()
        .child(
            h_flex()
                .w_full()
                .items_start()
                .justify_between()
                .child(
                    v_flex()
                        .gap(px(1.0))
                        .child(
                            h_flex()
                                .gap(px(4.0))
                                .items_center()
                                .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(s.fg).child(city.to_string()))
                                .child(Icon::new(L::Navigation).size(px(10.5)).text_color(s.accent)),
                        )
                        .child(
                            h_flex()
                                .items_baseline()
                                .gap(px(6.0))
                                .child(div().text_size(px(30.0)).line_height(px(33.0)).font_weight(FontWeight::LIGHT).text_color(s.fg).child(cur_temp))
                                .when_some(feels_str, |d, f| {
                                    d.child(div().text_size(px(9.5)).text_color(s.muted).child(f))
                                }),
                        ),
                )
                .child(
                    v_flex()
                        .items_end()
                        .gap(px(2.0))
                        .child(
                            h_flex()
                                .gap(px(5.0))
                                .items_center()
                                .when(feed.obs.is_some(), |d| d.child(Icon::new(wx_icon(cur_code, cur_is_day)).size(px(17.0)).text_color(wx_icon_color(cur_code, cur_is_day, s.fg))))
                                .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(s.fg).child(cond_label)),
                        )
                        .when(!hl_str.is_empty(), |d| d.child(div().text_size(px(9.5)).text_color(s.muted).child(hl_str)))
                        .child(
                            h_flex()
                                .gap(px(6.0))
                                .when_some(feed.humidity_pct, |d, h| {
                                    d.child(div().text_size(px(9.0)).text_color(s.muted).child(format!("{h}% RH")))
                                })
                                .when_some(feed.wind_kph, |d, w| {
                                    d.child(div().text_size(px(9.0)).text_color(s.muted).child(format!("{w:.0} km/h")))
                                })
                                .when_some(feed.precip_prob.filter(|&p| p > 0), |d, p| {
                                    d.child(div().text_size(px(9.0)).text_color(rgb(0x38BDF8)).child(format!("{p}% rain")))
                                })
                                .when_some(feed.uv_index.filter(|&u| u >= 1.0), |d, u| {
                                    d.child(div().text_size(px(9.0)).text_color(s.muted).child(format!("UV {u:.0}")))
                                }),
                        ),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .px(px(6.0))
                .py(px(5.0))
                .rounded(px(10.0))
                .bg(s.sub_card)
                .justify_between()
                .items_center()
                .when(feed.hourly.is_empty(), |d| {
                    d.justify_center().child(div().text_size(px(10.0)).text_color(s.muted).child("Configure city or enable Location for hourly forecast"))
                })
                .children(feed.hourly.iter().take(6).map(|hr| {
                    v_flex()
                        .w(px(46.0))
                        .items_center()
                        .gap(px(2.5))
                        .child(div().text_size(px(9.0)).font_weight(FontWeight::MEDIUM).text_color(s.muted).child(hr.hour_label.clone()))
                        .child(Icon::new(wx_icon(hr.code, hr.is_day)).size(px(13.5)).text_color(wx_icon_color(hr.code, hr.is_day, s.fg)))
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(s.fg).child(fmt_deg(hr.temp_c, feed.temp_f)))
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

/// Selective background widget feeds so unused widgets (e.g. Batteries Bluetooth sweep, ScreenTime tracker)
/// never poll when not enabled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NeedBgFeeds {
    pub batteries: bool,
    pub world: bool,
    pub screen_time: bool,
}

impl NeedBgFeeds {
    pub fn for_desktop(w: &crate::settings::EasyWidgetsSettings) -> Self {
        Self {
            batteries: w.on_desktop(MacWidgetId::Batteries),
            world: w.on_desktop(MacWidgetId::WorldClock),
            screen_time: w.on_desktop(MacWidgetId::ScreenTime),
        }
    }

    pub fn for_drawer(w: &crate::settings::EasyWidgetsSettings) -> Self {
        Self {
            batteries: w.in_drawer(MacWidgetId::Batteries),
            world: w.in_drawer(MacWidgetId::WorldClock),
            screen_time: w.in_drawer(MacWidgetId::ScreenTime),
        }
    }
}

/// Reads only the needed widget feeds off the UI thread, caching WinRT Bluetooth sweeps for 15–30s.
pub fn read_bg_snapshot_for(city_idxs: [u8; 4], need: NeedBgFeeds) -> BgWidgetSnapshot {
    static BT_CACHE: std::sync::Mutex<Option<(std::time::Instant, Vec<rf_win::sysstatus::bt_battery::DeviceBattery>)>> =
        std::sync::Mutex::new(None);

    let batteries = if need.batteries {
        let ttl = rf_win::power_lifecycle::tier_duration(
            std::time::Duration::from_secs(15),
            std::time::Duration::from_secs(30),
            std::time::Duration::from_secs(45),
        );
        let cached = BT_CACHE
            .lock()
            .ok()
            .and_then(|g| g.as_ref().filter(|(at, _)| at.elapsed() < ttl).map(|(_, v)| v.clone()));
        if let Some(v) = cached {
            v
        } else {
            let fresh = rf_win::sysstatus::bt_battery::read_devices();
            if let Ok(mut g) = BT_CACHE.lock() {
                *g = Some((std::time::Instant::now(), fresh.clone()));
            }
            fresh
        }
    } else {
        Vec::new()
    };
    let world = if need.world {
        let presets = rf_win::sysstatus::world_clock::preset_cities();
        let chosen: Vec<_> = city_idxs
            .iter()
            .map(|&i| presets.get(usize::from(i)).cloned().unwrap_or_else(|| presets[0].clone()))
            .collect();
        rf_win::sysstatus::world_clock::now_for(&chosen)
    } else {
        Vec::new()
    };
    let screen_time = if need.screen_time {
        rf_win::sysstatus::screentime::snapshot()
    } else {
        Default::default()
    };
    BgWidgetSnapshot { batteries, world, screen_time }
}

/// Reads all heavy widget feeds off the UI thread.
#[allow(dead_code)]
pub fn read_bg_snapshot(city_idxs: [u8; 4]) -> BgWidgetSnapshot {
    read_bg_snapshot_for(city_idxs, NeedBgFeeds { batteries: true, world: true, screen_time: true })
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
        feels_like_c: ext.and_then(|e| e.feels_like_c),
        humidity_pct: ext.and_then(|e| e.humidity_pct),
        wind_kph: ext.and_then(|e| e.wind_kph),
        precip_prob: ext.and_then(|e| e.precip_prob),
        uv_index: ext.and_then(|e| e.uv_index),
        high_c: ext.and_then(|e| e.high_c),
        low_c: ext.and_then(|e| e.low_c),
        hourly: ext.map(|e| e.hourly.clone()).unwrap_or_default(),
        temp_f,
        dark,
        theme: super::host::effective_panel_theme(cx),
        opacity: super::host::effective_panel_opacity(cx),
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

#[cfg(test)]
mod redraw_tests {
    use super::{MacWidgetFeed, MacWidgetId};
    use crate::settings::ThemePref;
    use rf_win::dock::clock::ClockTime;

    #[test]
    fn a_widget_is_drawn_again_only_for_its_own_data() {
        let local = ClockTime { year: 2026, month: 1, day: 2, hour: 3, minute: 4, second: 5, millisecond: 0 };
        let old = MacWidgetFeed {
            local,
            batteries: Vec::new(),
            world: Vec::new(),
            screen_time: Default::default(),
            obs: None,
            city: "Lahore".into(),
            feels_like_c: None,
            humidity_pct: None,
            wind_kph: None,
            precip_prob: None,
            uv_index: None,
            high_c: None,
            low_c: None,
            hourly: Vec::new(),
            temp_f: false,
            dark: true,
            theme: ThemePref::Dark,
            opacity: 0.5,
        };
        let mut new = old.clone();
        new.local.second = 6;
        assert!(MacWidgetId::ALL.iter().all(|&id| !new.differs_for(&old, id)), "a new second changes nothing but the clock");
        new.screen_time.total_minutes = 1;
        assert!(new.differs_for(&old, MacWidgetId::ScreenTime) && !new.differs_for(&old, MacWidgetId::Weather));
        new.local.day = 3;
        assert!(new.differs_for(&old, MacWidgetId::MonthCalendar) && !new.differs_for(&old, MacWidgetId::Batteries));
        new.dark = false;
        assert!(new.differs_for(&old, MacWidgetId::Batteries), "a new look draws every one");
    }
}
