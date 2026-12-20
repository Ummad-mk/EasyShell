//! Desktop EasyWidgets: always-on-desktop animated Clock (4 styles: 2 analog, 2 digital) and
//! animated Weather widgets sitting right above the wallpaper layer and below all normal windows.
//! Draggable with persistent coordinates and themed for Emperor, Emperor Dark, Dark, Light, and Glass.

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::clock;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;
use rf_win::dock::panel as geo;

use super::host;
use super::plan::{self, WeatherPicture};
use crate::settings::EasyClockStyle;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WidgetKind {
    Clock,
    Weather,
}

struct WidgetSlot {
    kind: WidgetKind,
    handle: WindowHandle<WidgetView>,
    hwnd: isize,
    size: (f32, f32),
}

struct WidgetsHost {
    slots: Vec<WidgetSlot>,
    restack_task: Option<Task<()>>,
}
impl Global for WidgetsHost {}

fn clock_size(style: EasyClockStyle) -> (f32, f32) {
    match style {
        EasyClockStyle::AnalogClassic | EasyClockStyle::AnalogModern => (208.0, 208.0),
        EasyClockStyle::DigitalBold | EasyClockStyle::DigitalFlip => (256.0, 138.0),
    }
}

const WEATHER_SIZE: (f32, f32) = (264.0, 156.0);

pub fn window_ids(cx: &App) -> Vec<WindowId> {
    cx.try_global::<WidgetsHost>()
        .map(|h| h.slots.iter().map(|s| s.handle.window_id()).collect())
        .unwrap_or_default()
}

pub(super) fn on_settings(cx: &mut App) {
    sync(cx);
}

pub(super) fn refresh(cx: &mut App) {
    sync(cx);
}

pub(super) fn stop(cx: &mut App) {
    if !cx.has_global::<WidgetsHost>() {
        return;
    }
    let host = cx.remove_global::<WidgetsHost>();
    for s in host.slots {
        let _ = s.handle.update(cx, |_, window, _| window.remove_window());
    }
}

fn sync(cx: &mut App) {
    let cfg = cx
        .try_global::<crate::settings::Settings>()
        .map(|s| s.dock_widgets)
        .unwrap_or_default();

    let mut wanted: Vec<(WidgetKind, (f32, f32), i32, i32)> = Vec::new();
    if cfg.clock_enabled {
        wanted.push((WidgetKind::Clock, clock_size(cfg.clock_style), cfg.clock_x, cfg.clock_y));
    }
    if cfg.weather_enabled {
        wanted.push((WidgetKind::Weather, WEATHER_SIZE, cfg.weather_x, cfg.weather_y));
    }

    if wanted.is_empty() {
        stop(cx);
        return;
    }

    if !cx.has_global::<WidgetsHost>() {
        cx.set_global(WidgetsHost { slots: Vec::new(), restack_task: None });
    }

    // Remove disabled slots
    let mut removed = Vec::new();
    cx.update_global::<WidgetsHost, _>(|h, _| {
        h.slots.retain(|s| {
            let keep = wanted.iter().any(|(k, _, _, _)| *k == s.kind);
            if !keep {
                removed.push(s.handle);
            }
            keep
        });
    });
    for h in removed {
        let _ = h.update(cx, |_, window, _| window.remove_window());
    }

    let Some((scale, work)) = host::home_work(cx) else { return };
    let display = cx.primary_display().map(|d| d.id());

    for (kind, sz, wx, wy) in wanted {
        let exists = cx.global::<WidgetsHost>().slots.iter().position(|s| s.kind == kind);
        let w_px = (sz.0 * scale).round() as i32;
        let h_px = (sz.1 * scale).round() as i32;
        let px_x = (work.left + (wx as f32 * scale).round() as i32).clamp(work.left, (work.right - w_px).max(work.left));
        let px_y = (work.top + (wy as f32 * scale).round() as i32).clamp(work.top, (work.bottom - h_px).max(work.top));
        let rect = Rect::from_xywh(px_x, px_y, w_px.max(1), h_px.max(1));

        match exists {
            Some(idx) => {
                let slot_hwnd = cx.global::<WidgetsHost>().slots[idx].hwnd;
                let slot_handle = cx.global::<WidgetsHost>().slots[idx].handle;
                let size_changed = cx.global::<WidgetsHost>().slots[idx].size != sz;
                if size_changed {
                    cx.update_global::<WidgetsHost, _>(|h, _| h.slots[idx].size = sz);
                }
                let _ = slot_handle.update(cx, |v, _, cx| {
                    v.size = sz;
                    cx.notify();
                });
                if size_changed && slot_hwnd != 0 {
                    host::on_message_loop(cx, move || {
                        island::place_desktop(slot_hwnd, rect);
                    });
                }
            }
            None => {
                let (lx, ly, lw, lh) = plan::logical(rect, scale);
                let opts = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(lx), px(ly)), size(px(lw), px(lh))))),
                    window_min_size: Some(size(px(1.0), px(1.0))),
                    display_id: display,
                    titlebar: None,
                    focus: false,
                    show: true,
                    kind: WindowKind::PopUp,
                    is_movable: false,
                    is_resizable: false,
                    is_minimizable: false,
                    window_background: WindowBackgroundAppearance::Transparent,
                    ..Default::default()
                };
                if let Ok(handle) = cx.open_window(opts, move |window, cx| {
                    window.on_window_should_close(cx, |_, _| false);
                    let hwnd = crate::look::window::hwnd_of(window);
                    cx.new(|cx| {
                        cx.observe_global::<super::weather_state::WeatherState>(|_, cx| cx.notify()).detach();
                        WidgetView::new(kind, hwnd, sz)
                    })
                }) {
                    let hwnd = handle.update(cx, |v, _, _| v.hwnd).unwrap_or(0);
                    if hwnd != 0 {
                        host::on_message_loop(cx, move || {
                            let _ = island::make_desktop_widget(hwnd);
                            island::place_desktop(hwnd, rect);
                        });
                    }
                    cx.update_global::<WidgetsHost, _>(|h, _| {
                        h.slots.push(WidgetSlot { kind, handle, hwnd, size: sz });
                    });
                }
            }
        }
    }

    // Periodic gentle desktop-layer z-order keepalive (handles Win+D / Progman raise).
    let needs_watch = cx.global::<WidgetsHost>().restack_task.is_none();
    if needs_watch {
        let task = cx.spawn(async move |cx| loop {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let hwnds: Vec<isize> = cx.update(|cx| {
                cx.try_global::<WidgetsHost>()
                    .map(|h| h.slots.iter().map(|s| s.hwnd).filter(|&w| w != 0).collect())
                    .unwrap_or_default()
            });
            if hwnds.is_empty() {
                break;
            }
            cx.update(|cx| {
                host::on_message_loop(cx, move || {
                    for hwnd in hwnds {
                        island::restack_desktop(hwnd);
                    }
                });
            });
        });
        cx.update_global::<WidgetsHost, _>(|h, _| h.restack_task = Some(task));
    }
}

struct DragState {
    start_cursor: (i32, i32),
    start_win_xy: (i32, i32),
}

struct WidgetView {
    kind: WidgetKind,
    hwnd: isize,
    size: (f32, f32),
    t0: Instant,
    drag: Option<DragState>,
}

impl WidgetView {
    fn new(kind: WidgetKind, hwnd: isize, size: (f32, f32)) -> Self {
        Self { kind, hwnd, size, t0: Instant::now(), drag: None }
    }

    fn begin_drag(&mut self, cx: &mut Context<Self>) {
        let Some(c0) = geo::cursor() else { return };
        let Some((scale, work)) = host::home_work(cx) else { return };
        let cfg = cx.try_global::<crate::settings::Settings>().map(|s| s.dock_widgets).unwrap_or_default();
        let (wx, wy) = match self.kind {
            WidgetKind::Clock => (cfg.clock_x, cfg.clock_y),
            WidgetKind::Weather => (cfg.weather_x, cfg.weather_y),
        };
        let sx = work.left + (wx as f32 * scale).round() as i32;
        let sy = work.top + (wy as f32 * scale).round() as i32;
        self.drag = Some(DragState { start_cursor: c0, start_win_xy: (sx, sy) });
        let hwnd = self.hwnd;
        let sz = self.size;
        let kind = self.kind;
        cx.spawn(async move |this, cx| {
            let mut last_xy = (wx, wy);
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let down = geo::any_button_down();
                let cursor = geo::cursor();
                let cont = cx.update(|cx| {
                    let Some((sc, wk)) = host::home_work(cx) else { return false };
                    let Some((cx0, cy0, sx0, sy0)) = this
                        .update(cx, |v, _| v.drag.as_ref().map(|d| (d.start_cursor.0, d.start_cursor.1, d.start_win_xy.0, d.start_win_xy.1)))
                        .ok()
                        .flatten()
                    else {
                        return false;
                    };
                    if !down {
                        let _ = this.update(cx, |v, _| v.drag = None);
                        let (lx, ly) = last_xy;
                        crate::settings::update(cx, |st| match kind {
                            WidgetKind::Clock => {
                                st.dock_widgets.clock_x = lx;
                                st.dock_widgets.clock_y = ly;
                            }
                            WidgetKind::Weather => {
                                st.dock_widgets.weather_x = lx;
                                st.dock_widgets.weather_y = ly;
                            }
                        });
                        return false;
                    }
                    if let Some((mx, my)) = cursor {
                        let w_px = (sz.0 * sc).round() as i32;
                        let h_px = (sz.1 * sc).round() as i32;
                        let nx = (sx0 + (mx - cx0)).clamp(wk.left, (wk.right - w_px).max(wk.left));
                        let ny = (sy0 + (my - cy0)).clamp(wk.top, (wk.bottom - h_px).max(wk.top));
                        last_xy = (((nx - wk.left) as f32 / sc).round() as i32, ((ny - wk.top) as f32 / sc).round() as i32);
                        let r = Rect::from_xywh(nx, ny, w_px.max(1), h_px.max(1));
                        host::on_message_loop(cx, move || {
                            island::place_desktop(hwnd, r);
                        });
                    }
                    true
                });
                if !cont {
                    break;
                }
            }
        })
        .detach();
    }
}

fn widget_surface(cfg_theme: crate::settings::ThemePref, emp_dark: bool, emperor: bool) -> (Hsla, Hsla, Hsla, Hsla, Hsla) {
    let dark = match cfg_theme {
        crate::settings::ThemePref::Light | crate::settings::ThemePref::Emperor => false,
        crate::settings::ThemePref::Dark | crate::settings::ThemePref::Black | crate::settings::ThemePref::EmperorDark => true,
        _ => rf_win::accent::system_is_dark(),
    };
    if emperor {
        let gold: Hsla = rgb(super::look::EMPEROR_GOLD).into();
        if emp_dark {
            (rgb(0x09090B).into(), gold, rgb(0xFFFFFF).into(), rgba(0xFFFFFFA0).into(), gold)
        } else {
            (rgb(0xFFFFFF).into(), gold, rgb(0x18181B).into(), rgba(0x18181BA0).into(), gold)
        }
    } else if dark {
        (rgba(0x16171CE0).into(), rgba(0xFFFFFF22).into(), rgb(0xFFFFFF).into(), rgba(0xFFFFFFA8).into(), rgb(0x60A5FA).into())
    } else {
        (rgba(0xF8FAFCDE).into(), rgba(0x0F172A1E).into(), rgb(0x0F172A).into(), rgba(0x0F172A99).into(), rgb(0x2563EB).into())
    }
}

fn clock_hand(cx_px: f32, cy_px: f32, angle_rad: f32, len: f32, back: f32, thickness: f32, color: Hsla, window: &mut Window) {
    let (dx, dy) = (angle_rad.sin(), -angle_rad.cos());
    let p0 = point(px(cx_px - dx * back), px(cy_px - dy * back));
    let p1 = point(px(cx_px + dx * len), px(cy_px + dy * len));
    let mut b = PathBuilder::stroke(px(thickness));
    b.move_to(p0);
    b.line_to(p1);
    if let Ok(path) = b.build() {
        window.paint_path(path, color);
    }
}

impl Render for WidgetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.request_animation_frame();
        let s = cx.try_global::<crate::settings::Settings>();
        let cfg = s.map(|st| st.dock_widgets).unwrap_or_default();
        let theme_pref = s.map(|st| st.dock_theme).unwrap_or_default();
        let temp_f = s.is_some_and(|st| st.temp_unit_fahrenheit);
        let emperor = matches!(theme_pref, crate::settings::ThemePref::Emperor | crate::settings::ThemePref::EmperorDark);
        let emp_dark = theme_pref == crate::settings::ThemePref::EmperorDark;
        let (bg, border, fg, muted, accent) = widget_surface(theme_pref, emp_dark, emperor);
        let elapsed_s = self.t0.elapsed().as_secs_f32();
        let lt = clock::local_time();

        let body: AnyElement = match self.kind {
            WidgetKind::Clock => match cfg.clock_style {
                EasyClockStyle::AnalogClassic | EasyClockStyle::AnalogModern => {
                    let classic = cfg.clock_style == EasyClockStyle::AnalogClassic;
                    let sec_f = f32::from(lt.second) + f32::from(lt.millisecond) / 1000.0;
                    let min_f = f32::from(lt.minute) + sec_f / 60.0;
                    let hr_f = f32::from(lt.hour % 12) + min_f / 60.0;
                    let h_ang = (hr_f / 12.0) * TAU;
                    let m_ang = (min_f / 60.0) * TAU;
                    let s_ang = (sec_f / 60.0) * TAU;
                    let day_num = lt.day;
                    let dial = canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let c_x = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                            let c_y = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                            let r = (f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5) - 10.0;
                            // Outer subtle dial ring
                            let mut ring = PathBuilder::stroke(px(if classic { 1.4 } else { 2.0 }));
                            for i in 0..=64 {
                                let a = (i as f32 / 64.0) * TAU;
                                let pt = point(px(c_x + a.cos() * r), px(c_y + a.sin() * r));
                                if i == 0 { ring.move_to(pt); } else { ring.line_to(pt); }
                            }
                            if let Ok(p) = ring.build() {
                                window.paint_path(p, Hsla { a: 0.25, ..fg });
                            }
                            // Tick marks
                            let ticks = if classic { 60 } else { 12 };
                            for i in 0..ticks {
                                let a = (i as f32 / ticks as f32) * TAU;
                                let major = if classic { i % 5 == 0 } else { i % 3 == 0 };
                                let inner = r - if major { 10.0 } else { 4.5 };
                                let mut tick = PathBuilder::stroke(px(if major { 2.2 } else { 1.0 }));
                                tick.move_to(point(px(c_x + a.sin() * inner), px(c_y - a.cos() * inner)));
                                tick.line_to(point(px(c_x + a.sin() * (r - 1.5)), px(c_y - a.cos() * (r - 1.5))));
                                if let Ok(p) = tick.build() {
                                    window.paint_path(p, if major { fg } else { muted });
                                }
                            }
                            clock_hand(c_x, c_y, h_ang, r * 0.50, 8.0, if classic { 4.0 } else { 4.6 }, fg, window);
                            clock_hand(c_x, c_y, m_ang, r * 0.74, 10.0, if classic { 2.8 } else { 3.2 }, fg, window);
                            clock_hand(c_x, c_y, s_ang, r * 0.84, 14.0, 1.5, accent, window);
                        },
                    )
                    .size_full();
                    div()
                        .size_full()
                        .relative()
                        .rounded_full()
                        .bg(bg)
                        .border_1()
                        .border_color(border)
                        .child(dial)
                        .child(
                            div()
                                .absolute()
                                .bottom(px(30.0))
                                .left(px(82.0))
                                .w(px(44.0))
                                .h(px(18.0))
                                .rounded(px(6.0))
                                .bg(Hsla { a: 0.14, ..fg })
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(10.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child(format!("{day_num}")),
                        )
                        .child(
                            div()
                                .absolute()
                                .top(px(100.0))
                                .left(px(100.0))
                                .size(px(8.0))
                                .rounded_full()
                                .bg(accent),
                        )
                        .into_any_element()
                }
                EasyClockStyle::DigitalBold => {
                    let h12 = match lt.hour % 12 { 0 => 12, x => x };
                    let ampm = if lt.hour < 12 { "AM" } else { "PM" };
                    let colon_a = if lt.millisecond < 500 { 1.0 } else { 0.35 };
                    let sec_frac = (f32::from(lt.second) + f32::from(lt.millisecond) / 1000.0) / 60.0;
                    let date = rf_win::dock::clock::long_date().unwrap_or_default();
                    v_flex()
                        .size_full()
                        .rounded(px(22.0))
                        .bg(bg)
                        .border_1()
                        .border_color(border)
                        .p(px(16.0))
                        .justify_between()
                        .child(
                            h_flex()
                                .items_baseline()
                                .justify_between()
                                .child(
                                    h_flex()
                                        .items_baseline()
                                        .text_size(px(44.0))
                                        .line_height(px(48.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(fg)
                                        .child(format!("{h12:02}"))
                                        .child(div().opacity(colon_a).text_color(accent).child(":"))
                                        .child(format!("{:02}", lt.minute)),
                                )
                                .child(
                                    v_flex()
                                        .items_end()
                                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(accent).child(ampm))
                                        .child(div().text_size(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(muted).child(format!("{:02}", lt.second))),
                                ),
                        )
                        .child(div().w_full().h(px(3.0)).rounded_full().bg(Hsla { a: 0.14, ..fg }).child(div().h_full().w(relative(sec_frac)).rounded_full().bg(accent)))
                        .child(div().text_size(px(11.5)).text_color(muted).truncate().child(date))
                        .into_any_element()
                }
                EasyClockStyle::DigitalFlip => {
                    let h12 = match lt.hour % 12 { 0 => 12, x => x };
                    let ampm = if lt.hour < 12 { "AM" } else { "PM" };
                    let card_bg = Hsla { a: 0.12, ..fg };
                    let date = rf_win::dock::clock::long_date().unwrap_or_default();
                    let flip_box = |val: String, badge: Option<&'static str>| {
                        div()
                            .relative()
                            .flex_1()
                            .h(px(74.0))
                            .rounded(px(14.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(Hsla { a: 0.16, ..border })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().text_size(px(40.0)).font_weight(FontWeight::BOLD).text_color(fg).child(val))
                            .child(div().absolute().left(px(0.0)).right(px(0.0)).top(px(36.5)).h(px(1.5)).bg(bg))
                            .when_some(badge, |d, b| {
                                d.child(div().absolute().top(px(6.0)).left(px(8.0)).text_size(px(9.5)).font_weight(FontWeight::BOLD).text_color(accent).child(b))
                            })
                    };
                    v_flex()
                        .size_full()
                        .rounded(px(22.0))
                        .bg(bg)
                        .border_1()
                        .border_color(border)
                        .p(px(14.0))
                        .justify_between()
                        .child(
                            h_flex()
                                .gap(px(10.0))
                                .child(flip_box(format!("{h12:02}"), Some(ampm)))
                                .child(flip_box(format!("{:02}", lt.minute), None)),
                        )
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .child(div().text_size(px(11.0)).text_color(muted).truncate().child(date))
                                .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(accent).child(format!("{:02}s", lt.second))),
                        )
                        .into_any_element()
                }
            },
            WidgetKind::Weather => {
                let obs = super::weather_state::current(cx);
                let city = s.map(|st| st.dock_weather_city.trim().to_string()).unwrap_or_default();
                let pic = obs.map_or(WeatherPicture::Sun, |o| plan::weather_picture(o.code, o.is_day));
                let cond = obs.map_or_else(
                    || String::from("Set city or Location in Hub"),
                    |o| super::weather_text::code_label(o.code).unwrap_or("Clear").to_string(),
                );
                let temp_str = obs.map_or_else(|| String::from("--°"), |o| {
                    let t = if temp_f { o.temp_c * 9.0 / 5.0 + 32.0 } else { o.temp_c };
                    format!("{:.0}°{}", t, if temp_f { "F" } else { "C" })
                });
                let icon = match pic {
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
                };
                let anim_sky = canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let w = f32::from(bounds.size.width);
                        let h = f32::from(bounds.size.height);
                        let ox = f32::from(bounds.origin.x);
                        let oy = f32::from(bounds.origin.y);
                        match pic {
                            WeatherPicture::Rain | WeatherPicture::Drizzle | WeatherPicture::Thunder | WeatherPicture::Hail => {
                                let count = 14;
                                for i in 0..count {
                                    let seed = (i as f32 * 0.618_034) % 1.0;
                                    let fall = (elapsed_s * (1.2 + seed * 0.7) + seed) % 1.0;
                                    let rx = ox + seed * w;
                                    let ry = oy + fall * h;
                                    let mut drop = PathBuilder::stroke(px(1.4));
                                    drop.move_to(point(px(rx), px(ry)));
                                    drop.line_to(point(px(rx - 3.0), px(ry + 11.0)));
                                    if let Ok(p) = drop.build() {
                                        window.paint_path(p, Hsla { a: 0.40, ..accent });
                                    }
                                }
                            }
                            WeatherPicture::Snow => {
                                for i in 0..16 {
                                    let seed = (i as f32 * 0.371) % 1.0;
                                    let fall = (elapsed_s * (0.28 + seed * 0.2) + seed) % 1.0;
                                    let sway = (elapsed_s * 1.6 + i as f32).sin() * 6.0;
                                    let sx = ox + seed * w + sway;
                                    let sy = oy + fall * h;
                                    let mut flake = PathBuilder::stroke(px(2.4));
                                    flake.move_to(point(px(sx), px(sy)));
                                    flake.line_to(point(px(sx + 0.5), px(sy + 0.5)));
                                    if let Ok(p) = flake.build() {
                                        window.paint_path(p, Hsla { a: 0.55, ..fg });
                                    }
                                }
                            }
                            _ => {
                                // Animated rotating solar / lunar rays in upper-right corner
                                let cx_r = ox + w - 42.0;
                                let cy_r = oy + 40.0;
                                for i in 0..8 {
                                    let a = (i as f32 / 8.0) * TAU + elapsed_s * 0.45;
                                    let r0 = 16.0 + (elapsed_s * 2.0 + i as f32).sin() * 2.0;
                                    let r1 = 26.0 + (elapsed_s * 2.0 + i as f32).sin() * 2.0;
                                    let mut ray = PathBuilder::stroke(px(1.8));
                                    ray.move_to(point(px(cx_r + a.cos() * r0), px(cy_r + a.sin() * r0)));
                                    ray.line_to(point(px(cx_r + a.cos() * r1), px(cy_r + a.sin() * r1)));
                                    if let Ok(p) = ray.build() {
                                        window.paint_path(p, Hsla { a: 0.35, ..accent });
                                    }
                                }
                            }
                        }
                    },
                )
                .size_full();
                let cloud_bob = ((elapsed_s * 1.8).sin() * 3.0) as f32;
                div()
                    .size_full()
                    .relative()
                    .rounded(px(22.0))
                    .overflow_hidden()
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .child(div().absolute().inset_0().child(anim_sky))
                    .child(
                        v_flex()
                            .size_full()
                            .p(px(16.0))
                            .justify_between()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_start()
                                    .child(
                                        v_flex()
                                            .child(div().text_size(px(36.0)).line_height(px(40.0)).font_weight(FontWeight::BOLD).text_color(fg).child(temp_str))
                                            .child(div().text_size(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(fg).child(cond)),
                                    )
                                    .child(div().mt(px(cloud_bob)).child(Icon::new(icon).size(px(34.0)).text_color(accent))),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_center()
                                    .child(div().text_size(px(11.0)).text_color(muted).truncate().child(if city.is_empty() { String::from("Local Weather") } else { city }))
                                    .child(div().text_size(px(10.0)).text_color(muted).child("Drag to move")),
                            ),
                    )
                    .into_any_element()
            }
        };

        div()
            .id(match self.kind {
                WidgetKind::Clock => "easywidget-clock",
                WidgetKind::Weather => "easywidget-weather",
            })
            .size_full()
            .cursor_grab()
            .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| me.begin_drag(cx)))
            .child(body)
            .into_any_element()
    }
}
