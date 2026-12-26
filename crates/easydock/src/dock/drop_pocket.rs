//! EasyPocket Staging Shelf (`drop_pocket.rs`): floating HyperGlass pocket triggered from EasyBar
//! where users can drag & drop files (`ExternalPaths`) to stage across windows and drag any staged
//! file (or all staged files at once) back out to any folder to **COPY** (`DROPEFFECT_COPY` only —
//! never cut/move). Originals remain safely staged in EasyPocket.

use crate::t;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::layout::Rect;

use super::backdrop::IslandGlass;
use super::host::{self, Kind, MonId};
use super::popup_win;
use crate::glass_watch::{self, PopupGlass};

const CARD_W: f32 = 332.0;
const CARD_H: f32 = 368.0;
const DRAG_THRESHOLD_PX: f32 = 5.0;
const MAX_ITEMS: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagedItem {
    pub id: u64,
    pub title: String,
    pub detail: String,
    pub path: Option<PathBuf>,
}

#[derive(Default)]
pub struct PocketStore {
    items: Vec<StagedItem>,
    next_id: u64,
}

impl PocketStore {
    /// Stages `paths`, newest first. Says whether the limit pushed older items out.
    pub fn add_paths(&mut self, paths: &[PathBuf]) -> bool {
        for p in paths {
            if self.items.iter().any(|i| i.path.as_ref() == Some(p)) {
                continue;
            }
            self.next_id += 1;
            let title = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string());
            let detail = p.parent().map(|d| d.display().to_string()).unwrap_or_default();
            self.items.insert(0, StagedItem { id: self.next_id, title, detail, path: Some(p.clone()) });
        }
        let over = self.items.len() > MAX_ITEMS;
        self.items.truncate(MAX_ITEMS);
        over
    }

    /// The staged files, one path each, to be kept for the next start.
    fn save(&self, file: &std::path::Path) {
        let written = serde_json::to_string(&self.file_paths())
            .map_err(std::io::Error::from)
            .and_then(|raw| rf_core::write_atomic(file, raw.as_bytes()));
        if let Err(e) = written {
            log::warn!("easypocket: could not be saved: {e}");
        }
    }

    fn load(file: &std::path::Path) -> PocketStore {
        let paths: Vec<PathBuf> = rf_core::read_config(file).ok().and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
        let mut store = PocketStore::default();
        // (added one by one from the oldest, so that they stand in the order they were in)
        for p in paths.into_iter().rev() {
            store.add_paths(&[p]);
        }
        store
    }

    pub fn add_text(&mut self, text: String) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        self.next_id += 1;
        let title: String = trimmed.lines().next().unwrap_or("").chars().take(60).collect();
        self.items.insert(0, StagedItem {
            id: self.next_id,
            title,
            detail: format!("Text · {} chars", trimmed.chars().count()),
            path: None,
        });
        self.items.truncate(MAX_ITEMS);
    }

    pub fn remove(&mut self, id: u64) {
        self.items.retain(|i| i.id != id);
    }

    pub fn clear(&mut self) -> Vec<StagedItem> {
        std::mem::take(&mut self.items)
    }

    /// Puts cleared items back, after what was dropped in since.
    pub fn restore(&mut self, gone: Vec<StagedItem>) {
        self.items.extend(gone);
        self.items.truncate(MAX_ITEMS);
    }

    pub fn items(&self) -> &[StagedItem] {
        &self.items
    }

    pub fn file_paths(&self) -> Vec<PathBuf> {
        self.items.iter().filter_map(|i| i.path.clone()).collect()
    }
}

/// Pure distance check for initiating a copy-out OLE drag from EasyPocket.
pub(crate) fn drag_crossed(from: (f32, f32), to: (f32, f32)) -> bool {
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    (dx * dx + dy * dy).sqrt() >= DRAG_THRESHOLD_PX
}

/// What is staged: kept while EasyShell runs and written to a file at every change.
struct Pocket(PocketStore);

impl Global for Pocket {}

fn pocket_file() -> Option<PathBuf> {
    let dir = dirs::config_dir()?.join("rustyfiles");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("pocket.json"))
}

fn pocket(cx: &mut App) -> &PocketStore {
    if !cx.has_global::<Pocket>() {
        cx.set_global(Pocket(pocket_file().map(|f| PocketStore::load(&f)).unwrap_or_default()));
    }
    &cx.global::<Pocket>().0
}

fn change<R>(cx: &mut App, f: impl FnOnce(&mut PocketStore) -> R) -> R {
    pocket(cx);
    let store = &mut cx.global_mut::<Pocket>().0;
    let out = f(store);
    if let Some(file) = pocket_file() {
        store.save(&file);
    }
    cx.refresh_windows();
    out
}

/// Stages dropped files (on the card or on the bar's button), and says so when the limit pushed some out.
pub fn stage(paths: &[PathBuf], cx: &mut App) -> bool {
    let over = change(cx, |s| s.add_paths(paths));
    if over {
        super::osd::failed(t!("EasyPocket dolu"), t!("en eskiler çıkarıldı (en çok 24)"));
    }
    !over
}

struct PocketHost {
    handle: WindowHandle<PocketView>,
    shown: bool,
}

impl Global for PocketHost {}

struct PocketPress {
    id: Option<u64>,
    origin: (f32, f32),
    paths: Vec<PathBuf>,
    fallback_text: Option<String>,
}

struct PocketView {
    hwnd: isize,
    island: Rc<RefCell<IslandGlass>>,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    open: bool,
    press: Option<PocketPress>,
    dragging: bool,
    focus: FocusHandle,
    _esc_task: Option<Task<()>>,
}

impl PocketView {
    fn new(hwnd: isize, island: Rc<RefCell<IslandGlass>>, cx: &mut Context<Self>) -> Self {
        Self {
            hwnd,
            island,
            popup: None,
            _watch: None,
            open: false,
            press: None,
            dragging: false,
            focus: cx.focus_handle(),
            _esc_task: None,
        }
    }

    fn open(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.open = true;
        if self.popup.is_none() && self.hwnd != 0 {
            self.popup = Some(PopupGlass::start_dock_panel(self.hwnd, dark));
            self._watch = Some(glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
        }
        // Poll VK_ESCAPE while open because popup_win uses focus: false (non-activating window).
        self._esc_task = Some(cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(40)).await;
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
            }
        }));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.press = None;
        self.dragging = false;
        self._esc_task = None;
        self._watch = None;
        self.popup = None;
        cx.notify();
    }

    fn start_copy_drag(&mut self, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.dragging || files.is_empty() {
            return;
        }
        let existing: Vec<PathBuf> = files.into_iter().filter(|p| p.exists()).collect();
        if existing.is_empty() {
            super::osd::show(super::osd::OsdKind::Done(L::Copy, "File Not Found", false));
            return;
        }
        self.dragging = true;
        self.press = None;
        let ui_thread = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        unsafe {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
        }
        let count = existing.len();
        let (tx, rx) = futures::channel::oneshot::channel::<Result<u32, String>>();
        rf_win::sta::run_drag(move |owner| {
            let done = rf_win::dnd::drag_out_strict_copy(owner, ui_thread, &existing)
                .map(|effect| effect.0)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(done);
        });
        cx.spawn(async move |this, cx| {
            let res = rx.await;
            let _ = this.update(cx, |me, cx| {
                me.dragging = false;
                if let Ok(Ok(effect)) = res {
                    if (effect & 1) != 0 {
                        let msg = if count == 1 {
                            "Copied from EasyPocket"
                        } else {
                            "Copied Files from EasyPocket"
                        };
                        super::osd::show(super::osd::OsdKind::Done(L::Copy, msg, true));
                    }
                } else if let Ok(Err(e)) = res {
                    log::warn!("easypocket copy drag failed: {e}");
                    super::osd::show(super::osd::OsdKind::Done(L::Copy, "Copy Drag Failed", false));
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for PocketView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().size_full().into_any_element();
        }
        let theme_pref = host::effective_panel_theme(cx);
        let opacity = host::effective_panel_opacity(cx);
        let (emperor, emp_dark) = host::effective_panel_emperor(cx);
        let (pal, _) = host::frame_palette_raw(&self.island, window);
        let pal = match theme_pref {
            crate::settings::ThemePref::Light | crate::settings::ThemePref::Emperor => super::look::Palette { mix: 1.0 },
            crate::settings::ThemePref::Dark | crate::settings::ThemePref::Black | crate::settings::ThemePref::EmperorDark => super::look::Palette { mix: 0.0 },
            _ => if emperor {
                super::look::Palette { mix: if emp_dark { 0.0 } else { 1.0 } }
            } else {
                pal
            },
        };
        let dark = match theme_pref {
            crate::settings::ThemePref::Light | crate::settings::ThemePref::Emperor => false,
            crate::settings::ThemePref::Dark | crate::settings::ThemePref::Black | crate::settings::ThemePref::EmperorDark => true,
            _ => if emperor { emp_dark } else { pal.mix < 0.5 },
        };
        let theme = match theme_pref {
            crate::settings::ThemePref::Emperor => crate::theme::Palette::emperor(),
            crate::settings::ThemePref::EmperorDark => crate::theme::Palette::emperor_dark(),
            crate::settings::ThemePref::Black => crate::theme::Palette::black(),
            crate::settings::ThemePref::Light => crate::theme::Palette::light(),
            crate::settings::ThemePref::Dark => crate::theme::Palette::dark(),
            crate::settings::ThemePref::Translucent => crate::theme::Palette::translucent(dark, opacity),
            crate::settings::ThemePref::Acrylic => crate::theme::Palette::acrylic(dark, opacity),
            crate::settings::ThemePref::System => if dark { crate::theme::Palette::dark() } else { crate::theme::Palette::light() },
        };
        let fallback = self.popup.as_ref().is_none_or(|g| g.fallback());
        let fill: Hsla = match theme_pref {
            crate::settings::ThemePref::Black => gpui_kit::rgb(0x000000).into(),
            crate::settings::ThemePref::Emperor => gpui_kit::rgb(0xFFFFFF).into(),
            crate::settings::ThemePref::EmperorDark => gpui_kit::rgb(0x09090B).into(),
            _ => glass_watch::dock_panel_fill(dark, fallback),
        };
        let gold: Hsla = rgb(super::look::EMPEROR_GOLD).into();
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let field: Hsla = if dark { rgba(0xFFFFFF12).into() } else { rgba(0x00000009).into() };
        let btn_bg: Hsla = if dark { rgba(0xFFFFFF18).into() } else { rgba(0x0000000E).into() };
        let btn_hover: Hsla = if dark { rgba(0xFFFFFF30).into() } else { rgba(0x0000001C).into() };
        let row_hover: Hsla = if dark { rgba(0xFFFFFF22).into() } else { rgba(0x00000014).into() };
        let drop_hover: Hsla = if dark { rgba(0xFFFFFF1E).into() } else { rgba(0x00000010).into() };
        let sep = if emperor { Hsla { a: 0.45, ..gold } } else { pal.separator().hsla() };
        let sep_soft = Hsla { a: (sep.a * 0.60).clamp(0.08, 0.30), ..sep };
        let accent: Hsla = if emperor { gold } else { theme.accent };
        let del_hover_bg: Hsla = rgba(0xEF444434).into();
        let del_hover_fg: Hsla = rgb(0xF87171).into();

        let store = pocket(cx);
        let items = store.items().to_vec();
        let all_files = store.file_paths();
        let file_count = all_files.len();
        let dragging = self.dragging;

        v_flex()
            .id("drop-pocket-card")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    cx.defer(dismiss);
                }
            }))
            .w(px(CARD_W))
            .h(px(CARD_H))
            .p(px(14.0))
            .gap(px(9.0))
            .rounded(crate::theme::RADIUS)
            .bg(fill)
            .border_1()
            .border_color(if emperor { gold } else { sep })
            .text_color(text)
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(accent).bg(drop_hover))
            .on_drop(cx.listener(|_, paths: &ExternalPaths, _, cx| {
                stage(paths.paths(), cx);
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|me, ev: &MouseMoveEvent, _, cx| {
                if ev.pressed_button != Some(MouseButton::Left) || me.dragging {
                    if ev.pressed_button.is_none() {
                        me.press = None;
                    }
                    return;
                }
                let pt = (f32::from(ev.position.x), f32::from(ev.position.y));
                let should_drag = me.press.as_ref().is_some_and(|p| !p.paths.is_empty() && drag_crossed(p.origin, pt));
                if should_drag {
                    if let Some(p) = me.press.take() {
                        me.start_copy_drag(p.paths, cx);
                    }
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|me, _, _, _| {
                if !me.dragging {
                    if let Some(p) = me.press.take() {
                        if p.id.is_some() {
                            if let Some(first) = p.paths.first() {
                                super::actions::open_in_explorer(first, true);
                            } else if let Some(txt) = p.fallback_text {
                                rf_win::sysstatus::clipboard::copy_text_to_clipboard(&txt);
                                super::osd::show(super::osd::OsdKind::Done(L::Copy, "Copied from EasyPocket", true));
                            }
                        }
                    }
                }
            }))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .items_center()
                            .child(Icon::new(L::FolderOpen).size(px(15.0)).text_color(accent))
                            .child(div().text_sm().font_weight(FontWeight::BOLD).child("EasyPocket"))
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.5))
                                    .rounded_full()
                                    .bg(field)
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(secondary)
                                    .child(format!("{} staged", items.len())),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap(px(5.0))
                            .items_center()
                            .when(file_count >= 2, |d| {
                                let files_drag = all_files.clone();
                                d.child(
                                    h_flex()
                                        .id("dp-drag-all")
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .gap(px(4.0))
                                        .items_center()
                                        .rounded_full()
                                        .bg(Hsla { a: 0.16, ..accent })
                                        .border_1()
                                        .border_color(Hsla { a: 0.35, ..accent })
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(accent)
                                        .cursor_grab()
                                        .hover(move |s| s.bg(Hsla { a: 0.30, ..accent }).border_color(accent))
                                        .on_mouse_down(MouseButton::Left, cx.listener(move |me, ev: &MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            me.press = Some(PocketPress {
                                                id: None,
                                                origin: (f32::from(ev.position.x), f32::from(ev.position.y)),
                                                paths: files_drag.clone(),
                                                fallback_text: None,
                                            });
                                        }))
                                        .child(Icon::new(L::Copy).size(px(10.0)).text_color(accent))
                                        .child("Drag All"),
                                )
                            })
                            .when(!items.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("dp-clear")
                                        .px(px(9.0))
                                        .py(px(3.0))
                                        .rounded_full()
                                        .bg(btn_bg)
                                        .border_1()
                                        .border_color(sep_soft)
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(secondary)
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(btn_hover).border_color(sep).text_color(text))
                                        .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| {
                                            cx.stop_propagation();
                                            let gone = change(cx, PocketStore::clear);
                                            super::osd::offer_undo(cx, L::Trash, t!("Cep boşaltıldı"), move |cx| {
                                                change(cx, |s| s.restore(gone));
                                            });
                                            cx.notify();
                                        }))
                                        .child("Clear"),
                                )
                            }),
                    ),
            )
            .child(
                v_flex()
                    .id("dp-drop-zone")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .gap(px(6.0))
                    .when(items.is_empty(), |d| {
                        d.child(
                            v_flex()
                                .flex_1()
                                .items_center()
                                .justify_center()
                                .py(px(52.0))
                                .px(px(16.0))
                                .gap(px(7.0))
                                .rounded(px(11.0))
                                .bg(field)
                                .border_1()
                                .border_color(sep_soft)
                                .child(Icon::new(L::Download).size(px(22.0)).text_color(accent))
                                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child("Drop files or folders here"))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(secondary)
                                        .child("Drag out to any folder to copy — never cuts"),
                                ),
                        )
                    })
                    .children(items.into_iter().map(|it| {
                        let id = it.id;
                        let is_file = it.path.is_some();
                        let drag_paths = it.path.clone().into_iter().collect::<Vec<_>>();
                        let copy_val = it.path.as_ref().map_or_else(|| it.title.clone(), |p| p.display().to_string());
                        h_flex()
                            .id(("dp-item", id as usize))
                            .w_full()
                            .p(px(8.0))
                            .gap(px(8.0))
                            .items_center()
                            .rounded(px(10.0))
                            .bg(field)
                            .border_1()
                            .border_color(sep_soft)
                            .when(is_file, |d| d.cursor_grab())
                            .when(!is_file, |d| d.cursor_pointer())
                            .hover(move |s| s.bg(row_hover).border_color(Hsla { a: 0.55, ..accent }))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |me, ev: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                me.press = Some(PocketPress {
                                    id: Some(id),
                                    origin: (f32::from(ev.position.x), f32::from(ev.position.y)),
                                    paths: drag_paths.clone(),
                                    fallback_text: Some(copy_val.clone()),
                                });
                            }))
                            .child(
                                div()
                                    .size(px(28.0))
                                    .flex_shrink_0()
                                    .rounded(px(7.0))
                                    .bg(Hsla { a: 0.14, ..accent })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(Icon::new(if is_file { L::FileText } else { L::Copy }).size(px(14.0)).text_color(accent)),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(1.5))
                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).truncate().child(it.title))
                                    .child(div().text_size(px(11.0)).text_color(secondary).truncate().child(it.detail)),
                            )
                            .when(is_file, |d| {
                                d.child(
                                    div()
                                        .px(px(5.0))
                                        .py(px(1.5))
                                        .rounded(px(4.5))
                                        .bg(Hsla { a: 0.10, ..accent })
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(accent)
                                        .child("COPY"),
                                )
                            })
                            .child(
                                div()
                                    .id(("dp-del", id as usize))
                                    .size(px(22.0))
                                    .flex_shrink_0()
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(secondary)
                                    .hover(move |s| s.bg(del_hover_bg).text_color(del_hover_fg))
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                        cx.stop_propagation();
                                        me.press = None;
                                        change(cx, |s| s.remove(id));
                                        cx.notify();
                                    }))
                                    .child(Icon::new(L::X).size(px(11.0))),
                            )
                    })),
            )
            .when(file_count > 0, |d| {
                d.child(
                    h_flex()
                        .w_full()
                        .pt(px(6.0))
                        .border_t_1()
                        .border_color(sep_soft)
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .gap(px(5.0))
                                .items_center()
                                .child(Icon::new(L::Copy).size(px(10.5)).text_color(accent))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(secondary)
                                        .child(if dragging {
                                            "Drop into any folder to copy..."
                                        } else {
                                            "Drag to any folder to copy · click to reveal"
                                        }),
                                ),
                        ),
                )
            })
            .into_any_element()
    }
}

pub fn is_open(cx: &App) -> bool {
    cx.try_global::<PocketHost>().is_some_and(|s| s.shown)
}

pub fn toggle(mon: MonId, cx: &mut App) {
    if cx.try_global::<PocketHost>().is_some_and(|s| s.shown) {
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

    if !cx.has_global::<PocketHost>() {
        let Some(island) = host::island_glass(Kind::Right, cx) else { return };
        let Some(handle) = popup_win::open_hidden(
            (CARD_W, CARD_H),
            cx.primary_display().map(|d| d.id()),
            r,
            scale,
            dismiss,
            free,
            move |window, cx| PocketView::new(crate::look::window::hwnd_of(window), island, cx),
            cx,
        ) else {
            return;
        };
        cx.set_global(PocketHost { handle, shown: false });
    }
    let handle = cx.global::<PocketHost>().handle;
    let _ = handle.update(cx, |v, window, cx| {
        v.open(dark, cx);
        window.focus(&v.focus, cx);
    });
    cx.global_mut::<PocketHost>().shown = true;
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
    if !cx.try_global::<PocketHost>().is_some_and(|s| s.shown) {
        return;
    }
    let handle = cx.global::<PocketHost>().handle;
    let _ = handle.update(cx, |v, _, cx| v.close(cx));
    cx.global_mut::<PocketHost>().shown = false;
    cx.refresh_windows();
    let hwnd = handle.update(cx, |_, window, _| crate::look::window::hwnd_of(window)).unwrap_or(0);
    if hwnd != 0 {
        host::on_message_loop(cx, move || rf_win::dock::island::set_visible(hwnd, false));
    }
}

/// Unused for a while (`popup_win`): the window goes until the next click.
fn free(_: isize, cx: &mut App) {
    if !cx.try_global::<PocketHost>().is_some_and(|s| s.shown) {
        stop(cx);
    }
}

pub fn stop(cx: &mut App) {
    if cx.has_global::<PocketHost>() {
        let s = cx.remove_global::<PocketHost>();
        let _ = s.handle.update(cx, |_, window, _| window.remove_window());
    }
}

pub fn window_ids(cx: &App) -> Vec<WindowId> {
    cx.try_global::<PocketHost>().map(|s| vec![s.handle.window_id()]).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{PocketStore, drag_crossed};

    #[test]
    fn staged_files_are_kept_in_order_and_the_limit_is_said() {
        let file = std::env::temp_dir().join(format!("easyshell-pocket-{}.json", std::process::id()));
        let mut s = PocketStore::default();
        let paths: Vec<std::path::PathBuf> = (0..24).map(|i| format!(r"C:\x\{i}.txt").into()).collect();
        assert!(!s.add_paths(&paths), "24 fit");
        assert!(s.add_paths(&[r"C:\x\new.txt".into()]), "one more pushes the oldest out");
        s.save(&file);
        assert_eq!(PocketStore::load(&file).file_paths(), s.file_paths());
        let _ = std::fs::remove_file(&file);
        assert!(PocketStore::load(&file).items().is_empty());
    }
    use std::path::PathBuf;

    #[test]
    fn pocket_store_dedupes_paths_and_stages_text() {
        let mut s = PocketStore::default();
        s.add_paths(&[PathBuf::from(r"C:\Temp\a.txt"), PathBuf::from(r"C:\Temp\a.txt")]);
        assert_eq!(s.items().len(), 1);
        assert_eq!(s.items()[0].title, "a.txt");
        assert_eq!(s.file_paths(), vec![PathBuf::from(r"C:\Temp\a.txt")]);
        s.add_text("hello staging".into());
        assert_eq!(s.items().len(), 2);
        assert_eq!(s.file_paths().len(), 1, "text items are excluded from file drag list");
        let id = s.items()[0].id;
        s.remove(id);
        assert_eq!(s.items().len(), 1);
    }

    #[test]
    fn drag_threshold_triggers_only_after_intentional_move() {
        assert!(!drag_crossed((10.0, 10.0), (12.0, 12.0)));
        assert!(drag_crossed((10.0, 10.0), (16.0, 10.0)));
        assert!(drag_crossed((10.0, 10.0), (14.0, 14.0)));
    }
}
