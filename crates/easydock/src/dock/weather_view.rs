//! EasyWeather Forecast Popover (`weather_view.rs`): floating HyperGlass card triggered from
//! EasyBar's weather chip showing current conditions, metrics, hourly strip, and daily forecast.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::*;
use rf_win::dock::layout::Rect;

use super::backdrop::IslandGlass;
use super::host::{self, Kind, MonId};
use super::popup_win;
use crate::glass_watch::{self, PopupGlass};

const CARD_W: f32 = 316.0;
const CARD_H: f32 = 348.0;

struct WeatherHost {
    handle: WindowHandle<WeatherView>,
    shown: bool,
}

impl Global for WeatherHost {}

struct WeatherView {
    hwnd: isize,
    island: Rc<RefCell<IslandGlass>>,
    popup: Option<PopupGlass>,
    dark: bool,
    /// Draws again when a new reading arrives while it is open.
    watch: Option<Subscription>,
}

impl WeatherView {
    fn new(hwnd: isize, island: Rc<RefCell<IslandGlass>>) -> Self {
        Self { hwnd, island, popup: None, dark: true, watch: None }
    }

    fn open(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.dark = dark;
        if self.hwnd != 0 {
            self.popup = Some(PopupGlass::start(self.hwnd, dark));
        }
        self.watch = Some(cx.observe_global::<super::weather_state::WeatherState>(|_, cx| cx.notify()));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.popup = None;
        self.watch = None;
        cx.notify();
    }
}

fn weather_icon(code: u8, is_day: bool) -> L {
    match super::plan::weather_picture(code, is_day) {
        super::plan::WeatherPicture::Sun => L::Sun,
        super::plan::WeatherPicture::Moon => L::Moon,
        super::plan::WeatherPicture::CloudSun => L::CloudSun,
        super::plan::WeatherPicture::CloudMoon => L::CloudMoon,
        super::plan::WeatherPicture::Cloud => L::Cloud,
        super::plan::WeatherPicture::Fog => L::CloudFog,
        super::plan::WeatherPicture::Drizzle => L::CloudDrizzle,
        super::plan::WeatherPicture::Rain => L::CloudRain,
        super::plan::WeatherPicture::Snow => L::CloudSnow,
        super::plan::WeatherPicture::Thunder => L::CloudLightning,
        super::plan::WeatherPicture::Hail => L::CloudHail,
    }
}

/// "Updated 5 min ago", for the pop-up's last line.
fn updated_text(secs: u64) -> String {
    match secs {
        0..60 => "Updated just now".to_string(),
        60..3600 => format!("Updated {} min ago", secs / 60),
        _ => format!("Updated {} h ago", secs / 3600),
    }
}

fn fmt_temp(c: f32, temp_f: bool) -> String {
    let v = if temp_f { c * 9.0 / 5.0 + 32.0 } else { c };
    format!("{v:.0}°")
}

impl Render for WeatherView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_pref = host::effective_panel_theme(cx);
        let (emperor, emp_dark) = host::effective_panel_emperor(cx);
        let (raw_pal, _) = host::frame_palette_raw(&self.island, window);
        let pal = match theme_pref {
            crate::settings::ThemePref::Light | crate::settings::ThemePref::Emperor => super::look::Palette { mix: 1.0 },
            crate::settings::ThemePref::Dark | crate::settings::ThemePref::Black | crate::settings::ThemePref::EmperorDark => super::look::Palette { mix: 0.0 },
            _ => if emperor {
                super::look::Palette { mix: if emp_dark { 0.0 } else { 1.0 } }
            } else {
                raw_pal
            },
        };
        let dark = match theme_pref {
            crate::settings::ThemePref::Light | crate::settings::ThemePref::Emperor => false,
            crate::settings::ThemePref::Dark | crate::settings::ThemePref::Black | crate::settings::ThemePref::EmperorDark => true,
            _ => if emperor { emp_dark } else { pal.mix < 0.5 },
        };
        let fallback = self.popup.as_ref().is_none_or(|g| g.fallback());
        let fill: Hsla = match theme_pref {
            crate::settings::ThemePref::Black => rgb(0x000000).into(),
            crate::settings::ThemePref::Emperor => rgb(0xFFFFFF).into(),
            crate::settings::ThemePref::EmperorDark => rgb(0x09090B).into(),
            _ => glass_watch::dock_panel_fill(dark, fallback),
        };
        let gold: Hsla = rgb(super::look::EMPEROR_GOLD).into();
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let sep = if emperor { Hsla { a: 0.45, ..gold } } else { pal.separator().hsla() };
        let pill_bg: Hsla = if dark { rgba(0xFFFFFF12).into() } else { rgba(0x00000009).into() };
        let btn_bg: Hsla = if dark { rgba(0xFFFFFF18).into() } else { rgba(0x0000000E).into() };
        let btn_hover: Hsla = if dark { rgba(0xFFFFFF2C).into() } else { rgba(0x00000018).into() };
        let accent: Hsla = if emperor { gold } else { rgb(0x38BDF8).into() };

        let temp_f = cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.temp_unit_fahrenheit);
        let wstate = cx.try_global::<super::weather_state::WeatherState>();
        let obs = wstate.and_then(|w| w.observation);
        let ext = wstate.and_then(|w| w.extended.clone());
        let city = wstate
            .map(|w| w.city.clone())
            .filter(|c| !c.trim().is_empty())
            .unwrap_or_else(|| "Current Location".to_string());

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap(px(6.0))
                    .items_center()
                    .child(Icon::new(L::MapPin).size(px(13.0)).text_color(accent))
                    .child(div().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).text_color(text).child(city)),
            )
            .child(
                div()
                    .id("weather-pop-close")
                    .w(px(22.0))
                    .h(px(22.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(btn_hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                        // (after the click: a window cannot be hidden from inside its own event)
                        cx.defer(dismiss);
                    })
                    .child(Icon::new(L::X).size(px(12.0)).text_color(secondary)),
            );

        let hero = if let Some(o) = obs {
            let hl = ext.as_ref().and_then(|e| {
                let (h, l) = (e.high_c?, e.low_c?);
                Some(format!("H {}  ·  L {}", fmt_temp(h, temp_f), fmt_temp(l, temp_f)))
            });
            h_flex()
                .w_full()
                .py(px(6.0))
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .gap(px(10.0))
                        .items_center()
                        .child(Icon::new(weather_icon(o.code, o.is_day)).size(px(36.0)).text_color(accent))
                        .child(div().text_size(px(34.0)).font_weight(FontWeight::BOLD).text_color(text).child(format!("{}{}", fmt_temp(o.temp_c, temp_f), if temp_f { "F" } else { "C" })))
                        .children(super::weather_text::code_label(o.code).map(|c| div().max_w(px(90.0)).text_size(px(12.0)).text_color(text).child(c))),
                )
                .child(
                    v_flex()
                        .items_end()
                        .gap(px(2.0))
                        .children(ext.as_ref().and_then(|e| e.feels_like_c).map(|fl| {
                            div().text_size(px(11.0)).text_color(secondary).child(format!("Feels like {}", fmt_temp(fl, temp_f)))
                        }))
                        .children(hl.map(|s| div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(text).child(s))),
                )
                .into_any_element()
        } else {
            div()
                .py(px(24.0))
                .w_full()
                .text_center()
                .text_size(px(12.0))
                .text_color(secondary)
                .child("No weather data yet — configure a city or enable location.")
                .into_any_element()
        };

        let metrics = ext.as_ref().map(|e| {
            let mut items: Vec<(String, String)> = Vec::new();
            if let Some(h) = e.humidity_pct {
                items.push(("Humidity".into(), format!("{h}%")));
            }
            if let Some(w) = e.wind_kph {
                // (miles with Fahrenheit, as the places that use it measure)
                let wind = if temp_f { format!("{:.0} mph", w * 0.621_371) } else { format!("{w:.0} km/h") };
                items.push(("Wind".into(), wind));
            }
            if let Some(p) = e.precip_prob {
                items.push(("Rain".into(), format!("{p}%")));
            }
            if let Some(uv) = e.uv_index {
                items.push(("UV".into(), format!("{uv:.0}")));
            }
            h_flex().w_full().gap(px(6.0)).children(items.into_iter().take(4).map(|(k, v)| {
                v_flex()
                    .flex_1()
                    .py(px(6.0))
                    .px(px(6.0))
                    .rounded(px(8.0))
                    .bg(pill_bg)
                    .items_center()
                    .gap(px(1.0))
                    .child(div().text_size(px(11.0)).text_color(secondary).child(k))
                    .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(text).child(v))
            }))
        });

        let hourly = ext.as_ref().filter(|e| !e.hourly.is_empty()).map(|e| {
            h_flex()
                .w_full()
                .pt(px(6.0))
                .border_t_1()
                .border_color(sep)
                .gap(px(4.0))
                .justify_between()
                .children(e.hourly.iter().take(6).map(|h| {
                    v_flex()
                        .flex_1()
                        .py(px(4.0))
                        .items_center()
                        .gap(px(3.0))
                        .child(div().text_size(px(11.0)).text_color(secondary).child(h.hour_label.clone()))
                        .child(Icon::new(weather_icon(h.code, h.is_day)).size(px(14.0)).text_color(accent))
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(text).child(fmt_temp(h.temp_c, temp_f)))
                }))
        });

        let daily = ext.as_ref().filter(|e| !e.daily.is_empty()).map(|e| {
            v_flex()
                .w_full()
                .pt(px(6.0))
                .border_t_1()
                .border_color(sep)
                .gap(px(4.0))
                .children(e.daily.iter().take(4).map(|d| {
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(div().w(px(56.0)).text_size(px(11.0)).text_color(text).child(d.day_label.clone()))
                        .child(Icon::new(weather_icon(d.code, true)).size(px(13.0)).text_color(accent))
                        .child(
                            h_flex()
                                .gap(px(8.0))
                                .child(div().text_size(px(11.0)).text_color(secondary).child(fmt_temp(d.min_c, temp_f)))
                                .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(text).child(fmt_temp(d.max_c, temp_f))),
                        )
                }))
        });

        let footer = h_flex()
            .w_full()
            .pt(px(6.0))
            .border_t_1()
            .border_color(sep)
            .justify_between()
            .items_center()
            .child(div().text_size(px(11.0)).text_color(secondary).child(match wstate.and_then(|w| w.updated_at) {
                Some(at) => format!("Open-Meteo  ·  {}", updated_text(at.elapsed().as_secs())),
                None => "Open-Meteo".to_string(),
            }))
            .child(
                div()
                    .id("weather-pop-settings")
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(px(6.0))
                    .bg(btn_bg)
                    .text_size(px(11.0))
                    .text_color(text)
                    .cursor_pointer()
                    .hover(move |s| s.bg(btn_hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                        cx.defer(dismiss);
                        super::actions::open_dock_settings_app(cx);
                    })
                    .child("Weather Settings"),
            );

        v_flex()
            .id("weather-popover-card")
            .w(px(CARD_W))
            .h(px(CARD_H))
            .p(px(14.0))
            .gap(px(8.0))
            .rounded(crate::theme::RADIUS)
            .bg(fill)
            .border_1()
            .border_color(if emperor { gold } else { sep })
            .text_color(text)
            .child(header)
            .child(hero)
            .children(metrics)
            .children(hourly)
            .children(daily)
            .child(div().flex_1())
            .child(footer)
            .into_any_element()
    }
}

/// Unused for a while (`popup_win`): the window goes until the next click.
fn free(_: isize, cx: &mut App) {
    if cx.try_global::<WeatherHost>().is_some_and(|s| !s.shown) {
        let s = cx.remove_global::<WeatherHost>();
        let _ = s.handle.update(cx, |_, window, _| window.remove_window());
    }
}

pub fn toggle(mon: MonId, cx: &mut App) {
    if cx.try_global::<WeatherHost>().is_some_and(|s| s.shown) {
        dismiss(cx);
        return;
    }
    let Some(near) = host::visible_glass_rect_on(mon, Kind::Right, cx) else { return };
    let Some((scale, work)) = host::work_on(mon, cx) else { return };
    let dark = host::is_dark(cx);
    let edge = host::dock_edge(cx);
    let cw = (CARD_W * scale).round() as i32;
    let ch = (CARD_H * scale).round() as i32;
    let gap = (8.0 * scale).round() as i32;
    let left = (near.right - cw).clamp(work.left + gap, (work.right - gap - cw).max(work.left));
    let top = match edge {
        rf_win::dock::layout::DockEdge::Top => (near.bottom + gap).min((work.bottom - gap - ch).max(work.top)),
        _ => (near.top - gap - ch).clamp(work.top + gap, (work.bottom - gap - ch).max(work.top)),
    };
    let r = Rect::from_xywh(left, top, cw.max(1), ch.max(1));

    if !cx.has_global::<WeatherHost>() {
        let Some(island) = host::island_glass(Kind::Right, cx) else { return };
        let Some(handle) = popup_win::open_hidden(
            (CARD_W, CARD_H),
            cx.primary_display().map(|d| d.id()),
            r,
            scale,
            dismiss,
            free,
            move |window, _| WeatherView::new(crate::look::window::hwnd_of(window), island),
            cx,
        ) else {
            return;
        };
        cx.set_global(WeatherHost { handle, shown: false });
    }
    let handle = cx.global::<WeatherHost>().handle;
    let _ = handle.update(cx, |v, _, cx| v.open(dark, cx));
    cx.global_mut::<WeatherHost>().shown = true;
    super::weather_state::refresh_extended(cx);
    cx.refresh_windows();
    let hwnd = handle.update(cx, |_, window, _| crate::look::window::hwnd_of(window)).unwrap_or(0);
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            let _ = rf_win::dock::island::place(hwnd, r);
            rf_win::dock::island::set_visible(hwnd, true);
        });
    }
}

pub fn dismiss(cx: &mut App) {
    if !cx.try_global::<WeatherHost>().is_some_and(|s| s.shown) {
        return;
    }
    let handle = cx.global::<WeatherHost>().handle;
    let _ = handle.update(cx, |v, _, cx| v.close(cx));
    cx.global_mut::<WeatherHost>().shown = false;
    cx.refresh_windows();
    let hwnd = handle.update(cx, |_, window, _| crate::look::window::hwnd_of(window)).unwrap_or(0);
    if hwnd != 0 {
        host::on_message_loop(cx, move || rf_win::dock::island::set_visible(hwnd, false));
    }
}

#[cfg(test)]
mod tests {
    use super::updated_text;

    #[test]
    fn the_age_of_the_reading_is_said_in_minutes_then_hours() {
        assert_eq!(updated_text(5), "Updated just now");
        assert_eq!(updated_text(61), "Updated 1 min ago");
        assert_eq!(updated_text(7_300), "Updated 2 h ago");
    }
}
