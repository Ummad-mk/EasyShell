//! Privacy-safe Clipboard History popup opened from EasyBar: search, pin, 1-click copy, remove, and clear unpinned items, also by
//! the keyboard (arrows, Enter, Ctrl+P, Shift+Delete). Uses `rf_win::sysstatus::clipboard` which skips password managers and
//! Windows excluded clipboard formats automatically. The history lives in memory only. Windows' own list (Win+V) stays one click
//! away.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::sysstatus::clipboard::{self, ClipEntry};

use super::backdrop::IslandGlass;
use super::host::{self, Kind, MonId};
use super::popup_win;
use crate::glass_watch::{self, PopupGlass};
use crate::t;

const CARD_W: f32 = 340.0;
const CARD_H: f32 = 430.0;

/// The entries the list shows: those with every letter of `query` (capitals do not matter), pinned ones first.
fn listed(entries: &[ClipEntry], query: &str, pins_only: bool) -> Vec<ClipEntry> {
    let query = query.trim().to_lowercase();
    let mut list: Vec<ClipEntry> = entries
        .iter()
        .filter(|e| (!pins_only || e.pinned) && (query.is_empty() || e.text.to_lowercase().contains(&query)))
        .cloned()
        .collect();
    list.sort_by_key(|e| !e.pinned);
    list
}

/// How long ago something was copied.
fn ago(secs: u64) -> String {
    let n = |label: &str, v: u64| label.replace("{n}", &v.to_string());
    match secs {
        0..60 => t!("az önce").to_string(),
        60..3600 => n(t!("{n} dk"), secs / 60),
        3600..86_400 => n(t!("{n} sa"), secs / 3600),
        _ => n(t!("{n} g"), secs / 86_400),
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn copy_and_close(id: u64, cx: &mut App) {
    if clipboard::copy_entry_id(id).is_some() {
        super::osd::show(super::osd::OsdKind::Done(L::Copy, t!("Geçmişten kopyalandı"), true));
        cx.defer(dismiss);
    }
}

/// Keeps the history while EasyClip is on the bar, and only then.
pub fn sync(cx: &mut App) {
    let on = cx.try_global::<crate::settings::Settings>().is_some_and(|s| {
        s.dock_layout_mode == crate::settings::DockLayoutMode::EdgeAndTopPill && s.dock_top_pill.menu_bar_mode && s.dock_top_pill.bar_show_quick_clip
    });
    clipboard::set_recording(on);
}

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
    search: Entity<InputState>,
    _search_events: Subscription,
    /// The row the keys are on, in the list as it is shown.
    at: usize,
    scroll: ScrollHandle,
}

impl ClipView {
    fn new(hwnd: isize, island: Rc<RefCell<IslandGlass>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Geçmişte ara")));
        let events = cx.subscribe_in(&search, window, |me, _, ev: &InputEvent, _, cx| {
            if let InputEvent::Change = ev {
                me.at = 0;
                cx.notify();
            }
        });
        Self {
            search,
            _search_events: events,
            at: 0,
            scroll: ScrollHandle::new(),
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

    fn shown(&self, cx: &App) -> Vec<ClipEntry> {
        listed(&self.entries, &self.search.read(cx).value(), self.filter_pins_only)
    }

    fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let list = self.shown(cx);
        let row = list.get(self.at.min(list.len().saturating_sub(1))).map(|e| e.id);
        match (ks.key.as_str(), row) {
            ("escape", _) => cx.defer(dismiss),
            ("up", _) => self.at = self.at.saturating_sub(1),
            ("down", _) => self.at = (self.at + 1).min(list.len().saturating_sub(1)),
            ("enter", Some(id)) => copy_and_close(id, cx),
            ("p", Some(id)) if ks.modifiers.control => {
                clipboard::toggle_pin(id);
                self.refresh_entries();
                // (the pinned row moved: the keys stay on it)
                self.at = self.shown(cx).iter().position(|e| e.id == id).unwrap_or(0);
            }
            ("delete", Some(id)) if ks.modifiers.shift => {
                clipboard::remove_entry(id);
                self.refresh_entries();
                self.at = self.at.min(list.len().saturating_sub(2));
            }
            _ => return,
        }
        self.scroll.scroll_to_item(self.at);
        cx.stop_propagation();
        cx.notify();
    }

    fn open(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.refresh_entries();
        self.at = 0;
        self.search.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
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

        let list = self.shown(cx);
        let at = self.at.min(list.len().saturating_sub(1));
        let none = if self.entries.is_empty() { t!("Pano geçmişi boş") } else { t!("Eşleşen yok") };
        let now = now_secs();

        v_flex()
            .id("clip-card")
            .capture_key_down(cx.listener(|me, ev: &KeyDownEvent, _, cx| me.on_key(ev, cx)))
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
                            .child(div().text_size(px(11.0)).text_color(secondary).child(t!("Gizlilik korumalı geçmiş"))),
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
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if self.filter_pins_only { accent } else { secondary })
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                                        cx.stop_propagation();
                                        me.filter_pins_only = !me.filter_pins_only;
                                        me.at = 0;
                                        cx.notify();
                                    }))
                                    .child(t!("Sabitler")),
                            )
                            .child(
                                div()
                                    .id("clip-clear")
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded_full()
                                    .bg(field)
                                    .text_size(px(11.0))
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
                                    .child(t!("Temizle")),
                            )
                            .child(
                                div()
                                    .id("clip-windows")
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded_full()
                                    .bg(field)
                                    .text_size(px(11.0))
                                    .text_color(secondary)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                        // (after the click: a window cannot be hidden from inside its own event)
                                        cx.defer(|cx| {
                                            dismiss(cx);
                                            rf_win::dock::triggers::clipboard_history();
                                        });
                                    })
                                    .child("Win+V"),
                            ),
                    ),
            )
            .child(crate::text_menu::input(&self.search))
            .child(
                v_flex()
                    .id("clip-list")
                    .track_scroll(&self.scroll)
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
                                .child(div().text_xs().text_color(secondary).child(none)),
                        )
                    })
                    .children(list.into_iter().enumerate().map(|(row, entry)| {
                        let id = entry.id;
                        let pinned = entry.pinned;
                        let preview: String = entry.text.lines().take(2).collect::<Vec<_>>().join(" ").chars().take(120).collect();
                        let from = if entry.source_app.is_empty() {
                            t!("Kopyalanan metin").to_string()
                        } else {
                            entry.source_app.clone()
                        };
                        let meta = format!("{from}  ·  {}", ago(now.saturating_sub(entry.copied_unix_secs)));
                        h_flex()
                            .id(("clip-row", id as usize))
                            .w_full()
                            .p(px(9.0))
                            .gap(px(8.0))
                            .items_center()
                            .rounded(px(9.0))
                            .flex_shrink_0()
                            .bg(if row == at { hover } else { field })
                            .border_1()
                            .border_color(if pinned { accent } else { sep })
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                cx.stop_propagation();
                                copy_and_close(id, cx);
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
                                    .child(div().text_size(px(11.0)).text_color(secondary).child(meta)),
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
            .child(div().text_size(px(11.0)).text_color(secondary).child("↑↓  ·  Enter  ·  Ctrl+P  ·  Shift+Del"))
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
            free,
            move |window, cx| ClipView::new(crate::look::window::hwnd_of(window), island, window, cx),
            cx,
        ) else {
            return;
        };
        cx.set_global(ClipState { handle, shown: false });
    }
    let handle = cx.global::<ClipState>().handle;
    let _ = handle.update(cx, |v, window, cx| v.open(dark, window, cx));
    cx.global_mut::<ClipState>().shown = true;
    let hwnd = handle.update(cx, |_, window, _| crate::look::window::hwnd_of(window)).unwrap_or(0);
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            let _ = rf_win::dock::island::place(hwnd, r);
            rf_win::dock::island::set_visible(hwnd, true);
            // (without the keyboard the search box takes no typing)
            rf_win::dock::launch::activate(hwnd);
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

/// Unused for a while (`popup_win`): the window goes until the next click.
fn free(_: isize, cx: &mut App) {
    if !cx.try_global::<ClipState>().is_some_and(|s| s.shown) {
        stop(cx);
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

#[cfg(test)]
mod tests {
    use super::{ClipEntry, listed};

    #[test]
    fn the_search_ignores_capitals_and_pins_stand_first() {
        let e = |id, text: &str, pinned| ClipEntry { id, text: text.into(), source_app: String::new(), copied_unix_secs: 0, pinned };
        let all = [e(1, "Hello World", false), e(2, "other", false), e(3, "hello again", true)];
        let ids = |q: &str, pins| listed(&all, q, pins).iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids("", false), [3, 1, 2]);
        assert_eq!(ids(" HELLO ", false), [3, 1]);
        assert_eq!(ids("world", true), [] as [u64; 0]);
    }
}
