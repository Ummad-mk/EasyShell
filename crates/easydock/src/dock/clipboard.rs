//! Privacy-safe Clipboard History popup opened from EasyBar: search/filter, pin, 1-click copy, remove,
//! and clear unpinned items. Uses `rf_win::sysstatus::clipboard` which skips password managers and
//! Windows excluded clipboard formats automatically.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::sysstatus::clipboard::{self, ClipEntry};

use super::backdrop::IslandGlass;
use super::host::{self, Kind, MonId};
use super::popup_win;
use crate::glass_watch::{self, PopupGlass};

const CARD_W: f32 = 340.0;
const CARD_H: f32 = 396.0;

struct ClipState {
    handle: WindowHandle<ClipView>,
    shown: bool,
}

impl Global for ClipState {}

struct ClipView {
    hwnd: isize,
    island: Rc<RefCell<IslandGlass>>,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    open: bool,
    entries: Vec<ClipEntry>,
    filter_pins_only: bool,
}

impl ClipView {
    fn new(hwnd: isize, island: Rc<RefCell<IslandGlass>>) -> Self {
        Self {
            hwnd,
            island,
            popup: None,
            _watch: None,
            open: false,
            entries: clipboard::entries(),
            filter_pins_only: false,
        }
    }

    fn refresh_entries(&mut self) {
        self.entries = clipboard::entries();
    }

    fn open(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.open = true;
        self.refresh_entries();
        if self.popup.is_none() && self.hwnd != 0 {
            self.popup = Some(PopupGlass::start_dock_panel(self.hwnd, dark));
            self._watch = Some(glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
        }
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self._watch = None;
        self.popup = None;
        cx.notify();
    }
}

impl Render for ClipView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().size_full().into_any_element();
        }
        let (emperor, emp_dark) = host::effective_panel_emperor(cx);
        let (pal, _) = host::frame_palette_raw(&self.island, window);
        let pal = if emperor { super::look::Palette { mix: if emp_dark { 0.0 } else { 1.0 } } } else { pal };
        let dark = if emperor { emp_dark } else { pal.mix < 0.5 };
        let theme = if emperor {
            if emp_dark { crate::theme::Palette::emperor_dark() } else { crate::theme::Palette::emperor() }
        } else if dark {
            crate::theme::Palette::dark()
        } else {
            crate::theme::Palette::light()
        };
        let fallback = self.popup.as_ref().is_none_or(|g| g.fallback());
        let fill = glass_watch::dock_panel_fill(dark, fallback);
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let hover: Hsla = if dark { rgba(0xFFFFFF2E).into() } else { rgba(0x00000018).into() };
        let field = if dark { rgba(0xFFFFFF12).into() } else { pal.field_fill().hsla() };
        let sep = pal.separator().hsla();
        let accent = if emperor { rgb(super::look::EMPEROR_GOLD).into() } else { theme.accent };

        let list: Vec<ClipEntry> = self
            .entries
            .iter()
            .filter(|e| !self.filter_pins_only || e.pinned)
            .cloned()
            .collect();

        v_flex()
            .id("clip-card")
            .w(px(CARD_W))
            .h(px(CARD_H))
            .p(px(14.0))
            .gap(px(10.0))
            .rounded(crate::theme::RADIUS)
            .bg(fill)
            .border_1()
            .border_color(if emperor { rgb(super::look::EMPEROR_GOLD).into() } else { sep })
            .text_color(text)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .items_center()
                            .child(Icon::new(L::Copy).size(px(15.0)).text_color(accent))
                            .child(div().text_sm().font_weight(FontWeight::BOLD).child("EasyClip"))
                            .child(div().text_size(px(10.0)).text_color(secondary).child("Privacy-Safe History")),
                    )
                    .child(
                        h_flex()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .id("clip-pins-filter")
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded_full()
                                    .bg(if self.filter_pins_only { Hsla { a: 0.22, ..accent } } else { field })
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if self.filter_pins_only { accent } else { secondary })
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                                        cx.stop_propagation();
                                        me.filter_pins_only = !me.filter_pins_only;
                                        cx.notify();
                                    }))
                                    .child("Pins"),
                            )
                            .child(
                                div()
                                    .id("clip-clear")
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded_full()
                                    .bg(field)
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(secondary)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                                        cx.stop_propagation();
                                        clipboard::clear_unpinned();
                                        me.refresh_entries();
                                        cx.notify();
                                    }))
                                    .child("Clear"),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .id("clip-list")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .gap(px(6.0))
                    .when(list.is_empty(), |d| {
                        d.child(
                            v_flex()
                                .flex_1()
                                .items_center()
                                .justify_center()
                                .py(px(40.0))
                                .gap(px(4.0))
                                .child(Icon::new(L::Copy).size(px(22.0)).text_color(secondary))
                                .child(div().text_xs().text_color(secondary).child("Clipboard history is empty")),
                        )
                    })
                    .children(list.into_iter().map(|entry| {
                        let id = entry.id;
                        let pinned = entry.pinned;
                        let preview: String = entry.text.lines().take(2).collect::<Vec<_>>().join(" ").chars().take(120).collect();
                        let meta = if entry.source_app.is_empty() {
                            "Copied text".to_string()
                        } else {
                            entry.source_app.clone()
                        };
                        h_flex()
                            .id(("clip-row", id as usize))
                            .w_full()
                            .p(px(9.0))
                            .gap(px(8.0))
                            .items_center()
                            .rounded(px(9.0))
                            .bg(field)
                            .border_1()
                            .border_color(if pinned { accent } else { sep })
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                cx.stop_propagation();
                                if clipboard::copy_entry_id(id).is_some() {
                                    super::osd::show(super::osd::OsdKind::Toggle(L::Copy, "Copied from History", true));
                                    cx.defer(dismiss);
                                }
                            })
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(text)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(preview),
                                    )
                                    .child(div().text_size(px(9.5)).text_color(secondary).child(meta)),
                            )
                            .child(
                                div()
                                    .id(("clip-pin", id as usize))
                                    .size(px(24.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(move |s| s.bg(hover))
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                        cx.stop_propagation();
                                        clipboard::toggle_pin(id);
                                        me.refresh_entries();
                                        cx.notify();
                                    }))
                                    .child(Icon::new(L::Star).size(px(12.0)).text_color(if pinned { accent } else { secondary })),
                            )
                            .child(
                                div()
                                    .id(("clip-del", id as usize))
                                    .size(px(24.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(move |s| s.bg(hover))
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                        cx.stop_propagation();
                                        clipboard::remove_entry(id);
                                        me.refresh_entries();
                                        cx.notify();
                                    }))
                                    .child(Icon::new(L::X).size(px(12.0)).text_color(secondary)),
                            )
                    })),
            )
            .into_any_element()
    }
}

pub fn toggle(mon: MonId, cx: &mut App) {
    rf_win::sysstatus::clipboard::start();
    if cx.try_global::<ClipState>().is_some_and(|s| s.shown) {
        dismiss(cx);
        return;
    }
    let Some(near) = host::visible_glass_rect_on(mon, Kind::Right, cx) else { return };
    let Some((scale, work)) = host::monitor_work(cx) else { return };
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
    let r = rf_win::dock::layout::Rect::from_xywh(left, top, cw.max(1), ch.max(1));

    if !cx.has_global::<ClipState>() {
        let Some(island) = host::island_glass(Kind::Right, cx) else { return };
        let Some(handle) = popup_win::open_hidden(
            (CARD_W, CARD_H),
            cx.primary_display().map(|d| d.id()),
            r,
            scale,
            dismiss,
            move |window, _| ClipView::new(crate::look::window::hwnd_of(window), island),
            cx,
        ) else {
            return;
        };
        cx.set_global(ClipState { handle, shown: false });
    }
    let handle = cx.global::<ClipState>().handle;
    let _ = handle.update(cx, |v, _, cx| v.open(dark, cx));
    cx.global_mut::<ClipState>().shown = true;
    let hwnd = handle.update(cx, |_, window, _| crate::look::window::hwnd_of(window)).unwrap_or(0);
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            let _ = rf_win::dock::island::place(hwnd, r);
            rf_win::dock::island::set_visible(hwnd, true);
        });
    }
}

pub fn dismiss(cx: &mut App) {
    if !cx.try_global::<ClipState>().is_some_and(|s| s.shown) {
        return;
    }
    let handle = cx.global::<ClipState>().handle;
    let _ = handle.update(cx, |v, _, cx| v.close(cx));
    cx.global_mut::<ClipState>().shown = false;
    let hwnd = handle.update(cx, |_, window, _| crate::look::window::hwnd_of(window)).unwrap_or(0);
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            rf_win::dock::island::set_visible(hwnd, false);
        });
    }
}

pub fn stop(cx: &mut App) {
    if cx.has_global::<ClipState>() {
        let s = cx.remove_global::<ClipState>();
        let _ = s.handle.update(cx, |_, window, _| window.remove_window());
    }
}

pub fn window_ids(cx: &App) -> Vec<WindowId> {
    cx.try_global::<ClipState>().map(|s| vec![s.handle.window_id()]).unwrap_or_default()
}
