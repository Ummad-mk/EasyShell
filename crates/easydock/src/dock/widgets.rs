//! Desktop Mac Widgets host: pins up to 6 draggable macOS-style translucent widgets
//! directly onto the desktop layer (`island::make_desktop_widget`), keeping coordinates persistent
//! and refreshing live BT batteries, World Clock, Screen Time, and Weather cleanly.

use std::time::Duration;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;
use rf_win::dock::monitors;
use rf_win::dock::panel as geo;

use super::host;
use super::mac_widgets::{MacWidgetFeed, render_widget, snapshot_feed};
use super::plan;
use crate::settings::MacWidgetId;

struct WidgetSlot {
    id: MacWidgetId,
    handle: WindowHandle<WidgetView>,
    hwnd: isize,
    size: (f32, f32),
    wx: i32,
    wy: i32,
}

struct WidgetsHost {
    slots: Vec<WidgetSlot>,
    restack_task: Option<Task<()>>,
    feed_task: Option<Task<()>>,
    feed: Option<MacWidgetFeed>,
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

fn clamp_widget_rect(bounds: Rect, x: i32, y: i32, w: i32, h: i32) -> Rect {
    let max_x = (bounds.right - w).max(bounds.left);
    let max_y = (bounds.bottom - h).max(bounds.top);
    Rect::from_xywh(x.clamp(bounds.left, max_x), y.clamp(bounds.top, max_y), w.max(1), h.max(1))
}

fn sync(cx: &mut App) {
    let cfg = cx.try_global::<crate::settings::Settings>().map(|s| s.dock_widgets).unwrap_or_default();

    let wanted: Vec<(MacWidgetId, (f32, f32), i32, i32)> = MacWidgetId::ALL
        .into_iter()
        .filter(|&id| cfg.on_desktop(id))
        .map(|id| {
            let (wx, wy) = cfg.desktop_pos(id);
            (id, id.size(), wx, wy)
        })
        .collect();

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
        });
    }

    let mut removed = Vec::new();
    cx.update_global::<WidgetsHost, _>(|h, _| {
        h.slots.retain(|s| {
            let keep = wanted.iter().any(|(id, _, _, _)| *id == s.id);
            if !keep {
                removed.push(s.handle);
            }
            keep
        });
    });
    for handle in removed {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }

    let Some((scale, work)) = host::home_work(cx) else { return };
    let bounds = desktop_union(work);
    let display = cx.primary_display().map(|d| d.id());

    for (id, sz, wx, wy) in wanted {
        let w_px = (sz.0 * scale).round() as i32;
        let h_px = (sz.1 * scale).round() as i32;
        let sx = work.left + (wx as f32 * scale).round() as i32;
        let sy = work.top + (wy as f32 * scale).round() as i32;
        let rect = clamp_widget_rect(bounds, sx, sy, w_px, h_px);

        let existing = cx
            .global::<WidgetsHost>()
            .slots
            .iter()
            .find(|s| s.id == id)
            .map(|s| (s.handle, s.hwnd, s.size, s.wx, s.wy));

        match existing {
            Some((handle, slot_hwnd, old_sz, old_x, old_y)) => {
                let size_changed = (old_sz.0 - sz.0).abs() > 0.5 || (old_sz.1 - sz.1).abs() > 0.5;
                let pos_changed = old_x != wx || old_y != wy;
                cx.update_global::<WidgetsHost, _>(|h, _| {
                    if let Some(slot) = h.slots.iter_mut().find(|s| s.id == id) {
                        slot.size = sz;
                        slot.wx = wx;
                        slot.wy = wy;
                    }
                });
                let _ = handle.update(cx, |v, _, cx| {
                    v.size = sz;
                    cx.notify();
                });
                if (size_changed || pos_changed) && slot_hwnd != 0 {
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
                        cx.observe_global::<super::weather_state::WeatherState>(|_, cx| cx.notify()).detach();
                        cx.observe_global::<super::sysstate::SysState>(|_, cx| cx.notify()).detach();
                        WidgetView::new(id, hwnd, sz)
                    })
                }) {
                    let hwnd = handle.update(cx, |v, _, _| v.hwnd).unwrap_or(0);
                    if hwnd != 0 {
                        host::on_message_loop(cx, move || {
                            island::show_desktop(hwnd, rect);
                        });
                    }
                    cx.update_global::<WidgetsHost, _>(|h, _| {
                        h.slots.push(WidgetSlot { id, handle, hwnd, size: sz, wx, wy });
                    });
                }
            }
        }
    }

    let needs_restack = cx.global::<WidgetsHost>().restack_task.is_none();
    if needs_restack {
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

    let needs_feed = cx.global::<WidgetsHost>().feed_task.is_none();
    if needs_feed {
        let feed_task = cx.spawn(async move |cx| {
            let mut tick = 0u32;
            loop {
                let alive = cx.update(|cx| cx.try_global::<WidgetsHost>().is_some_and(|h| !h.slots.is_empty()));
                if !alive {
                    break;
                }
                if tick % 3 == 0 {
                    let dark = cx.update(|cx| host::effective_panel_emperor(cx).1 || rf_win::accent::system_is_dark());
                    let next = cx.update(|cx| snapshot_feed(dark, cx));
                    cx.update(|cx| {
                        let handles: Vec<WindowHandle<WidgetView>> = cx
                            .try_global::<WidgetsHost>()
                            .map(|h| h.slots.iter().map(|s| s.handle).collect())
                            .unwrap_or_default();
                        if cx.has_global::<WidgetsHost>() {
                            cx.update_global::<WidgetsHost, _>(|h, _| h.feed = Some(next));
                        }
                        for h in handles {
                            let _ = h.update(cx, |_, _, cx| cx.notify());
                        }
                    });
                } else {
                    cx.update(|cx| {
                        let handles: Vec<WindowHandle<WidgetView>> = cx
                            .try_global::<WidgetsHost>()
                            .map(|h| h.slots.iter().map(|s| s.handle).collect())
                            .unwrap_or_default();
                        for h in handles {
                            let _ = h.update(cx, |_, _, cx| cx.notify());
                        }
                    });
                }
                tick = tick.wrapping_add(1);
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        });
        cx.update_global::<WidgetsHost, _>(|h, _| h.feed_task = Some(feed_task));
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
    hovered: bool,
}

impl WidgetView {
    fn new(id: MacWidgetId, hwnd: isize, size: (f32, f32)) -> Self {
        Self { id, hwnd, size, drag: None, hovered: false }
    }

    fn begin_drag(&mut self, cx: &mut Context<Self>) {
        let Some(c0) = geo::cursor() else { return };
        let Some((scale, work)) = host::home_work(cx) else { return };
        let cfg = cx.try_global::<crate::settings::Settings>().map(|s| s.dock_widgets).unwrap_or_default();
        let (wx, wy) = cfg.desktop_pos(self.id);
        let sx = work.left + (wx as f32 * scale).round() as i32;
        let sy = work.top + (wy as f32 * scale).round() as i32;
        self.drag = Some(DragState { start_cursor: c0, start_win_xy: (sx, sy) });
        let hwnd = self.hwnd;
        let sz = self.size;
        let id = self.id;
        cx.spawn(async move |this, cx| {
            let mut last_xy = (wx, wy);
            let drag_t0 = std::time::Instant::now();
            let mut shake = crate::seasonal::DragShakeDetector::default();
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let down = geo::any_button_down();
                let cursor = geo::cursor();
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
                        let _ = this.update(cx, |v, _| v.drag = None);
                        let (lx, ly) = last_xy;
                        if cx.has_global::<crate::settings::Settings>() {
                            cx.update_global::<crate::settings::Settings, _>(|st, _| st.dock_widgets.set_desktop_pos(id, lx, ly));
                            if cx.has_global::<WidgetsHost>() {
                                cx.update_global::<WidgetsHost, _>(|h, _| {
                                    if let Some(slot) = h.slots.iter_mut().find(|s| s.id == id) {
                                        slot.wx = lx;
                                        slot.wy = ly;
                                    }
                                });
                            }
                            let snapshot = cx.global::<crate::settings::Settings>().clone();
                            std::thread::spawn(move || snapshot.save());
                        }
                        return false;
                    }
                    if let Some((mx, my)) = cursor {
                        if shake.push(mx, drag_t0.elapsed().as_millis() as u64, 2) {
                            crate::seasonal::record_shake(mx, my, 1.0);
                        }
                        let w_px = (sz.0 * sc).round() as i32;
                        let h_px = (sz.1 * sc).round() as i32;
                        let rect = clamp_widget_rect(bounds, sx0 + (mx - cx0), sy0 + (my - cy0), w_px, h_px);
                        last_xy = (((rect.left - wk.left) as f32 / sc).round() as i32, ((rect.top - wk.top) as f32 / sc).round() as i32);
                        if hwnd != 0 {
                            host::on_message_loop(cx, move || {
                                island::place_desktop(hwnd, rect);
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
            .unwrap_or_else(|| snapshot_feed(dark, cx));
        feed.local = rf_win::dock::clock::local_time();
        feed.dark = dark;

        let id = self.id;
        div()
            .id(("mac-desktop-widget", id.index()))
            .relative()
            .size_full()
            .cursor_grab()
            .on_hover(cx.listener(|me, on: &bool, _, cx| {
                me.hovered = *on;
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                cx.stop_propagation();
                me.begin_drag(cx);
            }))
            .child(render_widget(id, &feed))
            .when(self.hovered, |d| {
                d.child(
                    div()
                        .id(("mac-wd-unpin", id.index()))
                        .absolute()
                        .top(px(6.0))
                        .right(px(6.0))
                        .size(px(20.0))
                        .rounded_full()
                        .bg(rgba(0x00000099))
                        .border_1()
                        .border_color(rgba(0xFFFFFF44))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            crate::settings::update(cx, |st| st.dock_widgets.set_desktop(id, false));
                        })
                        .child(Icon::new(L::X).size(px(11.0)).text_color(rgb(0xFFFFFF))),
                )
            })
    }
}
