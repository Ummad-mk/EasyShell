//! EasyNote Scratchpad (`quick_note.rs`): floating HyperGlass quick-note window with a blinking
//! typing cursor, interactive checkboxes (`[ ]` / `[x]`), color tags, word/task counter, and JSON
//! auto-save (`%APPDATA%\rustyfiles\quick_notes.json`).

use crate::t;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::input::{InputEvent, Position, TextareaState};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde::{Deserialize, Serialize};

use super::card::{self, Card};
use super::backdrop::IslandGlass;
use super::host::{self, MonId};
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

/// A note that is not the one on the card.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
struct Page {
    text: String,
    #[serde(default)]
    tag: NoteTag,
}

/// The notes. `text` and `tag` are the one on the card (the To do widget reads it, and a file of one note reads as before).
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
struct NoteData {
    text: String,
    #[serde(default)]
    tag: NoteTag,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    before: Vec<Page>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    after: Vec<Page>,
    /// The file could not be read: nothing is written over it.
    #[serde(skip)]
    read_only: bool,
}

impl NoteData {
    fn count(&self) -> usize {
        self.before.len() + 1 + self.after.len()
    }

    fn pages(&self) -> Vec<Page> {
        let here = Page { text: self.text.clone(), tag: self.tag };
        self.before.iter().cloned().chain(std::iter::once(here)).chain(self.after.iter().cloned()).collect()
    }

    /// Puts note `at` of `pages` on the card. `pages` is not empty.
    fn show(&mut self, mut pages: Vec<Page>, at: usize) {
        let at = at.min(pages.len() - 1);
        self.after = pages.split_off(at + 1);
        let here = pages.pop().unwrap_or_default();
        (self.text, self.tag) = (here.text, here.tag);
        self.before = pages;
    }

    /// To the note before (`-1`) or after (`1`); they go round.
    fn turn(&mut self, step: i32) {
        let n = self.count() as i32;
        let at = (self.before.len() as i32 + step).rem_euclid(n) as usize;
        let pages = self.pages();
        self.show(pages, at);
    }

    /// A new empty note after the last one. An empty last note is that already.
    fn add(&mut self) {
        let mut pages = self.pages();
        if !pages.last().is_some_and(|p| p.text.is_empty()) {
            pages.push(Page { text: String::new(), tag: self.tag });
        }
        let at = pages.len() - 1;
        self.show(pages, at);
    }

    /// Takes the note on the card out (there must be another) and says where it was.
    fn remove(&mut self) -> (usize, Page) {
        let mut pages = self.pages();
        let at = self.before.len();
        let gone = pages.remove(at);
        self.show(pages, at);
        (at, gone)
    }

    fn restore(&mut self, at: usize, page: Page) {
        let mut pages = self.pages();
        let at = at.min(pages.len());
        pages.insert(at, page);
        self.show(pages, at);
    }
}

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
            return NoteData { read_only: true, ..Default::default() };
        }
    }
    let text = legacy.and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    NoteData { text, ..Default::default() }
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

/// The note's task lines as `(line number, ticked, text)`, for the To do widget. Reads the file.
pub(super) fn tasks() -> Vec<(usize, bool, String)> {
    tasks_of(&load_data().text)
}

fn tasks_of(text: &str) -> Vec<(usize, bool, String)> {
    text.split('\n')
        .enumerate()
        .filter_map(|(line, raw)| match parse_line(raw.trim_end_matches('\r')) {
            (true, ticked, body) if !body.trim().is_empty() => Some((line, ticked, body.to_string())),
            _ => None,
        })
        .collect()
}

/// The To do widget ticked a line. It is checked again: the note may have changed since the card read it.
pub(super) fn toggle_task(line: usize, expected: &str, cx: &mut App) {
    // (the open note would write its own copy over this one)
    dismiss(cx);
    let mut data = load_data();
    if tasks_of(&data.text).iter().any(|(n, _, body)| *n == line && body == expected) {
        data.text = toggle_task_line(&data.text, line);
        save_data(&data);
    }
}

struct NoteView {
    hwnd: isize,
    island: Rc<RefCell<IslandGlass>>,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    focus: FocusHandle,
    data: NoteData,
    /// The text box; made when the note is first opened.
    editor: Option<Entity<TextareaState>>,
    _editor_events: Option<Subscription>,
    /// The cursor is in the text. Off: the checklist, with its boxes to click.
    editing: bool,
    /// A button changed the text: the text box takes it at the next frame.
    stale: bool,
    _escape: Option<Task<()>>,
    dark: bool,
}

impl NoteView {
    fn new(hwnd: isize, island: Rc<RefCell<IslandGlass>>, cx: &mut Context<Self>) -> Self {
        Self {
            hwnd,
            island,
            popup: None,
            _watch: None,
            focus: cx.focus_handle(),
            data: load_data(),
            editor: None,
            _editor_events: None,
            editing: false,
            stale: false,
            _escape: None,
            dark: true,
        }
    }

    /// Escape closes the note also while another window has the keyboard.
    fn watch_escape(&mut self, cx: &mut Context<Self>) {
        self._escape = Some(cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(45)).await;
                let esc = unsafe {
                    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
                    (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0
                };
                if esc {
                    cx.update(dismiss);
                    break;
                }
            }
        }));
    }

    fn open(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        let theme_pref = host::effective_panel_theme(cx);
        let (emperor, emp_dark) = host::effective_panel_emperor(cx);
        let eff_dark = match theme_pref {
            crate::settings::ThemePref::Light | crate::settings::ThemePref::Emperor => false,
            crate::settings::ThemePref::Dark | crate::settings::ThemePref::Black | crate::settings::ThemePref::EmperorDark => true,
            _ => if emperor { emp_dark } else { dark },
        };
        self.dark = eff_dark;
        self.data = load_data();
        if self.hwnd != 0 {
            let opaque_theme = matches!(
                theme_pref,
                crate::settings::ThemePref::Black | crate::settings::ThemePref::Emperor | crate::settings::ThemePref::EmperorDark
            );
            if opaque_theme {
                self.popup = None;
                self._watch = None;
                rf_win::window::set_dark_mode(self.hwnd, eff_dark);
                rf_win::window::set_round_corners(self.hwnd);
            } else {
                rf_win::window::set_dark_mode(self.hwnd, eff_dark);
                self.popup = Some(PopupGlass::start_dock_panel(self.hwnd, eff_dark));
                self._watch = Some(glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
            }
        }
        if self.editor.is_none() {
            self.make_editor(window, cx);
        }
        self.show_note(window, cx);
        self.watch_escape(cx);
    }

    fn make_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.new(|cx| TextareaState::new(window, cx).placeholder(t!("Yazmaya başlayın veya + Görev'e tıklayın…")));
        self._editor_events = Some(cx.subscribe_in(&editor, window, |me, editor, ev: &InputEvent, window, cx| {
            if let InputEvent::Change = ev {
                me.typed(editor.clone(), window, cx);
            }
        }));
        self.editor = Some(editor);
    }

    /// The note on the card: a note with tasks opens as a checklist, any other with the cursor in its text.
    fn show_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stale = true;
        if self.data.text.split('\n').any(|l| parse_line(l).0) {
            self.editing = false;
            window.focus(&self.focus, cx);
        } else {
            self.edit(None, window, cx);
        }
        cx.notify();
    }

    /// Another note is now on the card: it gets a text box of its own, so that Ctrl+Z cannot bring the other note's text into it.
    fn turned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        save_data(&self.data);
        self.make_editor(window, cx);
        self.show_note(window, cx);
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        save_data(&self.data);
        self._escape = None;
        self._watch = None;
        self.popup = None;
        cx.notify();
    }

    /// Puts the cursor at the end of `line` (the last one when not said).
    fn edit(&mut self, line: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else { return };
        self.editing = true;
        self.stale = false;
        let text = self.data.text.clone();
        let line = line.unwrap_or_else(|| text.matches('\n').count());
        editor.update(cx, |s, cx| {
            if s.value() != text {
                s.set_value(text, window, cx);
            }
            s.set_cursor_position(Position { line: line as u32, character: u32::MAX }, window, cx);
        });
        cx.notify();
    }

    fn typed(&mut self, editor: Entity<TextareaState>, window: &mut Window, cx: &mut Context<Self>) {
        let value = editor.read(cx).value().to_string();
        if value == self.data.text {
            return;
        }
        let next_task = starts_a_task_line(&self.data.text, &value, editor.read(cx).cursor());
        self.data.text = value;
        if next_task {
            editor.update(cx, |s, cx| s.insert("[ ] ", window, cx));
        }
        save_data(&self.data);
        cx.notify();
    }

    fn insert_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.data.text.is_empty() && !self.data.text.ends_with('\n') {
            self.data.text.push('\n');
            self.data.text.push('\n');
        }
        self.data.text.push_str("[ ] ");
        save_data(&self.data);
        self.edit(None, window, cx);
    }

    /// Keys that reach the card itself; while the cursor is in the text, typing, copy and paste are the text box's own.
    fn push_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        if ks.key == "escape" {
            cx.defer(dismiss);
            return;
        }
        if ks.modifiers.control && ks.key.eq_ignore_ascii_case("t") {
            self.insert_task(window, cx);
            return;
        }
        if ks.modifiers.control && ks.key.eq_ignore_ascii_case("n") {
            self.data.add();
            self.turned(window, cx);
            return;
        }
        if ks.modifiers.control && matches!(ks.key.as_str(), "pageup" | "pagedown") {
            self.data.turn(if ks.key == "pageup" { -1 } else { 1 });
            self.turned(window, cx);
            return;
        }
        if self.editing {
            return;
        }
        if ks.modifiers.control && ks.key.eq_ignore_ascii_case("c") {
            rf_win::sysstatus::clipboard::copy_text_to_clipboard(&self.data.text);
            super::osd::show(super::osd::OsdKind::Done(L::Copy, t!("EasyNote kopyalandı"), true));
            return;
        }
        let added = if ks.modifiers.control && ks.key.eq_ignore_ascii_case("v") {
            cx.read_from_clipboard().and_then(|c| c.text())
        } else if ks.modifiers.control || ks.modifiers.alt || ks.modifiers.platform {
            None
        } else if ks.key == "enter" {
            Some("\n".to_string())
        } else {
            ks.key_char.clone()
        };
        if let Some(added) = added {
            cx.stop_propagation();
            self.data.text.push_str(&added);
            save_data(&self.data);
            self.edit(None, window, cx);
        }
    }
}

/// `new` is `old` with an Enter typed at `cursor`, at the end of a task's line: the next line starts as a task too.
fn starts_a_task_line(old: &str, new: &str, cursor: usize) -> bool {
    let Some(at) = cursor.checked_sub(1) else { return false };
    new.len() == old.len() + 1
        && new.as_bytes().get(at) == Some(&b'\n')
        && old.as_bytes().get(..at) == new.as_bytes().get(..at)
        && old.as_bytes().get(at..) == new.as_bytes().get(cursor..)
        && parse_line(new[..at].rsplit('\n').next().unwrap_or_default()).0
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
        let op = host::effective_panel_opacity(cx);
        let fill: Hsla = match theme_pref {
            crate::settings::ThemePref::Black => rgb(0x000000).into(),
            crate::settings::ThemePref::Emperor => rgb(0xFFFFFF).into(),
            crate::settings::ThemePref::EmperorDark => rgb(0x09090B).into(),
            crate::settings::ThemePref::Translucent => {
                let (c, a) = match (dark, fallback) {
                    (true, true) => (0x16181D, (op + 0.25).clamp(0.42, 0.85)),
                    (false, true) => (0xF4F6FA, (op + 0.28).clamp(0.46, 0.88)),
                    (true, false) => (0x121418, (op * 0.52).clamp(0.08, 0.42)),
                    (false, false) => (0xFFFFFF, (op * 0.68).clamp(0.14, 0.55)),
                };
                Hsla { a, ..rgb(c).into() }
            }
            crate::settings::ThemePref::Acrylic => {
                let (c, a) = match (dark, fallback) {
                    (true, true) => (0x1C1F26, (op + 0.38).clamp(0.55, 0.90)),
                    (false, true) => (0xF6F8FC, (op + 0.42).clamp(0.60, 0.92)),
                    (true, false) => (0x14161C, (op * 0.62).clamp(0.12, 0.50)),
                    (false, false) => (0xFFFFFF, (op * 0.85).clamp(0.20, 0.65)),
                };
                Hsla { a, ..rgb(c).into() }
            }
            _ => glass_watch::dock_panel_fill(dark, fallback),
        };
        let gold: Hsla = rgb(super::look::EMPEROR_GOLD).into();
        let text_col = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let sep = if emperor { Hsla { a: 0.45, ..gold } } else { pal.separator().hsla() };
        let is_glassy = matches!(
            theme_pref,
            crate::settings::ThemePref::System | crate::settings::ThemePref::Light | crate::settings::ThemePref::Dark | crate::settings::ThemePref::Translucent | crate::settings::ThemePref::Acrylic
        ) && !emperor;
        let field_bg: Hsla = if is_glassy && !fallback {
            if dark { rgba(0xFFFFFF0B).into() } else { rgba(0x00000006).into() }
        } else if dark {
            rgba(0xFFFFFF0F).into()
        } else {
            rgba(0x00000008).into()
        };
        let accent: Hsla = rgb(self.data.tag.hex()).into();
        let card_border: Hsla = if emperor {
            gold
        } else if theme_pref == crate::settings::ThemePref::Black {
            rgba(0xFFFFFF24).into()
        } else if is_glassy {
            if dark { rgba(0xFFFFFF2E).into() } else { rgba(0x0000001C).into() }
        } else {
            Hsla { a: 0.40, ..accent }
        };
        let (btn_bg, btn_hover) = card::buttons(dark);
        if std::mem::take(&mut self.stale)
            && let Some(editor) = self.editor.clone()
        {
            let text = self.data.text.clone();
            editor.update(cx, |s, cx| {
                if s.value() != text {
                    s.set_value(text, window, cx);
                }
            });
        }

        let lines: Vec<String> = self.data.text.split('\n').map(|s| s.to_string()).collect();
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

        // The checklist: the note's lines, its task boxes to click (shown while the cursor is not in the text)
        let mut editor_lines = v_flex().w_full().gap(px(4.0));
        if !self.editing {
            for (i, line) in lines.iter().enumerate() {
                let (is_task, checked, body) = parse_line(line);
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
                                me.stale = true;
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
                        .id(("note-line", i))
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .flex_wrap()
                        .text_size(px(12.2))
                        .line_height(px(17.5))
                        .text_color(if checked { secondary } else { text_col })
                        .when(checked, |d| d.line_through())
                        .cursor_text()
                        .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, window, cx| {
                            cx.stop_propagation();
                            me.edit(Some(i), window, cx);
                        }))
                        .child(body_str),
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
            .on_key_down(cx.listener(|me, ev: &KeyDownEvent, window, cx| me.push_key(ev, window, cx)))
            .w(px(CARD_W))
            .h(px(CARD_H))
            .p(px(14.0))
            .gap(px(9.0))
            .rounded(crate::theme::RADIUS)
            .bg(fill)
            .border_1()
            .border_color(card_border)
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
                                        super::osd::show(super::osd::OsdKind::Done(L::Copy, t!("EasyNote kopyalandı"), true));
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
                                    .on_mouse_down(MouseButton::Left, cx.listener(|me, _, window, cx| {
                                        // one of several notes goes as a whole
                                        if me.data.count() > 1 {
                                            let empty = me.data.text.is_empty();
                                            let (at, gone) = me.data.remove();
                                            me.turned(window, cx);
                                            if !empty {
                                                let note = cx.entity().downgrade();
                                                let window = window.window_handle();
                                                super::osd::offer_undo(cx, L::Trash, t!("Not silindi"), move |cx| {
                                                    let _ = window.update(cx, |_, window, cx| {
                                                        let _ = note.update(cx, |me, cx| {
                                                            me.data.restore(at, gone);
                                                            me.turned(window, cx);
                                                        });
                                                    });
                                                });
                                            }
                                            return;
                                        }
                                        if me.data.text.is_empty() {
                                            return;
                                        }
                                        let gone = std::mem::take(&mut me.data.text);
                                        save_data(&me.data);
                                        (me.stale, me.editing) = (true, true);
                                        let note = cx.weak_entity();
                                        super::osd::offer_undo(cx, L::Trash, t!("Not silindi"), move |cx| {
                                            let _ = note.update(cx, |me, cx| {
                                                // (what was typed since stays, under the text that comes back)
                                                me.data.text = if me.data.text.is_empty() { gone } else { format!("{gone}\n{}", me.data.text) };
                                                me.stale = true;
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
                                me.insert_task(window, cx);
                            }))
                            .child(Icon::new(L::Check).size(px(11.0)).text_color(accent))
                            .child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).child("+ Task")),
                    )
                    .child(div().flex_1())
                    .child({
                        let turner = |id: &'static str, icon: L, tip: &'static str| {
                            div()
                                .id(id)
                                .size(px(22.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| s.bg(btn_hover))
                                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx))
                                .child(Icon::new(icon).size(px(12.0)).text_color(secondary))
                        };
                        let many = self.data.count() > 1;
                        h_flex()
                            .gap(px(2.0))
                            .items_center()
                            .when(many, |d| {
                                d.child(turner("note-prev", L::ChevronLeft, t!("Önceki not (Ctrl+PgUp)")).on_mouse_down(MouseButton::Left, cx.listener(|me, _, window, cx| {
                                    cx.stop_propagation();
                                    me.data.turn(-1);
                                    me.turned(window, cx);
                                })))
                                .child(div().text_size(px(11.0)).text_color(secondary).child(format!("{}/{}", self.data.before.len() + 1, self.data.count())))
                                .child(turner("note-next", L::ChevronRight, t!("Sonraki not (Ctrl+PgDn)")).on_mouse_down(MouseButton::Left, cx.listener(|me, _, window, cx| {
                                    cx.stop_propagation();
                                    me.data.turn(1);
                                    me.turned(window, cx);
                                })))
                            })
                            .child(turner("note-new", L::Plus, t!("Yeni not (Ctrl+N)")).on_mouse_down(MouseButton::Left, cx.listener(|me, _, window, cx| {
                                cx.stop_propagation();
                                me.data.add();
                                me.turned(window, cx);
                            })))
                    }),
            )
            .child(
                div()
                    .id("note-editor-scroll")
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .p(px(11.0))
                    .rounded(px(10.0))
                    .bg(field_bg)
                    .border_1()
                    .border_color(sep)
                    .cursor_text()
                    .map(|d| match self.editor.as_ref().filter(|_| self.editing) {
                        Some(editor) => d.child(crate::text_menu::textarea(editor).appearance(false).bordered(false).h(relative(1.0)).text_size(px(12.2)).text_color(text_col)),
                        None => d
                            .overflow_y_scroll()
                            .on_mouse_down(MouseButton::Left, cx.listener(|me, _, window, cx| me.edit(None, window, cx)))
                            .child(editor_lines),
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .text_size(px(11.0))
                    .text_color(secondary)
                    .child(footer_left)
                    .child(t!("Kendiliğinden kaydedildi · Esc")),
            )
            .map(|el| card::appear::<NoteView>(el, cx))
    }
}

pub fn toggle(mon: MonId, cx: &mut App) {
    card::toggle::<NoteView>(mon, cx);
}

pub fn dismiss(cx: &mut App) {
    card::dismiss::<NoteView>(cx);
}

impl Card for NoteView {
    const SIZE: (f32, f32) = (CARD_W, CARD_H);
    const TYPES: bool = true;
    fn make(hwnd: isize, island: Rc<RefCell<IslandGlass>>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new(hwnd, island, cx)
    }
    fn opened(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open(dark, window, cx);
    }
    fn closed(&mut self, cx: &mut Context<Self>) {
        self.close(cx);
    }
}

#[cfg(test)]
mod tests {
    // (not `super::*`: that brings in gpui's own `test` attribute, which expands into itself and stops the build)
    use super::{parse_line, starts_a_task_line, tasks_of, toggle_task_line};

    #[test]
    fn the_to_do_widget_reads_the_task_lines() {
        let tasks = tasks_of("Shopping\n[ ] milk\n[x] bread\n[ ] \nplain");
        assert_eq!(tasks, [(1, false, "milk".to_string()), (2, true, "bread".to_string())]);
    }

    #[test]
    fn enter_at_the_end_of_a_task_starts_the_next_one() {
        assert!(starts_a_task_line("[ ] a", "[ ] a\n", 6));
        assert!(starts_a_task_line("[x] a\nplain", "[x] a\n\nplain", 6));
        assert!(!starts_a_task_line("plain", "plain\n", 6), "no task line");
        assert!(!starts_a_task_line("[ ] a", "[ ] ab", 6), "not an Enter");
        assert!(!starts_a_task_line("[ ] a", "x\n[ ] a", 2), "not in a task line");
    }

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
    use super::{NoteData, NoteTag, Page, load_from, save_to};

    #[test]
    fn notes_are_added_turned_removed_and_brought_back() {
        let mut d = NoteData { text: "one".into(), ..Default::default() };
        d.add();
        assert_eq!((d.text.as_str(), d.count()), ("", 2));
        d.add();
        assert_eq!(d.count(), 2, "an empty last note is the new one already");
        d.text = "two".into();
        d.add();
        d.text = "three".into();
        d.turn(1);
        assert_eq!(d.text, "one", "round to the first");
        d.turn(1);
        let (at, gone) = d.remove();
        assert_eq!((at, gone.text.as_str(), d.text.as_str(), d.count()), (1, "two", "three", 2));
        d.restore(at, gone);
        assert_eq!(d.pages(), ["one", "two", "three"].map(|t| Page { text: t.into(), tag: NoteTag::Amber }));
        assert_eq!(d.text, "two");
        let file = serde_json::to_string(&d).unwrap();
        assert_eq!(serde_json::from_str::<NoteData>(&file).unwrap().pages(), d.pages());
    }

    #[test]
    fn a_broken_note_is_kept_aside_and_not_written_over() {
        let dir = std::env::temp_dir().join(format!("easyshell-note-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("quick_notes.json");
        std::fs::write(&path, "{ half a no").unwrap();
        let note = load_from(&path, None);
        assert!(note.text.is_empty() && !note.read_only);
        save_to(&path, &NoteData { text: "new".into(), ..Default::default() });
        let kept: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(kept.iter().any(|n| n.starts_with("quick_notes.json.bozuk-")), "{kept:?}");
        assert_eq!(load_from(&path, None).text, "new");
        save_to(&path, &NoteData { text: "lost".into(), read_only: true, ..Default::default() });
        assert_eq!(load_from(&path, None).text, "new");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
