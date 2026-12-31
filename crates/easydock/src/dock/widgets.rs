//! Desktop Mac Widgets host: pins up to 6 draggable macOS-style translucent widgets
//! directly onto the desktop layer (`island::make_desktop_widget`), keeping coordinates persistent
//! and refreshing live BT batteries, World Clock, Screen Time, and Weather cleanly.

use std::time::Duration;

use gpui_kit::assets::IconName as L;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::grow;
use rf_win::dock::hit;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;
use rf_win::dock::monitors;
use rf_win::dock::panel as geo;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU};

use super::host;
use super::more_widgets;
use super::mac_widgets::{MacWidgetFeed, NeedBgFeeds, assemble_feed, cached_fallback_feed, read_bg_snapshot_for, render_widget};
use super::plan;
use crate::fluent_menu::{Item, Menu, MenuIcon};
use crate::glass_watch::{self, PopupGlass};
use crate::settings::{EasyWidgetsSettings, MacWidgetId, WidgetSize};
use crate::t;

struct WidgetSlot {
    id: MacWidgetId,
    handle: WindowHandle<WidgetView>,
    hwnd: isize,
    size: (f32, f32),
    /// Where it was last put, in device px.
    rect: Rect,
}

struct WidgetsHost {
    slots: Vec<WidgetSlot>,
    restack_task: Option<Task<()>>,
    feed_task: Option<Task<()>>,
    feed: Option<MacWidgetFeed>,
    dragging: Option<MacWidgetId>,
    wallpaper_tint_rgb: Option<u32>,
}
impl Global for WidgetsHost {}

pub fn window_ids(cx: &App) -> Vec<WindowId> {
    cx.try_global::<WidgetsHost>()
        .map(|h| h.slots.iter().map(|s| s.handle.window_id()).collect())
        .unwrap_or_default()
}

pub(super) fn desktop_widget_rects(cx: &App) -> Vec<(u64, Rect)> {
    cx.try_global::<WidgetsHost>()
        .map(|h| {
            h.slots
                .iter()
                .filter_map(|s| island::rect(s.hwnd).map(|r| (0x9000_0000_0000_0000u64 | (s.hwnd as u64), r)))
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn current_feed(dark: bool, cx: &mut App) -> Option<MacWidgetFeed> {
    let mut feed = cx.try_global::<WidgetsHost>()?.feed.clone()?;
    feed.local = rf_win::dock::clock::local_time();
    feed.dark = dark;
    more_widgets::live(&mut feed.more, cx);
    Some(feed)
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

fn desktop_union(home_work: Rect) -> Rect {
    let displays = monitors::displays();
    if displays.is_empty() {
        return home_work;
    }
    let mut left = home_work.left;
    let mut top = home_work.top;
    let mut right = home_work.right;
    let mut bottom = home_work.bottom;
    for d in displays {
        left = left.min(d.info.rect.left);
        top = top.min(d.info.rect.top);
        right = right.max(d.info.rect.right);
        bottom = bottom.max(d.info.rect.bottom);
    }
    Rect::new(left, top, right, bottom)
}

/// Magnetic snapping for desktop widgets: gently aligns to work-area edges (16px padding, 14px snap radius)
/// and adjacent pinned widgets' aligned edges (10px radius). Hold `Alt` (`free = true`) to place freely anywhere.
pub fn snap_desktop_rect(target: Rect, work: Rect, siblings: &[Rect], free: bool) -> Rect {
    if free {
        return target;
    }
    let w = target.width().max(1);
    let h = target.height().max(1);
    let margin = 16;
    let edge_snap = 14;
    let sib_snap = 10;

    let mut x = target.left;
    let mut y = target.top;
    let mut best_dx = i32::MAX;
    let mut try_x = |cand: i32, thresh: i32| {
        let d = (cand - target.left).abs();
        if d <= thresh && d < best_dx {
            best_dx = d;
            x = cand;
        }
    };
    try_x(work.left + margin, edge_snap);
    try_x(work.right - margin - w, edge_snap);
    for sib in siblings {
        try_x(sib.left, sib_snap);
        try_x(sib.right - w, sib_snap);
        try_x(sib.right + 12, sib_snap);
        try_x(sib.left - w - 12, sib_snap);
    }

    let mut best_dy = i32::MAX;
    let mut try_y = |cand: i32, thresh: i32| {
        let d = (cand - target.top).abs();
        if d <= thresh && d < best_dy {
            best_dy = d;
            y = cand;
        }
    };
    try_y(work.top + margin, edge_snap);
    try_y(work.bottom - margin - h, edge_snap);
    for sib in siblings {
        try_y(sib.top, sib_snap);
        try_y(sib.bottom - h, sib_snap);
        try_y(sib.bottom + 12, sib_snap);
        try_y(sib.top - h - 12, sib_snap);
    }

    Rect::from_xywh(x, y, w, h)
}

fn clamp_widget_rect(bounds: Rect, x: i32, y: i32, w: i32, h: i32) -> Rect {
    let max_x = (bounds.right - w).max(bounds.left);
    let max_y = (bounds.bottom - h).max(bounds.top);
    Rect::from_xywh(x.clamp(bounds.left, max_x), y.clamp(bounds.top, max_y), w.max(1), h.max(1))
}

/// `\\.\DISPLAY2` is 2.
fn display_number(name: &str) -> Option<u8> {
    name.rsplit_once("DISPLAY")?.1.parse().ok()
}

/// Where a widget goes, in device px: on its own monitor when that one is there, else where the home work area has it.
fn placement(cfg: &EasyWidgetsSettings, id: MacWidgetId, size: (f32, f32), home: (f32, Rect), displays: &[monitors::Display]) -> Rect {
    let r = cfg.record(id);
    let own = displays.iter().find(|d| r.monitor != 0 && display_number(&d.name) == Some(r.monitor));
    let ((scale, work), (x, y)) = match own {
        Some(d) => ((d.info.scale(), d.info.work), (r.x, r.y)),
        None => (home, cfg.desktop_pos(id)),
    };
    let px = |v: f32| (v * scale).round() as i32;
    Rect::from_xywh(work.left + px(x as f32), work.top + px(y as f32), px(size.0), px(size.1))
}

/// What a widget dropped with its top left at `at` is stored as: see `EasyWidgetsSettings::set_desktop_place`.
type Place = ((i32, i32), Option<(u8, i32, i32)>);

fn place_of(at: (i32, i32), size_px: (i32, i32), home: (f32, Rect), displays: &[monitors::Display]) -> Place {
    let from = |scale: f32, work: Rect| (((at.0 - work.left) as f32 / scale).round() as i32, ((at.1 - work.top) as f32 / scale).round() as i32);
    let middle = (at.0 + size_px.0 / 2, at.1 + size_px.1 / 2);
    let away = displays.iter().find(|d| !d.primary && d.info.rect.contains(middle.0, middle.1)).and_then(|d| {
        let n = display_number(&d.name)?;
        let (x, y) = from(d.info.scale(), d.info.work);
        Some((n, x, y))
    });
    (from(home.0, home.1), away)
}

fn set_size(id: MacWidgetId, size: WidgetSize, cx: &mut App) {
    cx.defer(move |cx| {
        crate::settings::update(cx, |st| st.dock_widgets.set_size(id, size));
        on_settings(cx);
    });
}

const WIDGET_MARGIN: f32 = 4.0;

fn win_rect_and_shape(visual: Rect, scale: f32) -> (Rect, [f32; 4]) {
    let m = (WIDGET_MARGIN * scale).round().max(1.0) as i32;
    let w = visual.width().max(1);
    let h = visual.height().max(1);
    let win = Rect::from_xywh(visual.left - m, visual.top - m, w + m * 2, h + m * 2);
    (win, [m as f32, m as f32, w as f32, h as f32])
}

/// A click on a card opens focused details for *that* widget (never dumping straight into EasyStats).
fn clicked(id: MacWidgetId, cx: &mut App) {
    let home = host::MonId::HOME;
    let near = cx
        .try_global::<WidgetsHost>()
        .and_then(|h| h.slots.iter().find(|s| s.id == id))
        .map(|s| s.rect);
    match id {
        MacWidgetId::DigitalClock | MacWidgetId::MonthCalendar | MacWidgetId::WorldClock => super::panel::toggle_calendar_on(home, cx),
        MacWidgetId::ScreenTime
        | MacWidgetId::Batteries
        | MacWidgetId::Weather
        | MacWidgetId::System
        | MacWidgetId::Network
        | MacWidgetId::Storage => super::widget_detail::open_for(id, near, cx),
        _ => more_widgets::clicked(id, cx),
    }
}

/// Reads the feed again at once: one of the cards' own buttons changed what they show.
pub(super) fn poke(cx: &mut App) {
    if cx.has_global::<WidgetsHost>() {
        cx.defer(|cx| {
            if cx.has_global::<WidgetsHost>() {
                cx.update_global::<WidgetsHost, _>(|h, _| h.feed_task = None);
                sync(cx);
            }
        });
    }
}

fn sync(cx: &mut App) {
    let cfg = cx.try_global::<crate::settings::Settings>().map(|s| s.dock_widgets).unwrap_or_default();

    let wanted: Vec<(MacWidgetId, (f32, f32))> = MacWidgetId::ALL.into_iter().filter(|&id| cfg.on_desktop(id)).map(|id| (id, cfg.size_of(id).px())).collect();

    if wanted.is_empty() {
        stop(cx);
        return;
    }

    if !cx.has_global::<WidgetsHost>() {
        cx.set_global(WidgetsHost {
            slots: Vec::new(),
            restack_task: None,
            feed_task: None,
            feed: None,
            dragging: None,
            wallpaper_tint_rgb: None,
        });
    }

    let mut removed = Vec::new();
    cx.update_global::<WidgetsHost, _>(|h, _| {
        h.slots.retain(|s| {
            let keep = wanted.iter().any(|(id, _)| *id == s.id);
            if !keep {
                removed.push(s.handle);
            }
            keep
        });
        // (a widget removed in the middle of its drag: its drag loop ends without clearing this, and the others would stay frozen)
        if h.dragging.is_some_and(|d| !h.slots.iter().any(|s| s.id == d)) {
            h.dragging = None;
        }
    });
    for handle in removed {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }

    let Some((scale, work)) = host::home_work(cx) else { return };
    let bounds = desktop_union(work);
    let display = cx.primary_display().map(|d| d.id());

    let displays = monitors::displays();
    for (id, sz) in wanted {
        let at = placement(&cfg, id, sz, (scale, work), &displays);
        let rect = clamp_widget_rect(bounds, at.left, at.top, at.width(), at.height());

        let existing = cx
            .global::<WidgetsHost>()
            .slots
            .iter()
            .find(|s| s.id == id)
            .map(|s| (s.handle, s.hwnd, s.size, s.rect));

        let (win_rect, shape) = win_rect_and_shape(rect, scale);
        match existing {
            Some((handle, slot_hwnd, old_sz, old_rect)) => {
                let size_changed = (old_sz.0 - sz.0).abs() > 0.5 || (old_sz.1 - sz.1).abs() > 0.5;
                let pos_changed = old_rect != rect;
                cx.update_global::<WidgetsHost, _>(|h, _| {
                    if let Some(slot) = h.slots.iter_mut().find(|s| s.id == id) {
                        slot.size = sz;
                        slot.rect = rect;
                    }
                });
                let _ = handle.update(cx, |v, _, cx| {
                    v.size = sz;
                    if size_changed && v.hwnd != 0 {
                        let r_log = widget_radius_for(cfg.surface_style);
                        let hwnd_v = v.hwnd;
                        let opts = rf_win::glass::GlassOptions {
                            dark: host::is_dark(cx),
                            radius_px: Some(r_log * scale),
                            cut_corners: true,
                            shape: Some(shape),
                            shadow: None,
                        };
                        rf_win::glass::set_options(hwnd_v, opts);
                        let parts = hit::parts(shape, r_log * scale, &[], win_rect.width(), win_rect.height());
                        host::on_message_loop(cx, move || {
                            hit::set_region(hwnd_v, &parts);
                        });
                    }
                    cx.notify();
                });
                if (size_changed || pos_changed) && slot_hwnd != 0 {
                    host::on_message_loop(cx, move || {
                        island::place_desktop(slot_hwnd, win_rect);
                    });
                }
            }
            None => {
                let (lx, ly, lw, lh) = plan::logical(win_rect, scale);
                let opts = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(lx), px(ly)), size(px(lw), px(lh))))),
                    window_min_size: Some(size(px(1.0), px(1.0))),
                    display_id: display,
                    titlebar: None,
                    focus: false,
                    show: false,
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
                        if id == MacWidgetId::Weather {
                            cx.observe_global::<super::weather_state::WeatherState>(|_, cx| cx.notify()).detach();
                        }
                        // (the track changes by itself: the card follows the dock's own reading)
                        if id == MacWidgetId::NowPlaying {
                            cx.observe_global::<super::sysstate::SysState>(|_, cx| cx.notify()).detach();
                        }
                        let dark = host::is_dark(cx);
                        WidgetView::new(id, hwnd, sz, dark, cx)
                    })
                }) {
                    let hwnd = handle.update(cx, |v, _, _| v.hwnd).unwrap_or(0);
                    if hwnd != 0 {
                        host::on_message_loop(cx, move || {
                            island::show_desktop(hwnd, win_rect);
                        });
                    }
                    cx.update_global::<WidgetsHost, _>(|h, _| {
                        h.slots.push(WidgetSlot { id, handle, hwnd, size: sz, rect });
                    });
                }
            }
        }
    }

    let needs_restack = cx.global::<WidgetsHost>().restack_task.is_none();
    if needs_restack {
        let task = cx.spawn(async move |cx| loop {
            let wait = rf_win::power_lifecycle::tier_duration(
                Duration::from_secs(10),
                Duration::from_secs(15),
                Duration::from_secs(20),
            );
            cx.background_executor().timer(wait).await;
            if rf_win::power_lifecycle::is_suspended() {
                rf_win::power_lifecycle::resumed().await;
                continue;
            }
            let (dragging, hwnds): (bool, Vec<isize>) = cx.update(|cx| {
                cx.try_global::<WidgetsHost>()
                    .map(|h| (h.dragging.is_some(), h.slots.iter().map(|s| s.hwnd).filter(|&w| w != 0).collect()))
                    .unwrap_or((false, Vec::new()))
            });
            if hwnds.is_empty() {
                break;
            }
            if dragging {
                continue;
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

    let needs_feed = cx.global::<WidgetsHost>().feed_task.is_none();
    if needs_feed {
        let feed_task = cx.spawn(async move |cx| {
            let mut tick = 0u32;
            loop {
                let req = cx.update(|cx| {
                    let h = cx.try_global::<WidgetsHost>()?;
                    if h.slots.is_empty() {
                        return None;
                    }
                    let emp_dark = host::effective_panel_emperor(cx).1;
                    let s = cx.try_global::<crate::settings::Settings>();
                    let w = s.map(|st| st.dock_widgets).unwrap_or_default();
                    // (every second: a clock, a running timer, the moving line of a track that plays)
                    let playing = w.on_desktop(MacWidgetId::NowPlaying)
                        && cx.try_global::<super::sysstate::SysState>().and_then(|s| s.media.as_ref()).and_then(|m| m.session.as_ref()).is_some_and(|m| m.playing);
                    let need_sec = w.on_desktop(MacWidgetId::DigitalClock)
                        || w.on_desktop(MacWidgetId::WorldClock)
                        || playing
                        || (w.on_desktop(MacWidgetId::FocusTimer) && super::cal_view::focus_state().2);
                    let need = NeedBgFeeds::for_desktop(&w, s.map_or("", |st| st.dock_widget_photo.as_str()));
                    // (the meters move: these are read every few seconds too)
                    let fast = need_sec || need.more.system || need.more.net;
                    Some((h.dragging.is_some(), emp_dark, w.world_cities, need_sec, fast, need))
                });
                let Some((dragging, emp_dark, city_idxs, need_sec, fast, need)) = req else {
                    break;
                };
                if rf_win::power_lifecycle::is_suspended() {
                    rf_win::power_lifecycle::resumed().await;
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                    continue;
                }
                if dragging {
                    tick = tick.wrapping_add(1);
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    continue;
                }
                let step_s: u64 = if need_sec {
                    1
                } else if fast {
                    3
                } else {
                    15
                };
                if (!need_sec || tick % 3 == 0) && !rf_win::power_lifecycle::in_wake_window(rf_win::power_lifecycle::Wake::Widgets.ms()) {
                    let (dark, bg, wp_tint) = cx
                        .background_executor()
                        .spawn(async move {
                            let dark = emp_dark || rf_win::accent::system_is_dark();
                            let bg = read_bg_snapshot_for(city_idxs, need);
                            let wp_tint = rf_win::mission::current_wallpaper_path()
                                .and_then(|p| rf_win::wallpaper_accent::extract_from_wallpaper_file(&p))
                                .map(|pal| if dark { pal.window_tint_dark } else { pal.window_tint_light });
                            (dark, bg, wp_tint)
                        })
                        .await;
                    cx.update(|cx| {
                        let mut next = assemble_feed(dark, bg, cx);
                        next.wallpaper_tint_rgb = wp_tint;
                        more_widgets::live(&mut next.more, cx);
                        if !cx.has_global::<WidgetsHost>() {
                            return;
                        }
                        let old = cx.update_global::<WidgetsHost, _>(|h, _| {
                            if wp_tint.is_some() {
                                h.wallpaper_tint_rgb = wp_tint;
                            }
                            h.feed.replace(next.clone())
                        });
                        // the digital clock every time; another widget only when its own data changed
                        redraw(cx, |id| id == MacWidgetId::DigitalClock || old.as_ref().is_none_or(|old| next.differs_for(old, id)));
                    });
                } else {
                    // (between two readings: the clock, the timer and the track's line still move)
                    cx.update(|cx| redraw(cx, |id| matches!(id, MacWidgetId::DigitalClock | MacWidgetId::FocusTimer | MacWidgetId::NowPlaying)));
                }
                tick = tick.wrapping_add(1);
                cx.background_executor().timer(Duration::from_secs(step_s)).await;
            }
        });
        cx.update_global::<WidgetsHost, _>(|h, _| h.feed_task = Some(feed_task));
    }
}

/// Draws again the widgets `wants` picks.
fn redraw(cx: &mut App, wants: impl Fn(MacWidgetId) -> bool) {
    let handles: Vec<WindowHandle<WidgetView>> = cx
        .try_global::<WidgetsHost>()
        .map(|h| h.slots.iter().filter(|s| wants(s.id)).map(|s| s.handle).collect())
        .unwrap_or_default();
    for h in handles {
        let _ = h.update(cx, |_, _, cx| cx.notify());
    }
}

struct DragState {
    start_cursor: (i32, i32),
    start_win_xy: (i32, i32),
}

struct WidgetView {
    id: MacWidgetId,
    hwnd: isize,
    size: (f32, f32),
    drag: Option<DragState>,
    popup: Option<PopupGlass>,
    _glass_watch: Option<Task<()>>,
    /// The X was clicked: the widget leaves when this runs out, unless "Undo" drops it first.
    removing: Option<Task<()>>,
}

/// How long a removed widget offers "Undo".
const UNDO_FOR: Duration = Duration::from_secs(6);

/// Matches `mac_widgets::surface` corner rounding so HyperGlass clips identically.
fn widget_radius_for(style: crate::settings::WidgetThemeStyle) -> f32 {
    match style {
        crate::settings::WidgetThemeStyle::Clear | crate::settings::WidgetThemeStyle::LiquidGlass => 24.0,
        _ => 22.0,
    }
}

fn attach_shaped_widget_glass(hwnd: isize, sz: (f32, f32), dark: bool, cx: &App) -> Option<PopupGlass> {
    if hwnd == 0 {
        return None;
    }
    let scale = host::home_work(cx).map_or(1.0, |(s, _)| s);
    let style = cx.try_global::<crate::settings::Settings>().map_or(crate::settings::WidgetThemeStyle::Glass, |s| s.dock_widgets.surface_style);
    let r_log = widget_radius_for(style);
    let m_f = (WIDGET_MARGIN * scale).round().max(1.0);
    let w_px = (sz.0 * scale).round().max(1.0);
    let h_px = (sz.1 * scale).round().max(1.0);
    let shape = [m_f, m_f, w_px, h_px];
    grow::set_frameless(hwnd, true);
    let parts = hit::parts(shape, r_log * scale, &[], (w_px + m_f * 2.0) as i32, (h_px + m_f * 2.0) as i32);
    hit::set_region(hwnd, &parts);
    if rf_win::power_lifecycle::is_energy_saver() {
        return None;
    }
    Some(PopupGlass::start_dock_panel_shaped(hwnd, dark, shape, r_log * scale))
}

impl WidgetView {
    fn remove_later(&mut self, cx: &mut Context<Self>) {
        let id = self.id;
        self.removing = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(UNDO_FOR).await;
            cx.update(|cx| {
                crate::settings::update(cx, |st| st.dock_widgets.set_desktop(id, false));
                on_settings(cx);
            });
        }));
        cx.notify();
    }

    fn new(id: MacWidgetId, hwnd: isize, size: (f32, f32), dark: bool, cx: &mut Context<Self>) -> Self {
        let popup = attach_shaped_widget_glass(hwnd, size, dark, cx);
        let glass_watch = popup.is_some().then(|| glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
        Self { id, hwnd, size, drag: None, popup, _glass_watch: glass_watch, removing: None }
    }

    /// Right-click: the sizes the kind offers, its settings, remove.
    fn menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.id;
        let cfg = cx.try_global::<crate::settings::Settings>().map(|s| s.dock_widgets).unwrap_or_default();
        let view = cx.entity().downgrade();
        let mut items = Vec::new();
        if id.sizes().len() > 1 {
            for &size in id.sizes() {
                let label = match size {
                    WidgetSize::Small => t!("Küçük"),
                    WidgetSize::Medium => t!("Orta"),
                    WidgetSize::Large => t!("Büyük"),
                };
                items.push(Item::action(label, MenuIcon::None, move |_, cx| set_size(id, size, cx)).checked(cfg.size_of(id) == size));
            }
            items.push(Item::Separator);
        }
        if id == MacWidgetId::FocusTimer {
            items.push(Item::action(t!("Sıfırla"), MenuIcon::Lucide(L::RotateCcw), |_, cx| {
                super::cal_view::focus_reset();
                super::easy_island::poke_live_tick(cx);
                poke(cx);
            }));
            for mins in [15u64, 25, 50] {
                items.push(Item::action(t!("{n} dakika").replace("{n}", &mins.to_string()), MenuIcon::None, move |_, cx| {
                    super::cal_view::focus_set_mins(mins);
                    super::easy_island::poke_live_tick(cx);
                    poke(cx);
                }));
            }
            items.push(Item::Separator);
        }
        if id == MacWidgetId::Photo {
            items.push(Item::action(t!("Fotoğraf seç"), MenuIcon::Lucide(L::ImagePlus), |_, cx| cx.defer(more_widgets::choose_photo)));
        }
        items.push(Item::Separator);
        for &style in crate::settings::WidgetThemeStyle::ALL {
            items.push(
                Item::action(style.label(), MenuIcon::None, move |_, cx| {
                    crate::settings::update(cx, |st| st.dock_widgets.surface_style = style);
                    on_settings(cx);
                    if let Some(h) = cx.try_global::<WidgetsHost>() {
                        let scale = host::home_work(cx).map_or(1.0, |(s, _)| s);
                        let dark = host::is_dark(cx);
                        let r_log = widget_radius_for(style);
                        for slot in &h.slots {
                            if slot.hwnd != 0 {
                                let m_f = (WIDGET_MARGIN * scale).round().max(1.0);
                                let w_px = (slot.size.0 * scale).round().max(1.0);
                                let h_px = (slot.size.1 * scale).round().max(1.0);
                                let shape = [m_f, m_f, w_px, h_px];
                                let sh = slot.hwnd;
                                rf_win::glass::set_options(sh, rf_win::glass::GlassOptions {
                                    dark,
                                    radius_px: Some(r_log * scale),
                                    cut_corners: true,
                                    shape: Some(shape),
                                    shadow: None,
                                });
                                let parts = hit::parts(shape, r_log * scale, &[], (w_px + m_f * 2.0) as i32, (h_px + m_f * 2.0) as i32);
                                host::on_message_loop(cx, move || {
                                    hit::set_region(sh, &parts);
                                });
                            }
                        }
                    }
                    cx.refresh_windows();
                })
                .checked(cfg.surface_style == style),
            );
        }
        items.push(Item::Separator);
        items.push(Item::action(t!("Widget ayarları"), MenuIcon::Lucide(L::Settings), |_, cx| cx.defer(super::actions::open_widget_settings)));
        items.push(Item::action(t!("Widget'ı kaldır"), MenuIcon::Lucide(L::Trash), move |_, cx| {
            let _ = view.update(cx, |me, cx| me.remove_later(cx));
        }));
        crate::fluent_menu::show(Menu { quick: Vec::new(), items }, at, window, cx);
    }

    fn begin_drag(&mut self, cx: &mut Context<Self>) {
        let Some(c0) = geo::cursor() else { return };
        let Some((scale, work)) = host::home_work(cx) else { return };
        let cfg = cx.try_global::<crate::settings::Settings>().map(|s| s.dock_widgets).unwrap_or_default();
        let fallback = placement(&cfg, self.id, self.size, (scale, work), &monitors::displays());
        let (sx, sy) = cx
            .try_global::<WidgetsHost>()
            .and_then(|h| h.slots.iter().find(|s| s.id == self.id))
            .map_or((fallback.left, fallback.top), |s| (s.rect.left, s.rect.top));
        self.drag = Some(DragState { start_cursor: c0, start_win_xy: (sx, sy) });
        // Release the HyperGlass backdrop while dragging so no stale blurred frame lags behind.
        self._glass_watch = None;
        self.popup = None;
        if cx.has_global::<WidgetsHost>() {
            let drag_id = self.id;
            cx.update_global::<WidgetsHost, _>(|h, _| h.dragging = Some(drag_id));
        }
        let hwnd = self.hwnd;
        let sz = self.size;
        let id = self.id;
        // Raise once cleanly onto the top of the desktop layer so the dragged widget doesn't slide under sibling widgets.
        if hwnd != 0 {
            let start_visual = Rect::from_xywh(sx, sy, (sz.0 * scale).round() as i32, (sz.1 * scale).round() as i32);
            let start_win = win_rect_and_shape(start_visual, scale).0;
            host::on_message_loop(cx, move || {
                island::place_desktop(hwnd, start_win);
            });
        }
        let sibling_rects: Vec<Rect> = cx
            .try_global::<WidgetsHost>()
            .map(|h| h.slots.iter().filter(|s| s.id != id).map(|s| s.rect).collect())
            .unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let mut prev_screen = (sx, sy);
            // (a few pixels of play, so that a click is not taken for a move)
            let mut moved = false;
            loop {
                cx.background_executor().timer(Duration::from_millis(8)).await;
                let down = geo::any_button_down();
                let cursor = geo::cursor();
                let alt_free = unsafe { (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 };
                let cont = cx.update(|cx| {
                    let Some((sc, wk)) = host::home_work(cx) else { return false };
                    let bounds = desktop_union(wk);
                    let Some((cx0, cy0, sx0, sy0)) = this
                        .update(cx, |v, _| v.drag.as_ref().map(|d| (d.start_cursor.0, d.start_cursor.1, d.start_win_xy.0, d.start_win_xy.1)))
                        .ok()
                        .flatten()
                    else {
                        return false;
                    };
                    if !down {
                        let dark = host::is_dark(cx);
                        let _ = this.update(cx, |v, cx| {
                            v.drag = None;
                            v.popup = attach_shaped_widget_glass(v.hwnd, v.size, dark, cx);
                            v._glass_watch = v.popup.is_some().then(|| glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
                            cx.notify();
                        });
                        if !moved {
                            cx.defer(move |cx| clicked(id, cx));
                        }
                        if cx.has_global::<WidgetsHost>() {
                            cx.update_global::<WidgetsHost, _>(|h, _| h.dragging = None);
                        }
                        // (a press that did not move it is not a drop: its stored place may be on a monitor that is gone)
                        if prev_screen != (sx, sy) && cx.has_global::<crate::settings::Settings>() {
                            let size_px = ((sz.0 * sc).round() as i32, (sz.1 * sc).round() as i32);
                            let (home, away) = place_of(prev_screen, size_px, (sc, wk), &monitors::displays());
                            cx.update_global::<crate::settings::Settings, _>(|st, _| st.dock_widgets.set_desktop_place(id, home, away));
                            if cx.has_global::<WidgetsHost>() {
                                cx.update_global::<WidgetsHost, _>(|h, _| {
                                    if let Some(slot) = h.slots.iter_mut().find(|s| s.id == id) {
                                        slot.rect = Rect::from_xywh(prev_screen.0, prev_screen.1, size_px.0, size_px.1);
                                    }
                                });
                            }
                            crate::settings::save_later(cx.global::<crate::settings::Settings>().clone(), false);
                        }
                        return false;
                    }
                    if let Some((mx, my)) = cursor {
                        moved = moved || (mx - cx0).abs().max((my - cy0).abs()) > 4;
                        if !moved {
                            return true;
                        }
                        let w_px = (sz.0 * sc).round() as i32;
                        let h_px = (sz.1 * sc).round() as i32;
                        let raw = clamp_widget_rect(bounds, sx0 + (mx - cx0), sy0 + (my - cy0), w_px, h_px);
                        let snapped = snap_desktop_rect(raw, wk, &sibling_rects, alt_free);
                        let rect = clamp_widget_rect(bounds, snapped.left, snapped.top, w_px, h_px);
                        if (rect.left, rect.top) != prev_screen && hwnd != 0 {
                            prev_screen = (rect.left, rect.top);
                            let win_pos = win_rect_and_shape(rect, sc).0;
                            host::on_message_loop(cx, move || {
                                island::move_desktop(hwnd, win_pos.left, win_pos.top);
                            });
                        }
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

impl Render for WidgetView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.try_global::<crate::settings::Settings>().is_none_or(|_| host::effective_panel_emperor(cx).1 || rf_win::accent::system_is_dark());
        let mut feed = cx
            .try_global::<WidgetsHost>()
            .and_then(|h| h.feed.clone())
            .unwrap_or_else(|| cached_fallback_feed(dark, cx));
        feed.local = rf_win::dock::clock::local_time();
        feed.dark = dark;
        feed.glass_live = self.popup.as_ref().is_some_and(|g| !g.fallback());
        if feed.wallpaper_tint_rgb.is_none() {
            feed.wallpaper_tint_rgb = cx.try_global::<WidgetsHost>().and_then(|h| h.wallpaper_tint_rgb);
        }
        more_widgets::live(&mut feed.more, cx);

        let id = self.id;
        let active_drag = self.drag.is_some();
        let card_r = widget_radius_for(
            cx.try_global::<crate::settings::Settings>()
                .map_or(crate::settings::WidgetThemeStyle::Glass, |s| s.dock_widgets.surface_style),
        );
        if self.removing.is_some() {
            return div()
                .id(("mac-desktop-widget", id.index()))
                .size_full()
                .rounded(px(card_r))
                .bg(rgba(0x1C1C1EF2))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(div().text_size(px(12.5)).text_color(rgb(0xFFFFFF)).child(t!("Widget kaldırıldı")))
                .child(
                    div()
                        .id(("mac-wd-undo", id.index()))
                        .px(px(14.0))
                        .py(px(6.0))
                        .rounded(px(8.0))
                        .bg(rgba(0xFFFFFF2E))
                        .cursor_pointer()
                        .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xFFFFFF))
                        .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                            cx.stop_propagation();
                            me.removing = None;
                            cx.notify();
                        }))
                        .child(t!("Geri al")),
                )
                .into_any_element();
        }
        div()
            .size_full()
            .p(px(WIDGET_MARGIN))
            .child(
                div()
                    .id(("mac-desktop-widget", id.index()))
                    .relative()
                    .size_full()
                    .rounded(px(card_r))
                    .map(|d| if active_drag { d.cursor_grabbing() } else { d.cursor_pointer() })
                    .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                        cx.stop_propagation();
                        me.begin_drag(cx);
                        cx.notify();
                    }))
                    .on_mouse_down(MouseButton::Right, cx.listener(|me, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        me.menu(ev.position, window, cx);
                    }))
                    .child(super::motion::enter_widget(
                        render_widget(id, cx.try_global::<crate::settings::Settings>().map_or(id.sizes()[0], |s| s.dock_widgets.size_of(id)), &feed),
                        SharedString::from(format!("mac-wd-enter-{}", id.index())),
                    ))
                    // (only while it is being moved: nothing covers the card otherwise)
                    .when(active_drag, |d| d.child(div().absolute().inset_0().rounded(px(20.0)).border_2().border_color(rgba(0x38BDF8C8)))),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::snap_desktop_rect;
    use rf_win::dock::layout::Rect;

    #[test]
    fn snap_desktop_rect_aligns_to_margins_and_sibling_widgets() {
        let work = Rect::new(0, 32, 1920, 1080);
        let target = Rect::from_xywh(12, 42, 172, 172);
        let snapped = snap_desktop_rect(target, work, &[], false);
        assert_eq!((snapped.left, snapped.top), (16, 48));

        let sibling = Rect::from_xywh(200, 48, 344, 172);
        let near_sib = Rect::from_xywh(552, 54, 172, 172);
        let s2 = snap_desktop_rect(near_sib, work, &[sibling], false);
        assert_eq!((s2.left, s2.top), (556, 48));

        // Alt bypasses snapping completely.
        assert_eq!(snap_desktop_rect(target, work, &[], true), target);
    }
}
