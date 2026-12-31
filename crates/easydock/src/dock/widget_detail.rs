//! Focused glassy macOS-style detail popover for desktop widgets (`ScreenTime`, `Weather`,
//! `Batteries`, `System`, `Network`, `Storage`), so clicking a widget shows rich details for
//! *that* widget instead of redirecting to the EasyStats window.

use std::time::Duration;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::grow;
use rf_win::dock::hit;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};

use super::host::{self, MonId};
use super::mac_widgets::{MacWidgetFeed, cached_fallback_feed};
use super::widgets;
use crate::glass_watch::{self, PopupGlass};
use crate::settings::{MacWidgetId, WidgetSize};

const DETAIL_W: f32 = 432.0;
const DETAIL_RADIUS: f32 = 24.0;
const DETAIL_MARGIN: f32 = 4.0;

struct DetailHost {
    handle: WindowHandle<WidgetDetailView>,
    id: MacWidgetId,
    _hwnd: isize,
}
impl Global for DetailHost {}

fn height_for(id: MacWidgetId) -> f32 {
    match id {
        MacWidgetId::ScreenTime => 412.0,
        MacWidgetId::Weather => 352.0,
        MacWidgetId::Batteries => 316.0,
        MacWidgetId::Storage => 300.0,
        _ => 296.0,
    }
}

pub fn dismiss(cx: &mut App) {
    if let Some(h) = cx.try_global::<DetailHost>().map(|g| g.handle) {
        let _ = cx.remove_global::<DetailHost>();
        let _ = h.update(cx, |_, window, _| window.remove_window());
    }
}

pub fn open_for(id: MacWidgetId, near_rect: Option<Rect>, cx: &mut App) {
    if let Some(cur) = cx.try_global::<DetailHost>() {
        let same = cur.id == id;
        dismiss(cx);
        if same {
            return;
        }
    }
    let Some((scale, work)) = host::home_work(cx) else { return };
    let dw = DETAIL_W;
    let dh = height_for(id);
    let w_px = (dw * scale).round() as i32;
    let h_px = (dh * scale).round() as i32;
    let m_px = (DETAIL_MARGIN * scale).round().max(1.0) as i32;

    // Position neatly beside/below the clicked widget when known, clamped inside work area.
    let (mut x_px, mut y_px) = if let Some(r) = near_rect {
        let gap = (12.0 * scale).round() as i32;
        let below = r.bottom + gap;
        let y = if below + h_px <= work.bottom - gap {
            below
        } else {
            (r.top - h_px - gap).max(work.top + gap)
        };
        let x = r.left + (r.width() - w_px) / 2;
        (x, y)
    } else {
        (work.left + (work.width() - w_px) / 2, work.top + (work.height() - h_px) / 2)
    };
    x_px = x_px.clamp(work.left + 12, (work.right - w_px - 12).max(work.left + 12));
    y_px = y_px.clamp(work.top + 12, (work.bottom - h_px - 12).max(work.top + 12));
    let rect = Rect::from_xywh(x_px - m_px, y_px - m_px, (w_px + m_px * 2).max(1), (h_px + m_px * 2).max(1));

    let dark = host::is_dark(cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(rect.left as f32 / scale), px(rect.top as f32 / scale)),
            size(px(dw + DETAIL_MARGIN * 2.0), px(dh + DETAIL_MARGIN * 2.0)),
        ))),
        display_id: cx.primary_display().map(|d| d.id()),
        titlebar: None,
        focus: true,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };

    let Ok(handle) = cx.open_window(opts, move |window, cx| {
        let hwnd = crate::look::window::hwnd_of(window);
        cx.new(|cx| WidgetDetailView::new(id, hwnd, dark, scale, dw, dh, m_px, cx))
    }) else {
        return;
    };
    let hwnd = handle.update(cx, |v, _, _| v.hwnd).unwrap_or(0);
    cx.set_global(DetailHost { handle, id, _hwnd: hwnd });
    if hwnd != 0 {
        let m_f = m_px as f32;
        let w_f = (dw * scale).round().max(1.0);
        let h_f = (dh * scale).round().max(1.0);
        let parts = hit::parts([m_f, m_f, w_f, h_f], DETAIL_RADIUS * scale, &[], rect.width(), rect.height());
        host::on_message_loop(cx, move || {
            let _ = island::make_frameless_popup(hwnd);
            let _ = island::place(hwnd, rect);
            hit::set_region(hwnd, &parts);
            island::set_visible(hwnd, true);
        });
    }
}

struct WidgetDetailView {
    id: MacWidgetId,
    hwnd: isize,
    dark: bool,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    _esc_watch: Option<Task<()>>,
}

impl WidgetDetailView {
    fn new(id: MacWidgetId, hwnd: isize, dark: bool, scale: f32, dw: f32, dh: f32, m_px: i32, cx: &mut Context<Self>) -> Self {
        let popup = if hwnd != 0 && !rf_win::power_lifecycle::is_energy_saver() {
            grow::set_frameless(hwnd, true);
            let m_f = m_px as f32;
            let shape = [m_f, m_f, (dw * scale).round().max(1.0), (dh * scale).round().max(1.0)];
            Some(PopupGlass::start_dock_panel_shaped(hwnd, dark, shape, DETAIL_RADIUS * scale))
        } else {
            None
        };
        let watch = popup.is_some().then(|| glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
        let esc_watch = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(Duration::from_millis(160)).await;
            let mut prev_esc = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
            let mut prev_l = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
            let mut prev_r = unsafe { (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0 };
            loop {
                cx.background_executor().timer(Duration::from_millis(30)).await;
                let esc = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
                if esc && !prev_esc {
                    let _ = cx.update(dismiss);
                    break;
                }
                prev_esc = esc;
                let l = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                let r = unsafe { (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                let click_edge = (l && !prev_l) || (r && !prev_r);
                prev_l = l;
                prev_r = r;
                if click_edge
                    && hwnd != 0
                    && let Some((cx_px, cy_px)) = rf_win::dock::panel::cursor()
                    && let Some(rect) = island::rect(hwnd)
                {
                    let inside = cx_px >= rect.left && cx_px <= rect.right && cy_px >= rect.top && cy_px <= rect.bottom;
                    if !inside {
                        let _ = cx.update(dismiss);
                        break;
                    }
                }
            }
        }));
        Self { id, hwnd, dark, popup, _watch: watch, _esc_watch: esc_watch }
    }
}

fn format_mins_long(mins: u32) -> String {
    if mins >= 60 {
        format!("{}h {}m", mins / 60, mins % 60)
    } else {
        format!("{mins}m")
    }
}

impl Render for WidgetDetailView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fallback = self.popup.as_ref().is_none_or(|g| g.fallback());
        let bg = glass_watch::dock_panel_fill(self.dark, fallback);
        let fg: Hsla = if self.dark { rgb(0xF8FAFC).into() } else { rgb(0x0F172A).into() };
        let muted: Hsla = Hsla { a: 0.64, ..fg };
        let chip_bg: Hsla = if self.dark { rgba(0xFFFFFF14).into() } else { rgba(0x0F172A0C).into() };
        let chip_border: Hsla = if self.dark { rgba(0xFFFFFF20).into() } else { rgba(0x0F172A14).into() };
        let border: Hsla = if self.dark { rgba(0xFFFFFF2A).into() } else { rgba(0x0F172A1E).into() };
        let accent: Hsla = rgb(0x0A84FF).into();

        let feed: MacWidgetFeed = widgets::current_feed(self.dark, cx)
            .unwrap_or_else(|| cached_fallback_feed(self.dark, cx));

        let (title, icon) = match self.id {
            MacWidgetId::ScreenTime => ("Screen Time", L::Clock),
            MacWidgetId::Weather => ("Weather", L::CloudSun),
            MacWidgetId::Batteries => ("Batteries", L::BatteryCharging),
            MacWidgetId::System => ("System Vitals", L::Cpu),
            MacWidgetId::Network => ("Network Speed", L::Wifi),
            MacWidgetId::Storage => ("Disk Storage", L::HardDrive),
            _ => ("Widget", L::LayoutGrid),
        };

        let body: AnyElement = match self.id {
            MacWidgetId::ScreenTime => render_screentime_detail(&feed, fg, muted, chip_bg, chip_border, accent),
            MacWidgetId::Weather => render_weather_detail(&feed, fg, muted, chip_bg, chip_border, accent, cx),
            MacWidgetId::Batteries => render_batteries_detail(&feed, fg, muted, chip_bg, chip_border, cx),
            MacWidgetId::System => render_system_detail(&feed, fg, muted, chip_bg, chip_border, accent),
            MacWidgetId::Network => render_network_detail(&feed, fg, muted, chip_bg, chip_border, accent),
            MacWidgetId::Storage => render_storage_detail(&feed, fg, muted, chip_bg, chip_border, accent),
            _ => div().text_xs().text_color(muted).child("Live widget preview").into_any_element(),
        };

        let shell = v_flex()
            .id("widget-detail-shell")
            .size_full()
            .p(px(16.0))
            .gap(px(12.0))
            .rounded(px(DETAIL_RADIUS))
            .overflow_hidden()
            .bg(bg)
            .when(fallback, |d| d.border_1().border_color(border))
            .text_color(fg)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap(px(8.0))
                            .items_center()
                            .child(
                                div()
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded_full()
                                    .bg(Hsla { a: 0.18, ..accent })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(Icon::new(icon).size(px(13.5)).text_color(accent)),
                            )
                            .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(fg).child(title)),
                    )
                    .child(
                        div()
                            .id("wd-close")
                            .w(px(26.0))
                            .h(px(26.0))
                            .rounded_full()
                            .bg(chip_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.85))
                            .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                                cx.defer(dismiss);
                            })
                            .child(Icon::new(L::X).size(px(12.5)).text_color(muted)),
                    ),
            )
            .child(super::motion::enter_tab_flex(body, ("wd-body", self.id.index()), 6.0));
        div().size_full().p(px(DETAIL_MARGIN)).child(shell)
    }
}

fn render_screentime_detail(
    feed: &MacWidgetFeed,
    fg: Hsla,
    muted: Hsla,
    chip_bg: Hsla,
    chip_border: Hsla,
    accent: Hsla,
) -> AnyElement {
    let st = &feed.screen_time;
    let bars = st.hourly_minutes;
    let total_m = st.total_minutes.max(1);
    let longest = st.top_apps.first().map_or(1, |a| a.minutes.max(1));
    let (peak_h, peak_m) = bars
        .iter()
        .enumerate()
        .max_by_key(|&(_, m)| *m)
        .map_or((0usize, 0u8), |(i, &m)| (i, m));
    let active_hours = bars.iter().filter(|&&m| m > 0).count();
    let delta_pill = st.delta_vs_yesterday_pct.map(|pct| {
        if pct < 0 {
            (format!("↓ {}% vs yesterday", pct.unsigned_abs()), rgb(0x34D399).into())
        } else if pct > 0 {
            (format!("↑ {}% vs yesterday", pct), rgb(0xFB7185).into())
        } else {
            ("Same as yesterday".into(), muted)
        }
    });
    let faint = Hsla { a: 0.14, ..fg };

    v_flex()
        .flex_1()
        .min_h_0()
        .gap(px(10.0))
        // Hero summary + 24-hour chart card
        .child(
            v_flex()
                .p(px(12.0))
                .gap(px(8.0))
                .rounded(px(16.0))
                .bg(chip_bg)
                .border_1()
                .border_color(chip_border)
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .child(
                            v_flex()
                                .gap(px(2.0))
                                .child(div().text_size(px(11.0)).text_color(muted).child("Today's Active Screen Time"))
                                .child(div().text_size(px(26.0)).font_weight(FontWeight::BOLD).text_color(fg).child(format_mins_long(st.total_minutes))),
                        )
                        .child(
                            v_flex()
                                .items_end()
                                .gap(px(4.0))
                                .when_some(delta_pill, |col, (txt, colr)| {
                                    col.child(
                                        div()
                                            .px(px(8.0))
                                            .py(px(2.5))
                                            .rounded_full()
                                            .bg(Hsla { a: 0.16, ..colr })
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(colr)
                                            .child(txt),
                                    )
                                })
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(muted)
                                        .child(if peak_m > 0 { format!("Peak {:02}:00 ({peak_m}m) · {active_hours}h active", peak_h) } else { "Collecting activity".into() }),
                                ),
                        ),
                )
                .child(
                    div().w_full().h(px(64.0)).child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                let w = f32::from(bounds.size.width);
                                let h = f32::from(bounds.size.height);
                                let slot = w / 24.0;
                                let peak_val = bars.iter().copied().max().unwrap_or(0).max(1);
                                for (i, &mins) in bars.iter().enumerate() {
                                    let ratio = f32::from(mins.min(60)) / 60.0;
                                    let tall = (ratio * h).max(if mins > 0 { 4.0 } else { 2.0 });
                                    let at = point(bounds.origin.x + px(i as f32 * slot + 1.0), bounds.origin.y + px(h - tall));
                                    let color = if mins == 0 {
                                        faint
                                    } else if mins == peak_val {
                                        accent
                                    } else {
                                        Hsla { a: 0.42 + ratio * 0.50, ..accent }
                                    };
                                    window.paint_quad(fill(Bounds::new(at, size(px((slot - 3.0).max(3.0)), px(tall))), color).corner_radii(Corners::all(px(2.5))));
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
                        .children(["00:00", "06:00", "12:00", "18:00", "23:00"].into_iter().map(|lbl| {
                            div().text_size(px(9.5)).text_color(muted).child(lbl)
                        })),
                ),
        )
        // Complete app breakdown list
        .child(
            v_flex()
                .id("wd-st-apps")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap(px(6.0))
                .when(st.top_apps.is_empty(), |v| {
                    v.child(div().p(px(12.0)).rounded(px(14.0)).bg(chip_bg).text_xs().text_color(muted).child("No app usage recorded yet today."))
                })
                .children(st.top_apps.iter().enumerate().map(|(idx, app)| {
                    let share = (app.minutes as f32 / longest as f32).clamp(0.06, 1.0);
                    let pct_day = ((app.minutes as f32 / total_m as f32) * 100.0).round() as u32;
                    let col: Hsla = match idx % 4 {
                        0 => rgb(0x34D399).into(),
                        1 => rgb(0x38BDF8).into(),
                        2 => rgb(0xA78BFA).into(),
                        _ => rgb(0xFBBF24).into(),
                    };
                    v_flex()
                        .p(px(9.0))
                        .gap(px(4.5))
                        .rounded(px(12.0))
                        .bg(chip_bg)
                        .border_1()
                        .border_color(chip_border)
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .child(
                                    h_flex()
                                        .gap(px(7.0))
                                        .items_center()
                                        .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(col))
                                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(app.name.clone())),
                                )
                                .child(
                                    h_flex()
                                        .gap(px(8.0))
                                        .items_center()
                                        .child(div().text_size(px(10.5)).text_color(muted).child(format!("{pct_day}%")))
                                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(fg).child(format_mins_long(app.minutes))),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(4.0))
                                .rounded_full()
                                .bg(faint)
                                .overflow_hidden()
                                .child(div().h_full().w(relative(share)).rounded_full().bg(col)),
                        )
                })),
        )
        .into_any_element()
}

fn render_weather_detail(
    feed: &MacWidgetFeed,
    fg: Hsla,
    muted: Hsla,
    chip_bg: Hsla,
    chip_border: Hsla,
    accent: Hsla,
    cx: &App,
) -> AnyElement {
    let temp = feed.obs.as_ref().map(|o| format!("{}°", o.temp_c.round() as i32)).unwrap_or_else(|| "--°".into());
    let feels = feed.feels_like_c.map(|v| format!("{}°", v.round() as i32)).unwrap_or_else(|| "--".into());
    let hum = feed.humidity_pct.map(|v| format!("{v}%")).unwrap_or_else(|| "--".into());
    let wind = feed.wind_kph.map(|v| format!("{:.0} km/h", v)).unwrap_or_else(|| "--".into());
    let hi_lo = match (feed.high_c, feed.low_c) {
        (Some(h), Some(l)) => format!("H {}° · L {}°", h.round() as i32, l.round() as i32),
        _ => String::new(),
    };
    let is_large = cx
        .try_global::<crate::settings::Settings>()
        .is_some_and(|s| s.dock_widgets.size_of(MacWidgetId::Weather) == WidgetSize::Large);

    v_flex()
        .flex_1()
        .justify_between()
        .gap(px(10.0))
        .child(
            h_flex()
                .p(px(14.0))
                .rounded(px(16.0))
                .bg(chip_bg)
                .border_1()
                .border_color(chip_border)
                .items_center()
                .justify_between()
                .child(
                    v_flex()
                        .gap(px(3.0))
                        .child(div().text_xs().text_color(muted).child(if feed.city.is_empty() { "Local Weather".into() } else { feed.city.clone() }))
                        .child(div().text_size(px(34.0)).font_weight(FontWeight::BOLD).text_color(fg).child(temp)),
                )
                .child(
                    v_flex()
                        .items_end()
                        .gap(px(6.0))
                        .when(!hi_lo.is_empty(), |col| col.child(div().text_xs().text_color(fg).child(hi_lo)))
                        .child(
                            div()
                                .id("wd-wx-resize")
                                .px(px(10.0))
                                .py(px(4.5))
                                .rounded_full()
                                .bg(Hsla { a: 0.18, ..accent })
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(accent)
                                .cursor_pointer()
                                .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                    cx.stop_propagation();
                                    let next = if is_large { WidgetSize::Medium } else { WidgetSize::Large };
                                    crate::settings::update(cx, |st| st.dock_widgets.set_size(MacWidgetId::Weather, next));
                                    widgets::on_settings(cx);
                                })
                                .child(if is_large { "Switch to Medium Card" } else { "Switch to Large Card" }),
                        ),
                ),
        )
        .child(
            h_flex()
                .gap(px(8.0))
                .children([
                    ("Feels like", feels),
                    ("Humidity", hum),
                    ("Wind", wind),
                ].into_iter().map(|(k, v)| {
                    v_flex()
                        .flex_1()
                        .p(px(10.0))
                        .gap(px(2.0))
                        .rounded(px(14.0))
                        .bg(chip_bg)
                        .border_1()
                        .border_color(chip_border)
                        .child(div().text_size(px(10.5)).text_color(muted).child(k))
                        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(fg).child(v))
                })),
        )
        .when(!feed.hourly.is_empty(), |col| {
            col.child(
                h_flex()
                    .p(px(12.0))
                    .rounded(px(16.0))
                    .bg(chip_bg)
                    .border_1()
                    .border_color(chip_border)
                    .justify_between()
                    .children(feed.hourly.iter().take(6).enumerate().map(|(i, h)| {
                        let hr = (feed.local.hour as usize + i + 1) % 24;
                        v_flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(div().text_size(px(10.0)).text_color(muted).child(format!("{hr:02}h")))
                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("{}°", h.temp_c.round() as i32)))
                    })),
            )
        })
        .into_any_element()
}

fn render_batteries_detail(
    feed: &MacWidgetFeed,
    fg: Hsla,
    muted: Hsla,
    chip_bg: Hsla,
    chip_border: Hsla,
    cx: &App,
) -> AnyElement {
    let sys_bat = cx.try_global::<super::sysstate::SysState>().map(|s| s.battery).filter(|b| b.present);
    let emerald: Hsla = rgb(0x30D158).into();
    let faint = Hsla { a: 0.14, ..fg };

    v_flex()
        .id("wd-bat-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .gap(px(8.0))
        .when_some(sys_bat, |col, b| {
            let pct = b.percent.unwrap_or(0) as u32;
            let bar_col = if pct <= 20 { rgb(0xFF453A).into() } else { emerald };
            col.child(
                v_flex()
                    .p(px(12.0))
                    .gap(px(6.0))
                    .rounded(px(14.0))
                    .bg(chip_bg)
                    .border_1()
                    .border_color(chip_border)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(fg).child("This PC"))
                            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(bar_col).child(format!("{pct}%"))),
                    )
                    .child(
                        div().w_full().h(px(5.0)).rounded_full().bg(faint).overflow_hidden()
                            .child(div().h_full().w(relative((pct as f32 / 100.0).clamp(0.0, 1.0))).rounded_full().bg(bar_col)),
                    ),
            )
        })
        .children(feed.batteries.iter().enumerate().map(|(i, d)| {
            let pct = d.percent;
            let bar_col = if pct <= 20 { rgb(0xFF453A).into() } else { emerald };
            v_flex()
                .id(("wd-dev-bat", i))
                .p(px(10.0))
                .gap(px(5.0))
                .rounded(px(14.0))
                .bg(chip_bg)
                .border_1()
                .border_color(chip_border)
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(d.name.clone()))
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(bar_col).child(format!("{pct}%"))),
                )
                .child(
                    div().w_full().h(px(4.5)).rounded_full().bg(faint).overflow_hidden()
                        .child(div().h_full().w(relative((pct as f32 / 100.0).clamp(0.0, 1.0))).rounded_full().bg(bar_col)),
                )
        }))
        .when(feed.batteries.is_empty(), |col| {
            col.child(div().p(px(10.0)).rounded(px(12.0)).bg(chip_bg).text_xs().text_color(muted).child("No Bluetooth battery devices connected."))
        })
        .child(
            div()
                .id("wd-bat-more")
                .px(px(10.0))
                .py(px(6.0))
                .rounded_full()
                .bg(chip_bg)
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted)
                .cursor_pointer()
                .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                    cx.defer(dismiss);
                    super::sysmon_panel::open_tab(MonId::HOME, super::sysmon_panel::Tab::EasyBattery, cx);
                })
                .child("Open Full EasyBattery Controls →"),
        )
        .into_any_element()
}

fn render_system_detail(
    feed: &MacWidgetFeed,
    fg: Hsla,
    muted: Hsla,
    chip_bg: Hsla,
    chip_border: Hsla,
    accent: Hsla,
) -> AnyElement {
    let sys = feed.more.bg.system;
    let faint = Hsla { a: 0.14, ..fg };
    let (cpu, ram, gpu, up) = sys.map_or((0, 0, 0, 0), |s| (s.cpu, s.ram, s.gpu, s.uptime_mins));

    v_flex()
        .flex_1()
        .justify_between()
        .gap(px(10.0))
        .children([
            ("CPU Usage", cpu, rgb(0x38BDF8).into()),
            ("Memory", ram, rgb(0x34D399).into()),
            ("GPU", gpu, rgb(0xA78BFA).into()),
        ].into_iter().map(|(lbl, val, col): (&str, u8, Hsla)| {
            v_flex()
                .p(px(10.0))
                .gap(px(5.0))
                .rounded(px(14.0))
                .bg(chip_bg)
                .border_1()
                .border_color(chip_border)
                .child(
                    h_flex()
                        .justify_between()
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(lbl))
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(col).child(format!("{val}%"))),
                )
                .child(
                    div().w_full().h(px(5.0)).rounded_full().bg(faint).overflow_hidden()
                        .child(div().h_full().w(relative((val as f32 / 100.0).clamp(0.0, 1.0))).rounded_full().bg(col)),
                )
        }))
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(div().text_xs().text_color(muted).child(format!("Uptime: {}h {}m", up / 60, up % 60)))
                .child(
                    div()
                        .id("wd-sys-more")
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded_full()
                        .bg(Hsla { a: 0.16, ..accent })
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent)
                        .cursor_pointer()
                        .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                            cx.defer(dismiss);
                            super::sysmon_panel::open_tab(MonId::HOME, super::sysmon_panel::Tab::Combined, cx);
                        })
                        .child("Full EasyStats →"),
                ),
        )
        .into_any_element()
}

fn render_network_detail(
    feed: &MacWidgetFeed,
    _fg: Hsla,
    muted: Hsla,
    chip_bg: Hsla,
    chip_border: Hsla,
    accent: Hsla,
) -> AnyElement {
    let net = &feed.more.bg.net;
    let ssid = if feed.more.wifi_name.is_empty() { "Connected Network" } else { feed.more.wifi_name.as_str() };
    v_flex()
        .flex_1()
        .justify_between()
        .gap(px(10.0))
        .child(
            v_flex()
                .p(px(12.0))
                .gap(px(8.0))
                .rounded(px(16.0))
                .bg(chip_bg)
                .border_1()
                .border_color(chip_border)
                .child(div().text_xs().text_color(muted).child(ssid.to_string()))
                .child(
                    h_flex()
                        .gap(px(16.0))
                        .child(
                            v_flex()
                                .flex_1()
                                .child(div().text_size(px(10.5)).text_color(muted).child("Download"))
                                .child(div().text_lg().font_weight(FontWeight::BOLD).text_color(accent).child(fmt_speed(net.down))),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .child(div().text_size(px(10.5)).text_color(muted).child("Upload"))
                                .child(div().text_lg().font_weight(FontWeight::BOLD).text_color(rgb(0x34D399)).child(fmt_speed(net.up))),
                        ),
                ),
        )
        .child(div().text_xs().text_color(muted).child("Live adapter throughput sampled continuously while Network widget is pinned."))
        .into_any_element()
}

fn render_storage_detail(
    feed: &MacWidgetFeed,
    fg: Hsla,
    muted: Hsla,
    chip_bg: Hsla,
    chip_border: Hsla,
    accent: Hsla,
) -> AnyElement {
    let faint = Hsla { a: 0.14, ..fg };
    v_flex()
        .id("wd-storage-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .gap(px(8.0))
        .children(feed.more.bg.drives.iter().map(|&(letter, total, free)| {
            let used = total.saturating_sub(free);
            let frac = if total > 0 { (used as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
            let col: Hsla = if frac > 0.9 { rgb(0xFF453A).into() } else if frac > 0.75 { rgb(0xFF9F0A).into() } else { accent };
            v_flex()
                .p(px(11.0))
                .gap(px(6.0))
                .rounded(px(14.0))
                .bg(chip_bg)
                .border_1()
                .border_color(chip_border)
                .child(
                    h_flex()
                        .justify_between()
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(fg).child(format!("Local Disk ({letter}:)")))
                        .child(div().text_size(px(11.0)).text_color(muted).child(format!("{} free of {}", fmt_bytes(free), fmt_bytes(total)))),
                )
                .child(
                    div().w_full().h(px(5.0)).rounded_full().bg(faint).overflow_hidden()
                        .child(div().h_full().w(relative(frac)).rounded_full().bg(col)),
                )
        }))
        .into_any_element()
}

fn fmt_bytes(b: u64) -> String {
    const TB: f64 = 1024.0 * 1024.0 * 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let f = b as f64;
    if f >= TB {
        format!("{:.1} TB", f / TB)
    } else if f >= GB {
        format!("{:.1} GB", f / GB)
    } else if f >= MB {
        format!("{:.0} MB", f / MB)
    } else {
        format!("{} KB", b / 1024)
    }
}

fn fmt_speed(bps: u64) -> String {
    let mbps = (bps as f64 * 8.0) / 1_000_000.0;
    if mbps >= 100.0 {
        format!("{mbps:.0} Mbps")
    } else if mbps >= 1.0 {
        format!("{mbps:.1} Mbps")
    } else {
        format!("{:.0} Kbps", (bps as f64 * 8.0) / 1_000.0)
    }
}
