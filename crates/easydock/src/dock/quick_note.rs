//! EasyNote Scratchpad (`quick_note.rs`): floating HyperGlass quick-note window persisted
//! to `%APPDATA%\rustyfiles\quick_note.txt` for instant macOS Quick Note-style capture.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::*;
use rf_win::dock::layout::Rect;

use super::backdrop::IslandGlass;
use super::host::{self, Kind, MonId};
use super::popup_win;
use crate::glass_watch::{self, PopupGlass};

const CARD_W: f32 = 340.0;
const CARD_H: f32 = 280.0;

struct NoteHost {
    handle: WindowHandle<NoteView>,
    shown: bool,
}

impl Global for NoteHost {}

fn note_path() -> Option<PathBuf> {
    let dir = dirs::config_dir()?.join("rustyfiles");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("quick_note.txt"))
}

fn load_note() -> String {
    note_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default()
}

fn save_note(text: &str) {
    if let Some(p) = note_path() {
        let _ = std::fs::write(p, text);
    }
}

struct NoteView {
    hwnd: isize,
    island: Rc<RefCell<IslandGlass>>,
    popup: Option<PopupGlass>,
    focus: FocusHandle,
    text: String,
    dark: bool,
}

impl NoteView {
    fn new(hwnd: isize, island: Rc<RefCell<IslandGlass>>, cx: &mut Context<Self>) -> Self {
        Self {
            hwnd,
            island,
            popup: None,
            focus: cx.focus_handle(),
            text: load_note(),
            dark: true,
        }
    }

    fn open(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.dark = dark;
        self.text = load_note();
        if self.hwnd != 0 {
            self.popup = Some(PopupGlass::start(self.hwnd, dark));
        }
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        save_note(&self.text);
        self.popup = None;
        cx.notify();
    }

    fn push_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        if ks.key == "escape" {
            dismiss(cx);
            return;
        }
        if ks.modifiers.control && ks.key.eq_ignore_ascii_case("v") {
            if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                self.text.push_str(&clip);
                save_note(&self.text);
                cx.notify();
            }
            return;
        }
        if ks.modifiers.control && ks.key.eq_ignore_ascii_case("c") {
            rf_win::sysstatus::clipboard::copy_text_to_clipboard(&self.text);
            super::osd::show(super::osd::OsdKind::Toggle(L::Copy, "Copied EasyNote", true));
            return;
        }
        if ks.key == "backspace" {
            self.text.pop();
            save_note(&self.text);
            cx.notify();
            return;
        }
        if ks.key == "enter" {
            self.text.push('\n');
            save_note(&self.text);
            cx.notify();
            return;
        }
        if !ks.modifiers.control && !ks.modifiers.alt && !ks.modifiers.platform {
            if let Some(ch) = &ks.key_char {
                self.text.push_str(ch);
                save_note(&self.text);
                cx.notify();
            } else if ks.key.len() == 1 {
                let s = if ks.modifiers.shift { ks.key.to_uppercase() } else { ks.key.clone() };
                self.text.push_str(&s);
                save_note(&self.text);
                cx.notify();
            } else if ks.key == "space" {
                self.text.push(' ');
                save_note(&self.text);
                cx.notify();
            }
        }
    }
}

impl Render for NoteView {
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
        let text_col = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let sep = if emperor { Hsla { a: 0.45, ..gold } } else { pal.separator().hsla() };
        let field_bg: Hsla = if dark { rgba(0xFFFFFF10).into() } else { rgba(0x00000008).into() };
        let btn_hover: Hsla = if dark { rgba(0xFFFFFF2A).into() } else { rgba(0x00000018).into() };
        let accent: Hsla = if emperor { gold } else { rgb(0xFBBF24).into() };

        let empty = self.text.is_empty();
        let display_text = if empty {
            "Start typing a quick note... (auto-saved, Ctrl+V paste, Ctrl+C copy all)".to_string()
        } else {
            self.text.clone()
        };
        let char_count = self.text.chars().count();

        v_flex()
            .id("quick-note-card")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|me, ev: &KeyDownEvent, _, cx| me.push_key(ev, cx)))
            .w(px(CARD_W))
            .h(px(CARD_H))
            .p(px(14.0))
            .gap(px(8.0))
            .rounded(crate::theme::RADIUS)
            .bg(fill)
            .border_1()
            .border_color(if emperor { gold } else { sep })
            .text_color(text_col)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .items_center()
                            .child(Icon::new(L::StickyNote).size(px(14.0)).text_color(accent))
                            .child(div().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).child("EasyNote")),
                    )
                    .child(
                        h_flex()
                            .gap(px(4.0))
                            .items_center()
                            .child(
                                div()
                                    .id("quick-note-copy")
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(btn_hover))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, _| {
                                        rf_win::sysstatus::clipboard::copy_text_to_clipboard(&me.text);
                                        super::osd::show(super::osd::OsdKind::Toggle(L::Copy, "Copied EasyNote", true));
                                    }))
                                    .child(Icon::new(L::Copy).size(px(12.0)).text_color(secondary)),
                            )
                            .child(
                                div()
                                    .id("quick-note-clear")
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(btn_hover))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                                        me.text.clear();
                                        save_note("");
                                        cx.notify();
                                    }))
                                    .child(Icon::new(L::Trash).size(px(12.0)).text_color(secondary)),
                            )
                            .child(
                                div()
                                    .id("quick-note-close")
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
                                        dismiss(cx);
                                    })
                                    .child(Icon::new(L::X).size(px(12.0)).text_color(secondary)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .p(px(10.0))
                    .rounded(px(10.0))
                    .bg(field_bg)
                    .overflow_hidden()
                    .text_size(px(12.0))
                    .line_height(px(17.0))
                    .text_color(if empty { secondary } else { text_col })
                    .child(display_text),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .text_size(px(9.5))
                    .text_color(secondary)
                    .child(format!("{char_count} chars · Auto-saved"))
                    .child("Esc to close"),
            )
            .into_any_element()
    }
}

pub fn toggle(mon: MonId, cx: &mut App) {
    if cx.try_global::<NoteHost>().is_some_and(|s| s.shown) {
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
    let r = Rect::from_xywh(left, top, cw.max(1), ch.max(1));

    if !cx.has_global::<NoteHost>() {
        let Some(island) = host::island_glass(Kind::Right, cx) else { return };
        let Some(handle) = popup_win::open_hidden(
            (CARD_W, CARD_H),
            cx.primary_display().map(|d| d.id()),
            r,
            scale,
            dismiss,
            move |window, cx| NoteView::new(crate::look::window::hwnd_of(window), island, cx),
            cx,
        ) else {
            return;
        };
        cx.set_global(NoteHost { handle, shown: false });
    }
    let handle = cx.global::<NoteHost>().handle;
    let _ = handle.update(cx, |v, window, cx| {
        v.open(dark, cx);
        window.focus(&v.focus, cx);
    });
    cx.global_mut::<NoteHost>().shown = true;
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
    if !cx.try_global::<NoteHost>().is_some_and(|s| s.shown) {
        return;
    }
    let handle = cx.global::<NoteHost>().handle;
    let _ = handle.update(cx, |v, _, cx| v.close(cx));
    cx.global_mut::<NoteHost>().shown = false;
    cx.refresh_windows();
    let hwnd = handle.update(cx, |_, window, _| crate::look::window::hwnd_of(window)).unwrap_or(0);
    if hwnd != 0 {
        host::on_message_loop(cx, move || rf_win::dock::island::set_visible(hwnd, false));
    }
}
