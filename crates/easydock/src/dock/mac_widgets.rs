//! Genuine macOS Sonoma / Sequoia style Widgets (`ClockTicks`, `MonthCalendar`, `Batteries`,
//! `WorldClock`, `ScreenTime`, `Weather`), shared between the Notification Center drawer and Desktop Pinned mode.

use std::cmp::Ordering;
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

use super::more_widgets::{self, MoreBg, MoreFeed, MoreNeed};
use super::plan::{WeatherPicture, weather_picture};
use crate::settings::{MacWidgetId, ThemePref, WidgetDimMode, WidgetSize, WidgetThemeStyle};
use crate::t;

#[derive(Clone)]
pub struct MacWidgetFeed {
    pub local: ClockTime,
    /// The user's short time runs 0 to 23.
    pub h24: bool,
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
    pub surface_style: WidgetThemeStyle,
    pub dim_mode: WidgetDimMode,
    pub adaptive_wallpaper_tint: bool,
    pub wallpaper_tint_rgb: Option<u32>,
    /// True when a real HyperGlass backdrop (`PopupGlass`) is actively blurring behind this widget window.
    pub glass_live: bool,
    pub opacity: f32,
    /// The first day of the week, 0 Monday .. 6 Sunday.
    pub first_dow: u8,
    /// What the later widgets show (`more_widgets.rs`).
    pub more: MoreFeed,
}

impl MacWidgetFeed {
    /// Whether the widget `id` draws something else from this feed than from `old`. (The digital clock reads the time when it is
    /// drawn: it is drawn every time and not asked about here.)
    pub fn differs_for(&self, old: &MacWidgetFeed, id: MacWidgetId) -> bool {
        if self.h24 != old.h24
            || (self.dark, self.theme, self.surface_style, self.dim_mode, self.adaptive_wallpaper_tint, self.wallpaper_tint_rgb, self.opacity)
                != (old.dark, old.theme, old.surface_style, old.dim_mode, old.adaptive_wallpaper_tint, old.wallpaper_tint_rgb, old.opacity)
        {
            return true;
        }
        let day = |f: &MacWidgetFeed| (f.local.year, f.local.month, f.local.day);
        match id {
            MacWidgetId::DigitalClock => false,
            MacWidgetId::MonthCalendar => (day(self), self.first_dow) != (day(old), old.first_dow),
            MacWidgetId::Batteries => self.batteries != old.batteries,
            MacWidgetId::WorldClock => {
                let shown = |f: &MacWidgetFeed| f.world.iter().map(|c| (c.city.clone(), c.hour, c.minute, c.day_label, c.offset_label.clone(), c.is_day)).collect::<Vec<_>>();
                shown(self) != shown(old)
            }
            MacWidgetId::ScreenTime => self.screen_time != old.screen_time,
            MacWidgetId::Weather => {
                (self.obs != old.obs || self.city != old.city || self.hourly != old.hourly || self.temp_f != old.temp_f || self.local.hour != old.local.hour)
                    || (self.feels_like_c, self.humidity_pct, self.wind_kph) != (old.feels_like_c, old.humidity_pct, old.wind_kph)
                    || (self.precip_prob, self.uv_index, self.high_c, self.low_c) != (old.precip_prob, old.uv_index, old.high_c, old.low_c)
            }
            _ => more_widgets::differs(&self.more, &old.more, id),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct WidgetSurface {
    pub bg: Hsla,
    pub sheen_top: Hsla,
    pub sheen_bottom: Hsla,
    pub top_highlight: Hsla,
    pub border: Hsla,
    pub inner_border: Hsla,
    pub shadow_color: Hsla,
    pub shadow_alpha: f32,
    pub fg: Hsla,
    pub muted: Hsla,
    /// Tracks behind rings and meters, empty bars, the seconds still to come.
    pub faint: Hsla,
    pub accent: Hsla,
    pub accent_fg: Hsla,
    pub radius: f32,
}

fn with_alpha(mut c: Hsla, a: f32) -> Hsla {
    c.a = a.clamp(0.0, 1.0);
    c
}

pub(super) fn widget_surface(feed: &MacWidgetFeed) -> WidgetSurface {
    let solid = |v: u32| -> Hsla { rgb(v).into() };
    let thin = |v: u32| -> Hsla { rgba(v).into() };
    let gold = solid(super::look::EMPEROR_GOLD);
    let user_op = feed.opacity.clamp(0.18, 0.96);

    let effective_style = match feed.surface_style {
        WidgetThemeStyle::FollowTheme => match feed.theme {
            ThemePref::Light => WidgetThemeStyle::Light,
            ThemePref::Dark => WidgetThemeStyle::Dark,
            ThemePref::Black => WidgetThemeStyle::Black,
            ThemePref::Translucent => WidgetThemeStyle::Translucent,
            ThemePref::Acrylic => WidgetThemeStyle::Acrylic,
            ThemePref::Emperor => WidgetThemeStyle::Emperor,
            ThemePref::EmperorDark => WidgetThemeStyle::EmperorDark,
            ThemePref::System => WidgetThemeStyle::Glass,
        },
        explicit => explicit,
    };

    let dark = match effective_style {
        WidgetThemeStyle::Light | WidgetThemeStyle::Emperor => false,
        WidgetThemeStyle::Dark | WidgetThemeStyle::Black | WidgetThemeStyle::EmperorDark => true,
        WidgetThemeStyle::FollowTheme
        | WidgetThemeStyle::Clear
        | WidgetThemeStyle::Tinted
        | WidgetThemeStyle::Glass
        | WidgetThemeStyle::LiquidGlass
        | WidgetThemeStyle::Translucent
        | WidgetThemeStyle::Acrylic
        | WidgetThemeStyle::Solid => feed.dark,
    };

    let base_accent = if dark {
        crate::theme::Palette::dark().accent
    } else {
        crate::theme::Palette::light().accent
    };

    let mut s = if dark {
        WidgetSurface {
            bg: with_alpha(solid(0x141720), 0.92),
            sheen_top: thin(0xFFFFFF18),
            sheen_bottom: thin(0xFFFFFF04),
            top_highlight: thin(0xFFFFFF42),
            border: thin(0xFFFFFF26),
            inner_border: thin(0xFFFFFF10),
            shadow_color: thin(0x000000FF),
            shadow_alpha: 0.42,
            fg: solid(0xF8FAFC),
            muted: thin(0xE2E8F0D8),
            faint: thin(0xFFFFFF2A),
            accent: base_accent,
            accent_fg: solid(0x06131B),
            radius: 22.0,
        }
    } else {
        WidgetSurface {
            bg: with_alpha(solid(0xF8FAFD), 0.94),
            sheen_top: thin(0xFFFFFFCC),
            sheen_bottom: thin(0xFFFFFF18),
            top_highlight: thin(0xFFFFFFEE),
            border: thin(0x0F172A1C),
            inner_border: thin(0xFFFFFF88),
            shadow_color: thin(0x0F172AFF),
            shadow_alpha: 0.14,
            fg: solid(0x0F172A),
            muted: thin(0x1E293BD6),
            faint: thin(0x0F172A22),
            accent: base_accent,
            accent_fg: solid(0xFFFFFF),
            radius: 22.0,
        }
    };

    match effective_style {
        WidgetThemeStyle::Clear => {
            if dark {
                s.bg = with_alpha(solid(0x0E121B), (user_op + 0.28).clamp(0.80, 0.90));
                s.sheen_top = thin(0xFFFFFF2A);
                s.sheen_bottom = thin(0xFFFFFF08);
                s.top_highlight = thin(0xFFFFFF88);
                s.border = thin(0xFFFFFF44);
                s.inner_border = thin(0xFFFFFF1C);
                s.shadow_alpha = 0.48;
                s.radius = 24.0;
            } else {
                s.bg = with_alpha(solid(0xF8FAFD), (user_op + 0.32).clamp(0.82, 0.92));
                s.sheen_top = thin(0xFFFFFFEC);
                s.sheen_bottom = thin(0xFFFFFF24);
                s.top_highlight = thin(0xFFFFFFFF);
                s.border = thin(0xFFFFFFD0);
                s.inner_border = thin(0x0F172A14);
                s.shadow_alpha = 0.20;
                s.radius = 24.0;
            }
        }
        WidgetThemeStyle::Tinted => {
            let tint = feed.wallpaper_tint_rgb.map(solid).unwrap_or(base_accent);
            if dark {
                s.bg = with_alpha(tint, 0.86);
                s.sheen_top = with_alpha(base_accent, 0.14);
                s.sheen_bottom = thin(0x00000018);
                s.top_highlight = thin(0xFFFFFF54);
                s.border = thin(0xFFFFFF36);
                s.inner_border = with_alpha(base_accent, 0.22);
                s.shadow_alpha = 0.46;
                s.radius = 22.0;
            } else {
                s.bg = with_alpha(tint, 0.90);
                s.sheen_top = thin(0xFFFFFFC8);
                s.sheen_bottom = with_alpha(base_accent, 0.10);
                s.top_highlight = thin(0xFFFFFFFF);
                s.border = thin(0x0F172A1C);
                s.inner_border = with_alpha(base_accent, 0.18);
                s.shadow_alpha = 0.16;
                s.radius = 22.0;
            }
        }
        WidgetThemeStyle::Glass => {
            if dark {
                s.bg = with_alpha(solid(0x121622), (user_op + 0.30).clamp(0.80, 0.92));
                s.sheen_top = thin(0xE0F2FE24);
                s.sheen_bottom = thin(0xFFFFFF06);
                s.top_highlight = thin(0xFFFFFF5C);
                s.border = thin(0xFFFFFF38);
                s.inner_border = thin(0xBAE6FD1F);
                s.shadow_alpha = 0.46;
            } else {
                s.bg = with_alpha(solid(0xF1F5F9), (user_op + 0.28).clamp(0.80, 0.92));
                s.sheen_top = thin(0xFFFFFFD8);
                s.sheen_bottom = thin(0xE0F2FE30);
                s.top_highlight = thin(0xFFFFFFFF);
                s.border = thin(0xFFFFFFAA);
                s.inner_border = thin(0x0F172A16);
                s.shadow_alpha = 0.18;
            }
        }
        WidgetThemeStyle::LiquidGlass => {
            if dark {
                s.bg = with_alpha(solid(0x0F131E), (user_op + 0.30).clamp(0.80, 0.92));
                s.sheen_top = with_alpha(base_accent, 0.16);
                s.sheen_bottom = thin(0xFFFFFF0A);
                s.top_highlight = thin(0xFFFFFF88);
                s.border = thin(0xFFFFFF52);
                s.inner_border = with_alpha(base_accent, 0.24);
                s.shadow_alpha = 0.52;
                s.radius = 24.0;
            } else {
                s.bg = with_alpha(solid(0xF8FBFF), (user_op + 0.26).clamp(0.78, 0.90));
                s.sheen_top = thin(0xFFFFFFEB);
                s.sheen_bottom = with_alpha(base_accent, 0.12);
                s.top_highlight = thin(0xFFFFFFFF);
                s.border = thin(0xFFFFFFD8);
                s.inner_border = with_alpha(base_accent, 0.20);
                s.shadow_alpha = 0.22;
                s.radius = 24.0;
            }
        }
        WidgetThemeStyle::Translucent => {
            if dark {
                s.bg = with_alpha(solid(0x161922), (user_op + 0.32).clamp(0.82, 0.92));
                s.sheen_top = thin(0xFFFFFF1C);
                s.sheen_bottom = thin(0xFFFFFF05);
                s.top_highlight = thin(0xFFFFFF40);
                s.border = thin(0xFFFFFF2E);
            } else {
                s.bg = with_alpha(solid(0xF8FAFC), (user_op + 0.36).clamp(0.86, 0.94));
                s.sheen_top = thin(0xFFFFFFB8);
                s.sheen_bottom = thin(0xFFFFFF20);
                s.top_highlight = thin(0xFFFFFFE6);
                s.border = thin(0x0F172A1E);
            }
        }
        WidgetThemeStyle::Acrylic => {
            if dark {
                s.bg = with_alpha(solid(0x1C2029), (user_op + 0.32).clamp(0.82, 0.94));
                s.sheen_top = thin(0xFFFFFF20);
                s.sheen_bottom = thin(0x94A3B80C);
                s.top_highlight = thin(0xFFFFFF48);
                s.border = thin(0xFFFFFF30);
                s.inner_border = thin(0xFFFFFF14);
            } else {
                s.bg = with_alpha(solid(0xEEF2F6), (user_op + 0.32).clamp(0.82, 0.94));
                s.sheen_top = thin(0xFFFFFFDC);
                s.sheen_bottom = thin(0xCBD5E12E);
                s.top_highlight = thin(0xFFFFFFFF);
                s.border = thin(0xFFFFFF99);
                s.inner_border = thin(0x0F172A18);
            }
        }
        WidgetThemeStyle::Solid => {
            s.bg = if dark { solid(0x161922) } else { solid(0xFFFFFF) };
            s.sheen_top = thin(0x00000000);
            s.sheen_bottom = thin(0x00000000);
            s.top_highlight = if dark { thin(0xFFFFFF22) } else { thin(0xFFFFFFAA) };
        }
        WidgetThemeStyle::Black => {
            s.bg = solid(0x000000);
            s.sheen_top = thin(0xFFFFFF0E);
            s.sheen_bottom = thin(0x00000000);
            s.top_highlight = thin(0xFFFFFF3C);
            s.border = thin(0xFFFFFF2C);
            s.inner_border = thin(0xFFFFFF12);
            s.faint = thin(0xFFFFFF30);
        }
        WidgetThemeStyle::Emperor => {
            s = WidgetSurface {
                bg: solid(0xFCFBF7),
                sheen_top: thin(0xF5E7B255),
                sheen_bottom: thin(0xD4AF3710),
                top_highlight: thin(0xFFF6D6EE),
                border: solid(0xC59B27),
                inner_border: thin(0xD4AF3755),
                shadow_color: solid(0x3D2E0A),
                shadow_alpha: 0.16,
                fg: solid(0x1A1814),
                muted: solid(0x6E5D38),
                faint: thin(0xD4AF3740),
                accent: solid(0x8A690D),
                accent_fg: solid(0xFFFFFF),
                radius: 22.0,
            };
        }
        WidgetThemeStyle::EmperorDark => {
            s = WidgetSurface {
                bg: solid(0x0B0A08),
                sheen_top: thin(0xD4AF3722),
                sheen_bottom: thin(0x00000000),
                top_highlight: thin(0xF5D97AAA),
                border: gold,
                inner_border: thin(0xD4AF3744),
                shadow_color: solid(0x000000),
                shadow_alpha: 0.56,
                muted: solid(0xD4C59A),
                faint: thin(0xD4AF3740),
                accent: gold,
                accent_fg: solid(0x09090B),
                ..s
            };
        }
        WidgetThemeStyle::Light | WidgetThemeStyle::Dark | WidgetThemeStyle::FollowTheme => {}
    }
    // Subtle adaptive wallpaper tint bleed when enabled (matching macOS "Allow wallpaper tinting").
    if feed.adaptive_wallpaper_tint
        && !matches!(effective_style, WidgetThemeStyle::Black | WidgetThemeStyle::Emperor | WidgetThemeStyle::EmperorDark | WidgetThemeStyle::Tinted)
        && let Some(tint_rgb) = feed.wallpaper_tint_rgb
    {
        let tint_hsla: Hsla = solid(tint_rgb).into();
        s.inner_border = with_alpha(tint_hsla, if dark { 0.26 } else { 0.20 });
    }
    if feed.dim_mode == WidgetDimMode::Always {
        s.accent = s.muted;
    }
    s
}

pub fn mac_card_themed(id: MacWidgetId, feed: &MacWidgetFeed, width: f32, height: f32, body: AnyElement) -> AnyElement {
    let s = widget_surface(feed);
    let r = s.radius;
    let effective_style = match feed.surface_style {
        WidgetThemeStyle::FollowTheme => match feed.theme {
            ThemePref::Light => WidgetThemeStyle::Glass,
            ThemePref::Dark => WidgetThemeStyle::Glass,
            ThemePref::Black => WidgetThemeStyle::Black,
            ThemePref::Translucent => WidgetThemeStyle::Translucent,
            ThemePref::Acrylic => WidgetThemeStyle::Acrylic,
            ThemePref::Emperor => WidgetThemeStyle::Emperor,
            ThemePref::EmperorDark => WidgetThemeStyle::EmperorDark,
            ThemePref::System => WidgetThemeStyle::Glass,
        },
        other => other,
    };
    let card_bg = if feed.glass_live {
        let op = feed.opacity.clamp(0.15, 0.85);
        let c = |h: u32| Hsla::from(rgb(h));
        match effective_style {
            WidgetThemeStyle::Clear => {
                if feed.dark { with_alpha(c(0x0E121B), (op * 0.28).clamp(0.10, 0.24)) }
                else { with_alpha(c(0xFFFFFF), (op * 0.36).clamp(0.14, 0.30)) }
            }
            WidgetThemeStyle::Glass => {
                if feed.dark { with_alpha(c(0x121622), (op * 0.38).clamp(0.14, 0.32)) }
                else { with_alpha(c(0xFFFFFF), (op * 0.48).clamp(0.18, 0.38)) }
            }
            WidgetThemeStyle::LiquidGlass => {
                if feed.dark { with_alpha(c(0x0F131E), (op * 0.32).clamp(0.12, 0.26)) }
                else { with_alpha(c(0xF8FBFF), (op * 0.42).clamp(0.14, 0.34)) }
            }
            WidgetThemeStyle::Translucent => {
                if feed.dark { with_alpha(c(0x14171F), (op * 0.36).clamp(0.14, 0.30)) }
                else { with_alpha(c(0xFFFFFF), (op * 0.46).clamp(0.18, 0.36)) }
            }
            WidgetThemeStyle::Acrylic => {
                if feed.dark { with_alpha(c(0x181B24), (op * 0.56).clamp(0.24, 0.46)) }
                else { with_alpha(c(0xF6F8FC), (op * 0.68).clamp(0.30, 0.54)) }
            }
            WidgetThemeStyle::Tinted => {
                let tint = feed.wallpaper_tint_rgb.map(c).unwrap_or(s.accent);
                with_alpha(tint, if feed.dark { 0.36 } else { 0.42 })
            }
            _ => s.bg,
        }
    } else {
        s.bg
    };
    // Inside a frameless shaped HyperGlass window, HyperGlass draws the backdrop & corner
    // clip itself — omitting outer GPUI BoxShadow prevents clipped dark/boxy corners.
    let shadow = if feed.glass_live {
        Vec::new()
    } else {
        vec![BoxShadow::new(px(0.0), px(8.0), with_alpha(s.shadow_color, s.shadow_alpha)).blur_radius(px(22.0))]
    };
    div()
        .id(("mac-widget", id.index()))
        .relative()
        .w(px(width))
        .h(px(height))
        .rounded(px(r))
        .bg(card_bg)
        .when(!feed.glass_live, |d| d.border_1().border_color(s.border))
        .shadow(shadow)
        .text_color(s.fg)
        .overflow_hidden()
        // Diagonal glass sheen layer.
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(r))
                .bg(linear_gradient(
                    135.0,
                    linear_color_stop(s.sheen_top, 0.0),
                    linear_color_stop(s.sheen_bottom, 0.65),
                )),
        )
        // Delicate inner hairline frame for depth.
        .child(
            div()
                .absolute()
                .inset(px(1.0))
                .rounded(px((r - 1.0).max(4.0)))
                .border_1()
                .border_color(s.inner_border),
        )
        // Crisp top specular rim highlight.
        .child(
            div()
                .absolute()
                .top(px(0.0))
                .left(px(18.0))
                .right(px(18.0))
                .h(px(1.0))
                .bg(s.top_highlight),
        )
        .child(div().relative().size_full().child(body))
        .into_any_element()
}

pub fn render_widget(id: MacWidgetId, size: WidgetSize, feed: &MacWidgetFeed) -> AnyElement {
    let (w, h) = size.px();
    let body = match id {
        MacWidgetId::DigitalClock => render_digital_clock(feed),
        MacWidgetId::MonthCalendar => render_month_calendar(feed),
        MacWidgetId::Batteries => render_batteries(feed),
        MacWidgetId::WorldClock => render_world_clock(feed),
        MacWidgetId::ScreenTime => render_screen_time(feed),
        MacWidgetId::Weather => render_weather(feed, size),
        _ => more_widgets::render(id, size, feed),
    };
    mac_card_themed(id, feed, w, h, body)
}

// ------------------------------------------------------------------ the shared pieces: 11 px captions, 13 px names, one big number

pub(super) fn caption(s: &WidgetSurface, text: impl Into<SharedString>) -> Div {
    div().max_w_full().truncate().text_size(px(11.0)).line_height(px(14.0)).text_color(s.muted).child(text.into())
}

pub(super) fn name(text: impl Into<SharedString>) -> Div {
    div().max_w_full().truncate().text_size(px(13.0)).line_height(px(18.0)).font_weight(FontWeight::SEMIBOLD).child(text.into())
}

fn big(text: impl Into<SharedString>) -> Div {
    div().text_size(px(42.0)).line_height(px(48.0)).child(text.into())
}

fn stroke(window: &mut Window, from: Point<Pixels>, to: Point<Pixels>, width: f32, color: Hsla) {
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(from);
    path.line_to(to);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

pub(super) fn center(bounds: Bounds<Pixels>) -> (f32, f32) {
    (f32::from(bounds.origin.x + bounds.size.width / 2.0), f32::from(bounds.origin.y + bounds.size.height / 2.0))
}

/// `16:05` on a 24 hour clock, `4:05` on a 12 hour one (the AM or PM beside it is the caller's).
fn hour_minute(hour: u8, minute: u8, h24: bool) -> String {
    let h = if h24 { hour } else { (hour + 11) % 12 + 1 };
    format!("{h}:{minute:02}")
}

fn today(local: ClockTime) -> calendar::Date {
    calendar::Date::new(i32::from(local.year), local.month, local.day).unwrap_or_else(calendar::Date::first)
}

// ------------------------------------------------------------------ 1. Clock: the seconds run round the edge

fn render_digital_clock(feed: &MacWidgetFeed) -> AnyElement {
    let s = widget_surface(feed);
    let second = feed.local.second;
    let lang = super::cal_view::lang();
    let date = today(feed.local);
    let am_pm = if feed.local.hour < 12 { "AM" } else { "PM" };

    div()
        .relative()
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let (mx, my) = center(bounds);
                    let rx = f32::from(bounds.size.width) / 2.0 - 9.0;
                    let ry = f32::from(bounds.size.height) / 2.0 - 9.0;
                    for t in 0..60u8 {
                        let a = -FRAC_PI_2 + TAU * f32::from(t) / 60.0;
                        let (c, n) = (a.cos(), a.sin());
                        let k = (c.powi(4) + n.powi(4)).powf(-0.25);
                        let at = |inward: f32| point(px(mx + c * k * (rx - inward)), px(my + n * k * (ry - inward)));
                        let (color, width) = match t.cmp(&second) {
                            Ordering::Equal => (s.accent, 2.5),
                            Ordering::Less => (s.muted, 1.5),
                            Ordering::Greater => (s.faint, 1.5),
                        };
                        stroke(window, at(0.0), at(if t % 15 == 0 { 8.0 } else { 5.0 }), width, color);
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
                .child(
                    h_flex()
                        .items_baseline()
                        .gap(px(3.0))
                        .child(big(hour_minute(feed.local.hour, feed.local.minute, feed.h24)))
                        .when(!feed.h24, |d| d.child(caption(&s, am_pm))),
                )
                .child(caption(&s, calendar::day_name(date.weekday(), lang)))
                .child(caption(&s, format!("{} {}", date.day, calendar::month_name(date.month, lang)))),
        )
        .into_any_element()
}

// ------------------------------------------------------------------ 2. Calendar: the month, today marked

fn render_month_calendar(feed: &MacWidgetFeed) -> AnyElement {
    let s = widget_surface(feed);
    let lang = super::cal_view::lang();
    let today = today(feed.local);
    let weeks = calendar::month_grid(today.year, today.month, feed.first_dow, Some(today));
    // (0 Monday .. 6 Sunday: the last two are the weekend whatever day the week starts on)
    let weekdays = calendar::column_weekdays(feed.first_dow);
    let cell = |text: String, color: Hsla| {
        div().flex_1().h(px(16.0)).flex().items_center().justify_center().text_size(px(11.0)).line_height(px(14.0)).text_color(color).child(text)
    };

    v_flex()
        .size_full()
        .px(px(9.0))
        .py(px(12.0))
        .child(name(calendar::month_name(today.month, lang)).px(px(7.0)))
        .child(h_flex().w_full().mt(px(3.0)).children(weekdays.map(|wd| cell(calendar::day_short(wd, lang).to_string(), s.muted))))
        .children(weeks.iter().filter(|week| week.iter().any(|c| c.in_month)).map(|week| {
            h_flex().w_full().children(week.iter().zip(weekdays).map(|(c, wd)| {
                let text = if c.in_month { c.date.day.to_string() } else { String::new() };
                if c.today && c.in_month {
                    cell(text, s.accent_fg).rounded(px(8.0)).bg(s.accent).font_weight(FontWeight::SEMIBOLD)
                } else {
                    cell(text, if wd >= 5 { s.muted } else { s.fg })
                }
            }))
        }))
        .into_any_element()
}

// ------------------------------------------------------------------ 3. Batteries: a ring for each device

fn paint_battery_arc(window: &mut Window, (mx, my): (f32, f32), r: f32, frac: f32, color: Hsla) {
    let span = frac.clamp(0.0, 1.0);
    if span <= 0.01 {
        return;
    }
    let steps = ((span * 36.0).ceil() as usize).max(2);
    let mut path = PathBuilder::stroke(px(5.0));
    for i in 0..=steps {
        let a = -FRAC_PI_2 + TAU * span * (i as f32 / steps as f32);
        let at = point(px(mx + r * a.cos()), px(my + r * a.sin()));
        if i == 0 { path.move_to(at) } else { path.line_to(at) }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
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
    let green: Hsla = rgb(0x30D158).into();
    let amber: Hsla = rgb(0xF59E0B).into();
    let red: Hsla = rgb(0xE5484D).into();

    h_flex()
        .size_full()
        .px(px(12.0))
        .items_center()
        .justify_center()
        .when(feed.batteries.is_empty(), |d| d.child(caption(&s, t!("Pili olan aygıt yok"))))
        .children(feed.batteries.iter().take(4).map(|dev| {
            let frac = f32::from(dev.percent) / 100.0;
            let color = match (dev.charging, dev.percent) {
                (true, _) => green,
                (false, ..=10) => red,
                (false, ..=25) => amber,
                _ => s.accent,
            };
            v_flex()
                .w(px(79.0))
                .items_center()
                .child(
                    div()
                        .relative()
                        .size(px(56.0))
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    paint_battery_arc(window, center(bounds), 25.0, 1.0, s.faint);
                                    paint_battery_arc(window, center(bounds), 25.0, frac, color);
                                },
                            )
                            .size_full(),
                        )
                        .child(div().absolute().inset_0().flex().items_center().justify_center().child(Icon::new(device_icon(dev.kind)).size(px(20.0)).text_color(s.fg)))
                        .when(dev.charging, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .right(px(0.0))
                                    .bottom(px(0.0))
                                    .size(px(16.0))
                                    .rounded_full()
                                    .bg(green)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(Icon::new(L::Zap).size(px(10.0)).text_color(rgb(0x09090B))),
                            )
                        }),
                )
                .child(div().mt(px(8.0)).text_size(px(17.0)).line_height(px(22.0)).font_weight(FontWeight::SEMIBOLD).child(format!("{}%", dev.percent)))
                .child(caption(&s, short_device_label(dev)))
        }))
        .into_any_element()
}

// ------------------------------------------------------------------ 4. World clock: four dials, light by day and dark by night

/// How far a city is from here: "+4HRS" is "4h ahead".
fn offset_words(offset_label: &str) -> String {
    let behind = offset_label.starts_with('-');
    let hours = offset_label.trim_start_matches(['+', '-']).trim_end_matches("HRS");
    if hours == "0" {
        t!("Aynı saat").to_string()
    } else if behind {
        t!("{h} sa geri").replace("{h}", hours)
    } else {
        t!("{h} sa ileri").replace("{h}", hours)
    }
}

fn render_world_clock(feed: &MacWidgetFeed) -> AnyElement {
    let s = widget_surface(feed);
    h_flex()
        .size_full()
        .px(px(12.0))
        // (from the top, so that the dials line up whether or not a city has a fourth line)
        .pt(px(20.0))
        .items_start()
        .justify_center()
        .children(feed.world.iter().take(4).map(|city| {
            let hours = f32::from(city.hour % 12) + f32::from(city.minute) / 60.0;
            let minutes = f32::from(city.minute);
            let (face, hand): (Hsla, Hsla) =
                if city.is_day { (rgb(0xF2F4F7).into(), rgb(0x12161C).into()) } else { (rgb(0x23262F).into(), rgb(0xFFFFFF).into()) };
            let time = if feed.h24 {
                format!("{:02}:{:02}", city.hour, city.minute)
            } else {
                format!("{} {}", hour_minute(city.hour, city.minute, false), if city.hour < 12 { "AM" } else { "PM" })
            };
            let other_day = match city.day_label {
                "Tomorrow" => Some(t!("Yarın")),
                "Yesterday" => Some(t!("Dün")),
                _ => None,
            };

            v_flex()
                .w(px(79.0))
                .items_center()
                .child(
                    div().size(px(62.0)).rounded_full().bg(face).border_1().border_color(s.border).child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                let (mx, my) = center(bounds);
                                let r = f32::from(bounds.size.width) / 2.0;
                                let at = |turn: f32, len: f32| {
                                    let a = -FRAC_PI_2 + TAU * turn;
                                    point(px(mx + len * a.cos()), px(my + len * a.sin()))
                                };
                                for i in 0..12 {
                                    let turn = i as f32 / 12.0;
                                    let (len, alpha) = if i % 3 == 0 { (4.0, 0.8) } else { (2.0, 0.35) };
                                    stroke(window, at(turn, r - 3.0), at(turn, r - 3.0 - len), 1.4, Hsla { a: alpha, ..hand });
                                }
                                stroke(window, at(0.0, 0.0), at(hours / 12.0, r * 0.48), 3.0, hand);
                                stroke(window, at(0.0, 0.0), at(minutes / 60.0, r * 0.73), 2.0, hand);
                                window.paint_quad(fill(Bounds::new(point(px(mx - 2.0), px(my - 2.0)), size(px(4.0), px(4.0))), s.accent).corner_radii(Corners::all(px(2.0))));
                            },
                        )
                        .size_full(),
                    ),
                )
                .child(name(city.city.clone()).mt(px(8.0)))
                .child(caption(&s, time).text_color(s.fg))
                .child(caption(&s, offset_words(&city.offset_label)))
                .when_some(other_day, |d, day| d.child(caption(&s, day)))
        }))
        .into_any_element()
}

// ------------------------------------------------------------------ 5. Screen time: today's total, its hours, the top apps

fn format_mins(m: u32) -> String {
    if m >= 60 {
        format!("{}h {}m", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

fn screen_time_accent(name: &str, idx: usize) -> Hsla {
    let lower = name.to_ascii_lowercase();
    let hex = if lower.contains("code") || lower.contains("antigravity") || lower.contains("cursor") || lower.contains("trae") || lower.contains("zed") {
        0x34D399 // emerald for IDEs & dev tools
    } else if lower.contains("chrome") || lower.contains("edge") || lower.contains("firefox") || lower.contains("arc") || lower.contains("brave") {
        0x38BDF8 // sky for browsers
    } else if lower.contains("terminal") || lower.contains("powershell") || lower.contains("cmd") || lower.contains("wsl") {
        0xFBBF24 // amber for terminals
    } else if lower.contains("discord") || lower.contains("slack") || lower.contains("teams") || lower.contains("telegram") || lower.contains("whatsapp") {
        0xA78BFA // violet for comms
    } else if lower.contains("spotify") || lower.contains("music") || lower.contains("youtube") || lower.contains("vlc") {
        0xFB7185 // coral for media
    } else {
        match idx % 4 {
            0 => 0x38BDF8,
            1 => 0x34D399,
            2 => 0xA78BFA,
            _ => 0xFBBF24,
        }
    };
    rgb(hex).into()
}

fn render_screen_time(feed: &MacWidgetFeed) -> AnyElement {
    let s = widget_surface(feed);
    let st = &feed.screen_time;
    let bars = st.hourly_minutes;
    let total_m = st.total_minutes.max(1);
    let longest = st.top_apps.first().map_or(1, |a| a.minutes.max(1));
    let (peak_h, peak_m) = bars
        .iter()
        .enumerate()
        .max_by_key(|&(_, m)| *m)
        .map_or((0usize, 0u8), |(i, &m)| (i, m));
    let peak_lbl = if peak_m > 0 {
        format!("Peak {:02}:00 · {}m", peak_h, peak_m)
    } else {
        "No peak yet".into()
    };
    let goal_mins: f32 = 8.0 * 60.0;
    let goal_pct = (st.total_minutes as f32 / goal_mins).clamp(0.0, 1.0);
    let app_count = st.top_apps.len();
    let chip_bg = if feed.dark { rgba(0xFFFFFF12) } else { rgba(0x0F172A0A) };
    let chip_border = if feed.dark { rgba(0xFFFFFF1A) } else { rgba(0x0F172A12) };
    let delta_info = st.delta_vs_yesterday_pct.map(|pct| {
        if pct < 0 {
            (format!("↓ {}%", pct.unsigned_abs()), rgb(0x34D399).into())
        } else if pct > 0 {
            (format!("↑ {}%", pct), rgb(0xFB7185).into())
        } else {
            ("= 0%".to_string(), s.muted)
        }
    });
    let grid_line = if feed.dark { rgba(0xFFFFFF14) } else { rgba(0x0F172A10) };

    h_flex()
        .size_full()
        .p(px(12.0))
        .gap(px(12.0))
        .items_stretch()
        // Left glass hero + detailed 24-hour frosted bar chart
        .child(
            v_flex()
                .w(px(148.0))
                .flex_shrink_0()
                .justify_between()
                .child(
                    v_flex()
                        .gap(px(2.0))
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    h_flex()
                                        .gap(px(4.5))
                                        .items_center()
                                        .child(Icon::new(L::Clock).size(px(11.0)).text_color(s.accent))
                                        .child(caption(&s, t!("Bugünkü ekran süresi"))),
                                )
                                .when_some(delta_info, |h, (txt, col)| {
                                    h.child(
                                        div()
                                            .px(px(5.0))
                                            .py(px(1.5))
                                            .rounded_full()
                                            .bg(with_alpha(col, 0.16))
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(col)
                                            .child(txt),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(26.0))
                                .line_height(px(30.0))
                                .font_weight(FontWeight::BOLD)
                                .child(format!("{}h {}m", st.total_minutes / 60, st.total_minutes % 60)),
                        )
                        .child(
                            h_flex()
                                .gap(px(5.0))
                                .items_center()
                                .child(div().text_size(px(10.0)).text_color(s.muted).child(peak_lbl)),
                        ),
                )
                .child(
                    v_flex()
                        .gap(px(3.0))
                        .child(
                            div()
                                .w_full()
                                .h(px(42.0))
                                .child(
                                    canvas(
                                        |_, _, _| {},
                                        move |bounds, _, window, _| {
                                            let w = f32::from(bounds.size.width);
                                            let h = f32::from(bounds.size.height);
                                            // Subtle 30m and 60m horizontal guide lines
                                            for frac in [0.0_f32, 0.5_f32] {
                                                let y = bounds.origin.y + px(h * frac);
                                                window.paint_quad(fill(Bounds::new(point(bounds.origin.x, y), size(px(w), px(1.0))), grid_line));
                                            }
                                            let slot = w / 24.0;
                                            let peak_val = bars.iter().copied().max().unwrap_or(0).max(1);
                                            for (i, &mins) in bars.iter().enumerate() {
                                                let ratio = f32::from(mins.min(60)) / 60.0;
                                                let tall = (ratio * h).max(if mins > 0 { 4.0 } else { 2.0 });
                                                let at = point(bounds.origin.x + px(i as f32 * slot + 0.5), bounds.origin.y + px(h - tall));
                                                let color = if mins == 0 {
                                                    s.faint
                                                } else if mins == peak_val {
                                                    s.accent
                                                } else {
                                                    with_alpha(s.accent, 0.38 + ratio * 0.52)
                                                };
                                                window.paint_quad(fill(Bounds::new(at, size(px((slot - 2.0).max(2.0)), px(tall))), color).corner_radii(Corners::all(px(2.0))));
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
                                .children(["00", "06", "12", "18"].into_iter().map(|lbl| {
                                    div().text_size(px(9.0)).text_color(s.muted).child(lbl)
                                })),
                        ),
                ),
        )
        // Right frosted breakdown panel: top 3 apps with color dots, % share, bars & 8h focus meter (fits cleanly inside 172px)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .justify_between()
                .child(
                    v_flex()
                        .gap(px(4.5))
                        .when(st.top_apps.is_empty(), |d| {
                            d.child(
                                div()
                                    .p(px(10.0))
                                    .rounded(px(10.0))
                                    .bg(chip_bg)
                                    .border_1()
                                    .border_color(chip_border)
                                    .child(caption(&s, t!("Kullanım verisi toplanıyor"))),
                            )
                        })
                        .children(st.top_apps.iter().take(3).enumerate().map(|(idx, app)| {
                            let share = (app.minutes as f32 / longest as f32).clamp(0.08, 1.0);
                            let pct_of_day = ((app.minutes as f32 / total_m as f32) * 100.0).round() as u32;
                            let app_col = screen_time_accent(&app.name, idx);
                            v_flex()
                                .w_full()
                                .px(px(7.0))
                                .py(px(4.0))
                                .gap(px(2.5))
                                .rounded(px(8.5))
                                .bg(chip_bg)
                                .border_1()
                                .border_color(chip_border)
                                .child(
                                    h_flex()
                                        .w_full()
                                        .gap(px(5.5))
                                        .items_center()
                                        .child(div().w(px(5.5)).h(px(5.5)).rounded_full().bg(app_col).flex_shrink_0())
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(app.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(9.5))
                                                .text_color(s.muted)
                                                .child(format!("{pct_of_day}%")),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(format_mins(app.minutes)),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(3.0))
                                        .rounded_full()
                                        .bg(s.faint)
                                        .overflow_hidden()
                                        .child(div().h_full().w(relative(share)).rounded_full().bg(app_col)),
                                )
                        })),
                )
                // Compact daily 8h activity gauge footer
                .child(
                    h_flex()
                        .gap(px(8.0))
                        .items_center()
                        .child(
                            div()
                                .text_size(px(9.5))
                                .text_color(s.muted)
                                .flex_shrink_0()
                                .child(format!("{app_count} apps · {:.0}% of 8h", goal_pct * 100.0)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .h(px(3.5))
                                .rounded_full()
                                .bg(s.faint)
                                .overflow_hidden()
                                .child(div().h_full().w(relative(goal_pct)).rounded_full().bg(s.accent)),
                        ),
                ),
        )
        .into_any_element()
}

// ------------------------------------------------------------------ 6. Weather: now, the next six hours, and in the large card the rest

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

/// "3, moderate" (the World Health Organization's bands).
fn uv_words(uv: f32) -> String {
    let n = uv.round().max(0.0) as u32;
    let band = match n {
        0..=2 => t!("düşük"),
        3..=5 => t!("orta"),
        6..=7 => t!("yüksek"),
        8..=10 => t!("çok yüksek"),
        _ => t!("aşırı"),
    };
    format!("{n}, {band}")
}

fn render_weather(feed: &MacWidgetFeed, size: WidgetSize) -> AnyElement {
    let s = widget_surface(feed);
    let large = size == WidgetSize::Large;
    let city = match feed.city.trim() {
        "" => t!("Yerel hava").to_string(),
        city => city.to_string(),
    };
    let temperature = feed.obs.map_or_else(|| "--°".into(), |o| fmt_deg(o.temp_c, feed.temp_f));
    // (before the first reading there is no code: 0 would read as a clear sky)
    let condition = match feed.obs {
        Some(o) => super::weather_text::code_label(o.code).unwrap_or(""),
        None => t!("Henüz hava durumu yok"),
    };
    let range = feed.high_c.zip(feed.low_c).map(|(high, low)| t!("En yüksek {h} · En düşük {l}").replace("{h}", &fmt_deg(high, feed.temp_f)).replace("{l}", &fmt_deg(low, feed.temp_f)));
    let third = if large {
        feed.feels_like_c.map(|f| t!("Hissedilen {t}").replace("{t}", &fmt_deg(f, feed.temp_f)))
    } else {
        feed.precip_prob.filter(|&p| p > 0).map(|p| t!("Yağmur %{p}").replace("{p}", &p.to_string()))
    };

    let now = h_flex()
        .w_full()
        .items_start()
        .justify_between()
        .gap(px(12.0))
        .child(v_flex().min_w_0().child(name(city)).child(big(temperature)))
        .child(
            v_flex()
                .flex_shrink_0()
                .max_w(px(190.0))
                .items_end()
                .child(name(condition))
                .when_some(range, |d, range| d.child(caption(&s, range)))
                .when_some(third, |d, third| d.child(caption(&s, third))),
        );
    let hours = h_flex()
        .w_full()
        .when(feed.hourly.is_empty(), |d| d.justify_center().child(caption(&s, t!("Ayarlardan şehir seçin veya Konum'u açın"))))
        .children(feed.hourly.iter().take(6).map(|hour| {
            v_flex()
                .flex_1()
                .items_center()
                .child(caption(&s, hour.hour_label.clone()))
                .child(div().py(px(1.0)).child(Icon::new(wx_icon(hour.code, hour.is_day)).size(px(17.0)).text_color(s.fg)))
                .child(name(fmt_deg(hour.temp_c, feed.temp_f)))
        }));
    let fact = |label: &'static str, value: Option<String>| {
        v_flex().w(relative(0.5)).child(caption(&s, label)).child(div().text_size(px(17.0)).line_height(px(24.0)).child(value.unwrap_or_else(|| "--".into())))
    };

    v_flex()
        .size_full()
        .px(px(16.0))
        .py(px(12.0))
        .map(|d| if large { d.gap(px(12.0)) } else { d.justify_between() })
        .child(now)
        .child(hours)
        .when(large, |d| {
            d.child(
                v_flex()
                    .w_full()
                    .mt(px(12.0))
                    .pt(px(20.0))
                    .gap(px(20.0))
                    .border_t_1()
                    .border_color(s.faint)
                    .child(h_flex().w_full().child(fact(t!("Nem"), feed.humidity_pct.map(|h| format!("{h}%")))).child(fact(t!("Rüzgar"), feed.wind_kph.map(|w| format!("{w:.0} km/h")))))
                    .child(h_flex().w_full().child(fact(t!("Yağış olasılığı"), feed.precip_prob.map(|p| format!("{p}%")))).child(fact(t!("UV indeksi"), feed.uv_index.map(uv_words)))),
            )
        })
        .into_any_element()
}

/// Background-fetched widget snapshot (WinRT Bluetooth, registry time zones, disk-backed screen time).
#[derive(Clone, Default)]
pub struct BgWidgetSnapshot {
    pub batteries: Vec<rf_win::sysstatus::bt_battery::DeviceBattery>,
    pub world: Vec<rf_win::sysstatus::world_clock::WorldCityTime>,
    pub screen_time: rf_win::sysstatus::screentime::ScreenTimeSnapshot,
    pub more: MoreBg,
}

/// Selective background widget feeds so unused widgets (e.g. Batteries Bluetooth sweep, ScreenTime tracker)
/// never poll when not enabled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NeedBgFeeds {
    pub batteries: bool,
    pub world: bool,
    pub screen_time: bool,
    pub more: MoreNeed,
}

impl NeedBgFeeds {
    pub fn for_desktop(w: &crate::settings::EasyWidgetsSettings, photo: &str) -> Self {
        Self::of(|id| w.on_desktop(id), photo, w.size_of(MacWidgetId::Photo))
    }

    pub fn for_drawer(w: &crate::settings::EasyWidgetsSettings, photo: &str) -> Self {
        Self::of(|id| w.in_drawer(id), photo, w.size_of(MacWidgetId::Photo))
    }

    fn of(shown: impl Fn(MacWidgetId) -> bool, photo: &str, photo_size: WidgetSize) -> Self {
        Self {
            batteries: shown(MacWidgetId::Batteries),
            world: shown(MacWidgetId::WorldClock),
            screen_time: shown(MacWidgetId::ScreenTime),
            more: MoreNeed::of(shown, photo, photo_size),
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
    BgWidgetSnapshot { batteries, world, screen_time, more: more_widgets::read_bg(&need.more) }
}

/// Reads all heavy widget feeds off the UI thread.
#[allow(dead_code)]
pub fn read_bg_snapshot(city_idxs: [u8; 4]) -> BgWidgetSnapshot {
    read_bg_snapshot_for(city_idxs, NeedBgFeeds { batteries: true, world: true, screen_time: true, more: MoreNeed::default() })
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
        h24: rf_win::dock::clock::system_formats().time.contains('H'),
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
        surface_style: s.map(|st| st.dock_widgets.surface_style).unwrap_or_default(),
        dim_mode: s.map(|st| st.dock_widgets.dim_mode).unwrap_or_default(),
        adaptive_wallpaper_tint: s.is_none_or(|st| st.dock_widgets.adaptive_wallpaper_tint),
        wallpaper_tint_rgb: None,
        glass_live: false,
        opacity: super::host::effective_panel_opacity(cx),
        first_dow: calendar::first_day_of_week(),
        more: MoreFeed { bg: bg.more, ..MoreFeed::default() },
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
    fn the_first_six_widgets_keep_their_bits_and_every_size_fits_a_card() {
        let mut bits = 0u8;
        // (the old masks hold the first six; a later widget has no bit)
        for id in MacWidgetId::ALL.into_iter().filter(|id| id.bit() != 0) {
            assert_eq!(bits & id.bit(), 0);
            bits |= id.bit();
            for size in id.sizes() {
                let (w, h) = size.px();
                assert!(w >= 164.0 && h >= 164.0);
            }
        }
        assert_eq!(bits, 0b0011_1111);
    }
}

#[cfg(test)]
mod redraw_tests {
    use super::{MacWidgetFeed, MacWidgetId};
    use crate::settings::ThemePref;
    use rf_win::dock::clock::ClockTime;

    fn feed() -> MacWidgetFeed {
        let local = ClockTime { year: 2026, month: 1, day: 2, hour: 3, minute: 4, second: 5, millisecond: 0 };
        MacWidgetFeed {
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
            surface_style: Default::default(),
            dim_mode: Default::default(),
            adaptive_wallpaper_tint: true,
            wallpaper_tint_rgb: None,
            glass_live: false,
            opacity: 0.5,
            h24: true,
            first_dow: 0,
            more: Default::default(),
        }
    }

    /// WCAG contrast of the small text against its card, with black and with white behind a card that lets some through.
    #[test]
    fn small_text_can_be_read_in_every_theme() {
        let over = |top: gpui_kit::Rgba, under: [f32; 3]| [top.r, top.g, top.b].iter().zip(under).map(|(t, u)| t * top.a + u * (1.0 - top.a)).collect::<Vec<_>>();
        let light = |c: &[f32]| {
            let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
        };
        for theme in [ThemePref::Light, ThemePref::Dark, ThemePref::Black, ThemePref::Emperor, ThemePref::EmperorDark, ThemePref::Translucent, ThemePref::Acrylic] {
            for dark in [false, true] {
                let mut feed = feed();
                (feed.theme, feed.dark) = (theme, dark);
                let s = super::widget_surface(&feed);
                for behind in [0.0f32, 1.0] {
                    let card = over(s.bg.into(), [behind; 3]);
                    let text = over(s.muted.into(), [card[0], card[1], card[2]]);
                    let (a, b) = (light(&text), light(&card));
                    let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(contrast >= 4.5, "{theme:?} dark={dark} behind={behind}: {contrast:.2}");
                }
            }
        }
    }

    #[test]
    fn a_city_is_said_to_be_ahead_or_behind() {
        crate::i18n::set(crate::i18n::Lang::En);
        assert_eq!(super::offset_words("+4HRS"), "4h ahead");
        assert_eq!(super::offset_words("-5HRS"), "5h behind");
        assert_eq!(super::offset_words("+5:30"), "5:30h ahead");
        assert_eq!(super::offset_words("+0HRS"), "Same time");
    }

    #[test]
    fn a_widget_is_drawn_again_only_for_its_own_data() {
        let old = feed();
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

#[cfg(test)]
mod hour_tests {
    use super::hour_minute;

    #[test]
    fn the_time_is_written_as_the_users_clock_runs() {
        assert_eq!(hour_minute(0, 5, false), "12:05");
        assert_eq!(hour_minute(12, 0, false), "12:00");
        assert_eq!(hour_minute(16, 7, false), "4:07");
        assert_eq!(hour_minute(16, 7, true), "16:07");
    }
}
