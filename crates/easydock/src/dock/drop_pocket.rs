//! EasyPocket Staging Shelf (`drop_pocket.rs`): floating HyperGlass pocket triggered from EasyBar
//! where users can drag & drop files (`ExternalPaths`) to stage across windows and drag any staged
//! file (or all staged files at once) back out to any folder to **COPY** (`DROPEFFECT_COPY` only —
//! never cut/move). Originals remain safely staged in EasyPocket.

use crate::t;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::card::{self, Card};
use super::backdrop::IslandGlass;
use super::host::{self, MonId};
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

struct PocketPress {
    id: Option<u64>,
    ids: Vec<u64>,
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
    drop_seq: usize,
    just_staged_ids: Vec<u64>,
    dragging_ids: Vec<u64>,
    drag_seq: usize,
    copy_out_seq: usize,
    copied_out_ids: Vec<u64>,
    removing_id: Option<u64>,
    approach: f32,
    approach_side: f32,
    last_staged_count: usize,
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
            drop_seq: 0,
            just_staged_ids: Vec::new(),
            dragging_ids: Vec::new(),
            drag_seq: 0,
            copy_out_seq: 0,
            copied_out_ids: Vec::new(),
            removing_id: None,
            approach: 0.0,
            approach_side: 0.0,
            last_staged_count: 0,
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
        // Poll VK_ESCAPE and drag-approach proximity while open because popup_win uses focus: false.
        let hwnd = self.hwnd;
        let entity = cx.entity().downgrade();
        self._esc_task = Some(cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(32)).await;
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
                let anim_on = crate::settings::animations();
                let (next_approach, next_side) = if anim_on
                    && hwnd != 0
                    && rf_win::dock::panel::any_button_down()
                    && let (Some((cx_px, cy_px)), Some(rect)) =
                        (rf_win::dock::panel::cursor(), rf_win::dock::island::rect(hwnd))
                {
                    let dx = (rect.left - cx_px).max(0).max(cx_px - rect.right) as f32;
                    let dy = (rect.top - cy_px).max(0).max(cy_px - rect.bottom) as f32;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let raw = (1.0 - (dist / 260.0)).clamp(0.0, 1.0);
                    let smooth = raw * raw * (3.0 - 2.0 * raw);
                    let center_x = (rect.left + rect.right) as f32 * 0.5;
                    let half_w = ((rect.right - rect.left) as f32 * 0.5).max(1.0);
                    let side = ((cx_px as f32 - center_x) / half_w).clamp(-1.0, 1.0);
                    (smooth, side)
                } else {
                    (0.0, 0.0)
                };
                let _ = cx.update(|cx| {
                    let _ = entity.update(cx, |me, cx| {
                        if me.dragging {
                            if me.approach != 0.0 {
                                me.approach = 0.0;
                                me.approach_side = 0.0;
                                cx.notify();
                            }
                            return;
                        }
                        let snapped_zero = next_approach == 0.0 && me.approach > 0.0;
                        if snapped_zero || (me.approach - next_approach).abs() > 0.02 || (me.approach_side - next_side).abs() > 0.04 {
                            me.approach = next_approach;
                            me.approach_side = next_side;
                            cx.notify();
                        }
                    });
                });
            }
        }));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.press = None;
        self.dragging = false;
        self.dragging_ids.clear();
        self.just_staged_ids.clear();
        self.copied_out_ids.clear();
        self.removing_id = None;
        self.approach = 0.0;
        self.approach_side = 0.0;
        self.last_staged_count = 0;
        self._esc_task = None;
        self._watch = None;
        self.popup = None;
        cx.notify();
    }

    fn start_copy_drag(&mut self, ids: Vec<u64>, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.dragging || files.is_empty() {
            return;
        }
        let existing: Vec<PathBuf> = files.into_iter().filter(|p| p.exists()).collect();
        if existing.is_empty() {
            super::osd::show(super::osd::OsdKind::Done(L::Copy, t!("Dosya bulunamadı"), false));
            return;
        }
        self.dragging = true;
        self.dragging_ids = ids.clone();
        self.drag_seq += 1;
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
                me.dragging_ids.clear();
                if let Ok(Ok(effect)) = res {
                    if (effect & 1) != 0 {
                        me.copied_out_ids = ids;
                        me.copy_out_seq += 1;
                        let msg = if count == 1 {
                            t!("EasyPocket'ten kopyalandı")
                        } else {
                            t!("Dosyalar EasyPocket'ten kopyalandı")
                        };
                        super::osd::show(super::osd::OsdKind::Done(L::Copy, msg, true));
                    }
                } else if let Ok(Err(e)) = res {
                    log::warn!("easypocket copy drag failed: {e}");
                    super::osd::show(super::osd::OsdKind::Done(L::Copy, t!("Sürükleyerek kopyalanamadı"), false));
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
        let (btn_bg, btn_hover) = card::buttons(dark);
        let row_hover: Hsla = if dark { rgba(0xFFFFFF22).into() } else { rgba(0x00000014).into() };
        let accent: Hsla = if emperor { gold } else { theme.accent };
        let drop_hover: Hsla = Hsla { a: 0.14, ..accent };
        let sep = if emperor { Hsla { a: 0.45, ..gold } } else { pal.separator().hsla() };
        let sep_soft = Hsla { a: (sep.a * 0.60).clamp(0.08, 0.30), ..sep };
        let emerald: Hsla = rgb(0x34D399).into();
        let del_hover_bg: Hsla = rgba(0xEF444434).into();
        let del_hover_fg: Hsla = rgb(0xF87171).into();

        let anim_on = crate::settings::animations();
        let store = pocket(cx);
        let items = store.items().to_vec();
        let all_files = store.file_paths();
        let all_file_ids: Vec<u64> = items.iter().filter(|i| i.path.is_some()).map(|i| i.id).collect();
        let file_count = all_files.len();
        let dragging = self.dragging;
        let drop_seq = self.drop_seq;
        let drag_seq = self.drag_seq;
        let copy_out_seq = self.copy_out_seq;
        let just_staged_ids = self.just_staged_ids.clone();
        let dragging_ids = self.dragging_ids.clone();
        let copied_out_ids = self.copied_out_ids.clone();
        let removing_id = self.removing_id;
        let approach = if anim_on && !dragging { self.approach } else { 0.0 };
        let approach_side = self.approach_side;
        let last_staged_count = self.last_staged_count;
        let base_border = if emperor { gold } else { sep };
        let outer_border = if approach > 0.01 {
            Hsla { a: (base_border.a + (0.88 - base_border.a) * approach).clamp(0.0, 1.0), ..accent }
        } else {
            base_border
        };

        v_flex()
            .id("drop-pocket-card")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|me, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    cx.defer(dismiss);
                } else if ev.keystroke.key == "v" && ev.keystroke.modifiers.control {
                    let newest_text = rf_win::sysstatus::clipboard::entries()
                        .into_iter()
                        .find_map(|e| {
                            if matches!(e.kind, rf_win::sysstatus::clipboard::ClipKind::Text) && !e.text.trim().is_empty() {
                                Some(e.text)
                            } else {
                                None
                            }
                        });
                    if let Some(txt) = newest_text {
                        let before: Vec<u64> = pocket(cx).items().iter().map(|i| i.id).collect();
                        change(cx, |s| s.add_text(txt));
                        let added: Vec<u64> = pocket(cx)
                            .items()
                            .iter()
                            .map(|i| i.id)
                            .filter(|id| !before.contains(id))
                            .collect();
                        if !added.is_empty() {
                            me.last_staged_count = added.len();
                            me.just_staged_ids = added;
                            me.drop_seq += 1;
                            cx.notify();
                        }
                    }
                }
            }))
            .w(px(CARD_W))
            .h(px(CARD_H))
            .p(px(14.0))
            .gap(px(9.0))
            .rounded(crate::theme::RADIUS)
            .bg(fill)
            .border_1()
            .border_color(outer_border)
            .text_color(text)
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(accent).bg(drop_hover))
            .on_drop(cx.listener(|me, paths: &ExternalPaths, _, cx| {
                let before: Vec<u64> = pocket(cx).items().iter().map(|i| i.id).collect();
                stage(paths.paths(), cx);
                let added: Vec<u64> = pocket(cx)
                    .items()
                    .iter()
                    .map(|i| i.id)
                    .filter(|id| !before.contains(id))
                    .collect();
                if !added.is_empty() {
                    me.last_staged_count = added.len();
                    me.just_staged_ids = added;
                    me.drop_seq += 1;
                }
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
                        me.start_copy_drag(p.ids, p.paths, cx);
                    }
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|me, _, _, cx| {
                if !me.dragging {
                    if let Some(p) = me.press.take() {
                        if let Some(item_id) = p.id {
                            if let Some(first) = p.paths.first() {
                                super::actions::open_in_explorer(first, true);
                            } else if let Some(txt) = p.fallback_text {
                                rf_win::sysstatus::clipboard::copy_text_to_clipboard(&txt);
                                me.copied_out_ids = vec![item_id];
                                me.copy_out_seq += 1;
                                super::osd::show(super::osd::OsdKind::Done(L::Copy, t!("EasyPocket'ten kopyalandı"), true));
                                cx.notify();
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
                            .child(
                                Icon::new(L::FolderOpen)
                                    .size(px(15.0))
                                    .text_color(accent)
                                    .rotate(radians(approach * approach_side * 0.24)),
                            )
                            .child(div().text_sm().font_weight(FontWeight::BOLD).child("EasyPocket"))
                            .child({
                                let badge_text = if anim_on && drop_seq > 0 && last_staged_count > 0 {
                                    format!("{} staged", items.len())
                                } else {
                                    format!("{} staged", items.len())
                                };
                                let badge = div()
                                    .relative()
                                    .px(px(6.0))
                                    .py(px(1.5))
                                    .rounded_full()
                                    .bg(field)
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(secondary)
                                    .child(badge_text);
                                if anim_on && drop_seq > 0 {
                                    badge
                                        .with_animation(
                                            ("dp-badge", drop_seq),
                                            Animation::new(Duration::from_millis(280)).with_easing(ease_out_quint()),
                                            move |el, t| {
                                                let flash = 1.0 - t;
                                                el.top(px(-flash * 4.5)).bg(Hsla {
                                                    a: flash * 0.26 + field.a * t,
                                                    ..accent
                                                })
                                            },
                                        )
                                        .into_any_element()
                                } else {
                                    badge.into_any_element()
                                }
                            })
                            .when(anim_on && drop_seq > 0 && last_staged_count > 0, |h| {
                                h.child(
                                    div()
                                        .relative()
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded_full()
                                        .bg(Hsla { a: 0.20, ..accent })
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(accent)
                                        .child(format!("+{last_staged_count}"))
                                        .with_animation(
                                            ("dp-plus", drop_seq),
                                            Animation::new(Duration::from_millis(750)).with_easing(ease_out_quint()),
                                            |el, t| el.top(px(-t * 6.0)).opacity(1.0 - t),
                                        ),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .gap(px(5.0))
                            .items_center()
                            .when(file_count >= 2, |d| {
                                let files_drag = all_files.clone();
                                let ids_drag = all_file_ids.clone();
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
                                                ids: ids_drag.clone(),
                                                origin: (f32::from(ev.position.x), f32::from(ev.position.y)),
                                                paths: files_drag.clone(),
                                                fallback_text: None,
                                            });
                                        }))
                                        .child(Icon::new(L::Copy).size(px(10.0)).text_color(accent))
                                        .child(t!("Tümünü sürükle")),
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
                                        .child(t!("Temizle")),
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
                                .bg(if approach > 0.01 { Hsla { a: 0.06 + approach * 0.10, ..accent } } else { field })
                                .border_1()
                                .border_color(if approach > 0.01 { Hsla { a: sep_soft.a + approach * 0.65, ..accent } } else { sep_soft })
                                .child(
                                    div()
                                        .relative()
                                        .top(px(approach * 5.0))
                                        .child(
                                            Icon::new(L::Download)
                                                .size(px(22.0))
                                                .text_color(accent)
                                                .rotate(radians(approach * approach_side * 0.22)),
                                        ),
                                )
                                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child(t!("Dosya veya klasörleri buraya bırakın")))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(secondary)
                                        .child(t!("Kopyalamak için bir klasöre sürükleyin — asla taşımaz")),
                                ),
                        )
                    })
                    .children(items.into_iter().enumerate().map(|(row_idx, it)| {
                        let id = it.id;
                        let is_file = it.path.is_some();
                        let drag_paths = it.path.clone().into_iter().collect::<Vec<_>>();
                        let copy_val = it.path.as_ref().map_or_else(|| it.title.clone(), |p| p.display().to_string());
                        let is_just_staged = anim_on && just_staged_ids.contains(&id);
                        let is_dragging_item = dragging && dragging_ids.contains(&id);
                        let is_copied_out = anim_on && !dragging && copied_out_ids.contains(&id);
                        let is_removing = anim_on && removing_id == Some(id);
                        let fan_sign = if row_idx % 2 == 0 { 1.0_f32 } else { -1.0_f32 };
                        let icon_tilt = if is_dragging_item {
                            0.18
                        } else if is_just_staged {
                            -0.14
                        } else if approach > 0.01 && !dragging {
                            approach * 0.16 * fan_sign
                        } else {
                            0.0
                        };
                        let row = h_flex()
                            .id(("dp-item", id as usize))
                            .relative()
                            .top(px(if approach > 0.01 && !dragging { approach * 3.0 } else { 0.0 }))
                            .w_full()
                            .p(px(8.0))
                            .gap(px(8.0))
                            .items_center()
                            .rounded(px(10.0))
                            .bg(field)
                            .border_1()
                            .border_color(if is_dragging_item { Hsla { a: 0.78, ..accent } } else if approach > 0.01 { Hsla { a: (sep_soft.a + approach * 0.30).clamp(0.0, 0.7), ..accent } } else { sep_soft })
                            .when(is_file, |d| d.cursor_grab())
                            .when(!is_file, |d| d.cursor_pointer())
                            .hover(move |s| s.bg(row_hover).border_color(Hsla { a: 0.55, ..accent }))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |me, ev: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                me.press = Some(PocketPress {
                                    id: Some(id),
                                    ids: vec![id],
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
                                    .bg(if is_copied_out { Hsla { a: 0.20, ..emerald } } else { Hsla { a: 0.14, ..accent } })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::new(if is_copied_out { L::Check } else if is_file { L::FileText } else { L::Copy })
                                            .size(px(14.0))
                                            .text_color(if is_copied_out { emerald } else { accent })
                                            .rotate(radians(icon_tilt)),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(1.5))
                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).truncate().child(it.title))
                                    .child(div().text_size(px(11.0)).text_color(secondary).truncate().child(it.detail)),
                            )
                            .when(is_file || is_copied_out, |d| {
                                d.child(
                                    div()
                                        .px(px(5.0))
                                        .py(px(1.5))
                                        .rounded(px(4.5))
                                        .bg(if is_copied_out { Hsla { a: 0.18, ..emerald } } else { Hsla { a: 0.10, ..accent } })
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if is_copied_out { emerald } else { accent })
                                        .child(if is_copied_out { "Copied ✓" } else if is_dragging_item { "Copying..." } else { t!("KOPYA") }),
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
                                        if anim_on {
                                            if me.removing_id.is_none() {
                                                me.removing_id = Some(id);
                                                cx.notify();
                                                cx.spawn(async move |this, cx| {
                                                    cx.background_executor().timer(Duration::from_millis(160)).await;
                                                    let _ = this.update(cx, |me, cx| {
                                                        me.removing_id = None;
                                                        change(cx, |s| s.remove(id));
                                                        cx.notify();
                                                    });
                                                })
                                                .detach();
                                            }
                                        } else {
                                            change(cx, |s| s.remove(id));
                                            cx.notify();
                                        }
                                    }))
                                    .child(Icon::new(L::X).size(px(11.0))),
                            );

                        if is_removing {
                            row.with_animation(
                                ("dp-rm", id),
                                Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()),
                                |el, t| el.left(px(t * 28.0)).opacity(1.0 - t),
                            )
                            .into_any_element()
                        } else if is_dragging_item && anim_on {
                            row.with_animation(
                                SharedString::from(format!("dp-lift-{drag_seq}-{id}")),
                                Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                                |el, t| el.top(px(-4.0 * t)).opacity(1.0 - 0.42 * t),
                            )
                            .into_any_element()
                        } else if is_copied_out {
                            row.with_animation(
                                SharedString::from(format!("dp-out-ok-{copy_out_seq}-{id}")),
                                Animation::new(Duration::from_millis(480)).with_easing(ease_out_quint()),
                                move |el, t| {
                                    let border_a = (1.0 - t) * 0.92;
                                    let border_c = if border_a > sep_soft.a {
                                        Hsla { a: border_a, ..emerald }
                                    } else {
                                        sep_soft
                                    };
                                    el.left(px((1.0 - t) * 14.0))
                                        .bg(Hsla { a: (1.0 - t) * 0.16 + field.a * t, ..emerald })
                                        .border_color(border_c)
                                },
                            )
                            .into_any_element()
                        } else if is_just_staged {
                            row.with_animation(
                                SharedString::from(format!("dp-in-{drop_seq}-{id}")),
                                Animation::new(Duration::from_millis(360)).with_easing(ease_out_quint()),
                                move |el, t| {
                                    let flash = 1.0 - t;
                                    let border_c = Hsla {
                                        a: flash * 0.85 + sep_soft.a * t,
                                        ..accent
                                    };
                                    let tint = Hsla {
                                        a: flash * 0.16 + field.a * t,
                                        ..accent
                                    };
                                    el.top(px(flash * -22.0))
                                        .opacity(t)
                                        .bg(tint)
                                        .border_color(border_c)
                                },
                            )
                            .into_any_element()
                        } else {
                            row.into_any_element()
                        }
                    })),
            )
            .when(file_count > 0, |d| {
                let footer = h_flex()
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
                                        t!("Kopyalamak için bir klasöre bırakın...")
                                    } else {
                                        t!("Kopyalamak için sürükleyin · göstermek için tıklayın")
                                    }),
                            ),
                    );
                d.child(if dragging && anim_on {
                    footer
                        .with_animation(
                            ("dp-drag-pulse", drag_seq),
                            Animation::new(Duration::from_millis(900)).repeat(),
                            |el, t| {
                                let wave = (t * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                                el.opacity(0.55 + wave * 0.45)
                            },
                        )
                        .into_any_element()
                } else {
                    footer.into_any_element()
                })
            })
            .map(|el| card::appear::<PocketView>(el, cx))
    }
}

pub fn is_open_on(mon: MonId, cx: &App) -> bool {
    card::shown_on::<PocketView>(mon, cx)
}

pub fn is_open(cx: &App) -> bool {
    card::shown::<PocketView>(cx)
}

pub fn toggle(mon: MonId, cx: &mut App) {
    card::toggle::<PocketView>(mon, cx);
}

pub fn dismiss(cx: &mut App) {
    card::dismiss::<PocketView>(cx);
}

pub fn stop(cx: &mut App) {
    card::stop::<PocketView>(cx);
}

pub fn window_ids(cx: &App) -> Vec<WindowId> {
    card::window_ids::<PocketView>(cx)
}

impl Card for PocketView {
    const SIZE: (f32, f32) = (CARD_W, CARD_H);
    const TYPES: bool = false;
    fn make(hwnd: isize, island: Rc<RefCell<IslandGlass>>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new(hwnd, island, cx)
    }
    fn opened(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open(dark, cx);
        window.focus(&self.focus, cx);
    }
    fn closed(&mut self, cx: &mut Context<Self>) {
        self.close(cx);
    }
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
