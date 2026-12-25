//! EasyNote Scratchpad (`quick_note.rs`): floating HyperGlass quick-note window with a blinking
//! typing cursor, interactive checkboxes (`[ ]` / `[x]`), color tags, word/task counter, and JSON
//! auto-save (`%APPDATA%\rustyfiles\quick_notes.json`).

use crate::t;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use rf_win::dock::layout::Rect;

use super::backdrop::IslandGlass;
use super::host::{self, Kind, MonId};
use super::popup_win;
use crate::glass_watch::{self, PopupGlass};

const CARD_W: f32 = 372.0;
const CARD_H: f32 = 352.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum NoteTag {
    #[default]
    Amber,
    Cyan,
    Emerald,
    Violet,
    Rose,
}

impl NoteTag {
    const ALL: [NoteTag; 5] = [
        NoteTag::Amber,
        NoteTag::Cyan,
        NoteTag::Emerald,
        NoteTag::Violet,
        NoteTag::Rose,
    ];

    fn hex(self) -> u32 {
        match self {
            NoteTag::Amber => 0xF59E0B,
            NoteTag::Cyan => 0x06B6D4,
            NoteTag::Emerald => 0x10B981,
            NoteTag::Violet => 0x8B5CF6,
            NoteTag::Rose => 0xF43F5E,
        }
    }

    fn name(self) -> &'static str {
        match self {
            NoteTag::Amber => "Amber",
            NoteTag::Cyan => "Cyan",
            NoteTag::Emerald => "Green",
            NoteTag::Violet => "Violet",
            NoteTag::Rose => "Rose",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
struct NoteData {
    text: String,
    #[serde(default)]
    tag: NoteTag,
    /// The file could not be read: nothing is written over it.
    #[serde(skip)]
    read_only: bool,
}

struct NoteHost {
    handle: WindowHandle<NoteView>,
    shown: bool,
}

impl Global for NoteHost {}

fn data_path() -> Option<PathBuf> {
    let dir = dirs::config_dir()?.join("rustyfiles");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("quick_notes.json"))
}

fn legacy_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("rustyfiles").join("quick_note.txt"))
}

fn load_data() -> NoteData {
    let Some(path) = data_path() else { return NoteData::default() };
    let legacy = legacy_path();
    load_from(&path, legacy.as_deref())
}

/// The note in `path`, else the old plain text note. A file that cannot be understood is moved aside before anything can be saved
/// over it; one that cannot be read now (locked) gives a note that is not saved (`read_only`), so the file stays as it is.
fn load_from(path: &std::path::Path, legacy: Option<&std::path::Path>) -> NoteData {
    match rf_core::read_config(path) {
        Ok(raw) => match serde_json::from_str::<NoteData>(&raw) {
            Ok(d) => return d,
            Err(e) => {
                log::warn!("note: the file cannot be understood, it is kept aside: {e}");
                rf_core::backup_corrupt(path);
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
            log::warn!("note: the file is not text, it is kept aside: {e}");
            rf_core::backup_corrupt(path);
        }
        Err(e) => {
            log::warn!("note: the file cannot be read now: {e}");
            return NoteData { text: String::new(), tag: NoteTag::Amber, read_only: true };
        }
    }
    let text = legacy.and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    NoteData { text, tag: NoteTag::Amber, read_only: false }
}

fn save_data(data: &NoteData) {
    if let Some(p) = data_path() {
        save_to(&p, data);
    }
}

fn save_to(path: &std::path::Path, data: &NoteData) {
    if data.read_only {
        return;
    }
    if let Ok(raw) = serde_json::to_string_pretty(data)
        && let Err(e) = rf_core::write_atomic(path, raw.as_bytes())
    {
        log::warn!("note: could not be saved: {e}");
        super::osd::failed(t!("Not kaydedilemedi"), e);
    }
}

/// Parses a line into `(is_task, checked, body)`.
fn parse_line(line: &str) -> (bool, bool, &str) {
    if let Some(rest) = line.strip_prefix("[x] ").or_else(|| line.strip_prefix("[X] ")) {
        (true, true, rest)
    } else if let Some(rest) = line.strip_prefix("[ ] ") {
        (true, false, rest)
    } else {
        (false, false, line)
    }
}

fn toggle_task_line(text: &str, idx: usize) -> String {
    let mut lines: Vec<String> = text.split('\n').map(|s| s.to_string()).collect();
    if let Some(line) = lines.get_mut(idx) {
        if let Some(rest) = line.strip_prefix("[ ] ") {
            *line = format!("[x] {rest}");
        } else if let Some(rest) = line.strip_prefix("[x] ").or_else(|| line.strip_prefix("[X] ")) {
            *line = format!("[ ] {rest}");
        }
    }
    lines.join("\n")
}

struct NoteView {
    hwnd: isize,
    island: Rc<RefCell<IslandGlass>>,
    popup: Option<PopupGlass>,
    focus: FocusHandle,
    data: NoteData,
    caret_on: bool,
    _blink: Option<Task<()>>,
    dark: bool,
}

impl NoteView {
    fn new(hwnd: isize, island: Rc<RefCell<IslandGlass>>, cx: &mut Context<Self>) -> Self {
        Self {
            hwnd,
            island,
            popup: None,
            focus: cx.focus_handle(),
            data: load_data(),
            caret_on: true,
            _blink: None,
            dark: true,
        }
    }

    fn start_blink(&mut self, cx: &mut Context<Self>) {
        self.caret_on = true;
        self._blink = Some(cx.spawn(async move |this, cx| {
            let mut ticks = 0u32;
            loop {
                cx.background_executor().timer(Duration::from_millis(45)).await;
                #[cfg(windows)]
                {
                    let esc = unsafe {
                        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
                        (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0
                    };
                    if esc {
                        let _ = cx.update(dismiss);
                        break;
                    }
                }
                ticks = ticks.wrapping_add(1);
                if ticks.is_multiple_of(12) {
                    if this.update(cx, |me, cx| {
                        me.caret_on = !me.caret_on;
                        cx.notify();
                    }).is_err() {
                        break;
                    }
                }
            }
        }));
    }

    fn open(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.dark = dark;
        self.data = load_data();
        if self.hwnd != 0 {
            self.popup = Some(PopupGlass::start(self.hwnd, dark));
        }
        self.start_blink(cx);
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        save_data(&self.data);
        self._blink = None;
        self.popup = None;
        cx.notify();
    }

    fn insert_task(&mut self, cx: &mut Context<Self>) {
        if !self.data.text.is_empty() && !self.data.text.ends_with('\n') {
            self.data.text.push('\n');
        }
        self.data.text.push_str("[ ] ");
        self.caret_on = true;
        save_data(&self.data);
        cx.notify();
    }

    fn push_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        if ks.key == "escape" {
            cx.defer(dismiss);
            return;
        }
        if ks.modifiers.control && ks.key.eq_ignore_ascii_case("v") {
            if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                self.data.text.push_str(&clip);
                self.caret_on = true;
                save_data(&self.data);
                cx.notify();
            }
            return;
        }
        if ks.modifiers.control && ks.key.eq_ignore_ascii_case("c") {
            rf_win::sysstatus::clipboard::copy_text_to_clipboard(&self.data.text);
            super::osd::show(super::osd::OsdKind::Done(L::Copy, "Copied EasyNote", true));
            return;
        }
        if ks.modifiers.control && ks.key.eq_ignore_ascii_case("t") {
            self.insert_task(cx);
            return;
        }
        if ks.key == "backspace" {
            self.data.text.pop();
            self.caret_on = true;
            save_data(&self.data);
            cx.notify();
            return;
        }
        if ks.key == "enter" {
            // Auto-continue checkbox list if the previous line was a task!
            let prev_is_task = self
                .data
                .text
                .rsplit('\n')
                .next()
                .is_some_and(|l| parse_line(l).0);
            if prev_is_task {
                self.data.text.push_str("\n[ ] ");
            } else {
                self.data.text.push('\n');
            }
            self.caret_on = true;
            save_data(&self.data);
            cx.notify();
            return;
        }
        if !ks.modifiers.control && !ks.modifiers.alt && !ks.modifiers.platform {
            if let Some(ch) = &ks.key_char {
                self.data.text.push_str(ch);
                self.caret_on = true;
                save_data(&self.data);
                cx.notify();
            } else if ks.key.len() == 1 {
                let s = if ks.modifiers.shift { ks.key.to_uppercase() } else { ks.key.clone() };
                self.data.text.push_str(&s);
                self.caret_on = true;
                save_data(&self.data);
                cx.notify();
            } else if ks.key == "space" {
                self.data.text.push(' ');
                self.caret_on = true;
                save_data(&self.data);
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
        let field_bg: Hsla = if dark { rgba(0xFFFFFF0E).into() } else { rgba(0x00000007).into() };
        let btn_bg: Hsla = if dark { rgba(0xFFFFFF14).into() } else { rgba(0x0000000B).into() };
        let btn_hover: Hsla = if dark { rgba(0xFFFFFF2A).into() } else { rgba(0x00000018).into() };
        let accent: Hsla = rgb(self.data.tag.hex()).into();
        let caret_col = if self.caret_on { accent } else { transparent_black() };

        let lines: Vec<String> = self.data.text.split('\n').map(|s| s.to_string()).collect();
        let last_idx = lines.len().saturating_sub(1);
        let empty = self.data.text.is_empty();
        let char_count = self.data.text.chars().count();
        let word_count = self.data.text.split_whitespace().count();
        let mut tasks_total = 0usize;
        let mut tasks_done = 0usize;
        for l in &lines {
            let (is_t, done, _) = parse_line(l);
            if is_t {
                tasks_total += 1;
                if done {
                    tasks_done += 1;
                }
            }
        }

        // Color tag swatches row
        let mut tag_row = h_flex().gap(px(5.0)).items_center();
        for t in NoteTag::ALL {
            let on = self.data.tag == t;
            let dot_col: Hsla = rgb(t.hex()).into();
            tag_row = tag_row.child(
                div()
                    .id(("note-tag", t as usize))
                    .size(px(if on { 13.0 } else { 10.0 }))
                    .rounded_full()
                    .bg(dot_col)
                    .border_1()
                    .border_color(if on { text_col } else { transparent_black() })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                        cx.stop_propagation();
                        me.data.tag = t;
                        save_data(&me.data);
                        cx.notify();
                    })),
            );
        }

        // Build editor lines with clickable checkboxes and blinking cursor on the last line
        let mut editor_lines = v_flex().w_full().gap(px(4.0));
        if empty {
            editor_lines = editor_lines.child(
                h_flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(div().w(px(2.0)).h(px(16.0)).rounded_full().bg(caret_col))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(secondary)
                            .child("Start typing or click + Task…"),
                    ),
            );
        } else {
            for (i, line) in lines.iter().enumerate() {
                let (is_task, checked, body) = parse_line(line);
                let is_last = i == last_idx;
                let body_str = body.to_string();
                let mut row = h_flex().w_full().items_start().gap(px(7.0)).min_h(px(19.0));
                if is_task {
                    row = row.child(
                        div()
                            .id(("note-chk", i))
                            .mt(px(2.0))
                            .size(px(14.5))
                            .flex_shrink_0()
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(if checked { accent } else { secondary })
                            .bg(if checked { accent } else { transparent_black() })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                cx.stop_propagation();
                                me.data.text = toggle_task_line(&me.data.text, i);
                                save_data(&me.data);
                                cx.notify();
                            }))
                            .when(checked, |d| {
                                d.child(Icon::new(L::Check).size(px(10.0)).text_color(gpui_kit::white()))
                            }),
                    );
                }
                row = row.child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .flex_wrap()
                        .text_size(px(12.2))
                        .line_height(px(17.5))
                        .text_color(if checked { secondary } else { text_col })
                        .when(checked, |d| d.line_through())
                        .child(body_str)
                        .when(is_last, |d| {
                            d.child(div().ml(px(1.5)).w(px(2.0)).h(px(15.0)).rounded_full().bg(caret_col))
                        }),
                );
                editor_lines = editor_lines.child(row);
            }
        }

        let footer_left = if tasks_total > 0 {
            format!("{tasks_done}/{tasks_total} done · {word_count}w · {}", self.data.tag.name())
        } else {
            format!("{word_count}w · {char_count}c · {}", self.data.tag.name())
        };

        v_flex()
            .id("quick-note-card")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|me, ev: &KeyDownEvent, _, cx| me.push_key(ev, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|me, _, window, cx| {
                window.focus(&me.focus, cx);
                me.caret_on = true;
                cx.notify();
            }))
            .w(px(CARD_W))
            .h(px(CARD_H))
            .p(px(14.0))
            .gap(px(9.0))
            .rounded(crate::theme::RADIUS)
            .bg(fill)
            .border_1()
            .border_color(if emperor { gold } else { Hsla { a: 0.40, ..accent } })
            .text_color(text_col)
            .child(div().w_full().h(px(2.5)).rounded_full().bg(accent))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .items_center()
                            .child(Icon::new(L::StickyNote).size(px(14.5)).text_color(accent))
                            .child(div().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).child("EasyNote")),
                    )
                    .child(tag_row)
                    .child(
                        h_flex()
                            .gap(px(3.0))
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
                                        rf_win::sysstatus::clipboard::copy_text_to_clipboard(&me.data.text);
                                        super::osd::show(super::osd::OsdKind::Done(L::Copy, "Copied EasyNote", true));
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
                                        if me.data.text.is_empty() {
                                            return;
                                        }
                                        let gone = std::mem::take(&mut me.data.text);
                                        save_data(&me.data);
                                        let note = cx.weak_entity();
                                        super::osd::offer_undo(cx, L::Trash, t!("Not silindi"), move |cx| {
                                            let _ = note.update(cx, |me, cx| {
                                                // (what was typed since stays, under the text that comes back)
                                                me.data.text = if me.data.text.is_empty() { gone } else { format!("{gone}\n{}", me.data.text) };
                                                save_data(&me.data);
                                                cx.notify();
                                            });
                                        });
                                        cx.notify();
                                    }))
                                    .child(Icon::new(L::Trash).size(px(12.0)).text_color(secondary)),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap(px(6.0))
                    .items_center()
                    .child(
                        h_flex()
                            .id("note-add-task")
                            .px(px(8.0))
                            .h(px(22.0))
                            .gap(px(4.0))
                            .rounded(px(6.0))
                            .bg(btn_bg)
                            .items_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(btn_hover))
                            .on_mouse_down(MouseButton::Left, cx.listener(|me, _, window, cx| {
                                cx.stop_propagation();
                                me.insert_task(cx);
                                window.focus(&me.focus, cx);
                            }))
                            .child(Icon::new(L::Check).size(px(11.0)).text_color(accent))
                            .child(div().text_size(px(10.5)).font_weight(FontWeight::MEDIUM).child("+ Task")),
                    )
                    .child(
                        div()
                            .text_size(px(9.5))
                            .text_color(secondary)
                            .child("Ctrl+T task · Ctrl+V paste · Ctrl+C copy"),
                    ),
            )
            .child(
                div()
                    .id("note-editor-scroll")
                    .flex_1()
                    .w_full()
                    .p(px(11.0))
                    .rounded(px(10.0))
                    .bg(field_bg)
                    .border_1()
                    .border_color(sep)
                    .overflow_y_scroll()
                    .cursor_text()
                    .child(editor_lines),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .text_size(px(9.5))
                    .text_color(secondary)
                    .child(footer_left)
                    .child("Auto-saved · Esc"),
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

#[cfg(test)]
mod tests {
    // (not `super::*`: that brings in gpui's own `test` attribute, which expands into itself and stops the build)
    use super::{parse_line, toggle_task_line};

    #[test]
    fn parses_and_toggles_checkbox_lines() {
        assert_eq!(parse_line("[ ] buy milk"), (true, false, "buy milk"));
        assert_eq!(parse_line("[x] shipped"), (true, true, "shipped"));
        assert_eq!(parse_line("plain note"), (false, false, "plain note"));
        assert_eq!(toggle_task_line("[ ] a\n[x] b", 0), "[x] a\n[x] b");
        assert_eq!(toggle_task_line("[ ] a\n[x] b", 1), "[ ] a\n[ ] b");
    }
}

#[cfg(test)]
mod storage_tests {
    use super::{NoteData, NoteTag, load_from, save_to};

    #[test]
    fn a_broken_note_is_kept_aside_and_not_written_over() {
        let dir = std::env::temp_dir().join(format!("easyshell-note-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("quick_notes.json");
        std::fs::write(&path, "{ half a no").unwrap();
        let note = load_from(&path, None);
        assert!(note.text.is_empty() && !note.read_only);
        save_to(&path, &NoteData { text: "new".into(), tag: NoteTag::Amber, read_only: false });
        let kept: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(kept.iter().any(|n| n.starts_with("quick_notes.json.bozuk-")), "{kept:?}");
        assert_eq!(load_from(&path, None).text, "new");
        save_to(&path, &NoteData { text: "lost".into(), tag: NoteTag::Amber, read_only: true });
        assert_eq!(load_from(&path, None).text, "new");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
