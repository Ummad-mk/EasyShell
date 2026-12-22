//! Drop Pocket Staging Shelf (`drop_pocket.rs`): floating HyperGlass pocket triggered from EasyBar
//! where users can drag & drop files (`ExternalPaths`) or stage text/paths across windows, then copy paths,
//! open files/folders, or remove items cleanly.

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

const CARD_W: f32 = 310.0;
const CARD_H: f32 = 330.0;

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
    pub fn add_paths(&mut self, paths: &[PathBuf]) {
        for p in paths {
            if self.items.iter().any(|i| i.path.as_ref() == Some(p)) {
                continue;
            }
            self.next_id += 1;
            let title = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string());
            let detail = p.parent().map(|d| d.display().to_string()).unwrap_or_default();
            self.items.insert(0, StagedItem { id: self.next_id, title, detail, path: Some(p.clone()) });
        }
        self.items.truncate(24);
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
        self.items.truncate(24);
    }

    pub fn remove(&mut self, id: u64) {
        self.items.retain(|i| i.id != id);
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn items(&self) -> &[StagedItem] {
        &self.items
    }
}

struct PocketHost {
    handle: WindowHandle<PocketView>,
    shown: bool,
}

impl Global for PocketHost {}

struct PocketView {
    hwnd: isize,
    island: Rc<RefCell<IslandGlass>>,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    open: bool,
    store: PocketStore,
}

impl PocketView {
    fn new(hwnd: isize, island: Rc<RefCell<IslandGlass>>) -> Self {
        Self { hwnd, island, popup: None, _watch: None, open: false, store: PocketStore::default() }
    }

    fn open(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.open = true;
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

impl Render for PocketView {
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
        let hover = pal.hover_fill().hsla();
        let field = pal.field_fill().hsla();
        let sep = pal.separator().hsla();
        let accent = if emperor { rgb(super::look::EMPEROR_GOLD).into() } else { theme.accent };

        let items = self.store.items().to_vec();

        v_flex()
            .id("drop-pocket-card")
            .w(px(CARD_W))
            .h(px(CARD_H))
            .p(px(14.0))
            .gap(px(10.0))
            .rounded(crate::theme::RADIUS)
            .bg(fill)
            .border_1()
            .border_color(if emperor { rgb(super::look::EMPEROR_GOLD).into() } else { sep })
            .text_color(text)
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(accent).bg(hover))
            .on_drop(cx.listener(|me, paths: &ExternalPaths, _, cx| {
                me.store.add_paths(paths.paths());
                cx.notify();
            }))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .items_center()
                            .child(Icon::new(L::FolderOpen).size(px(15.0)).text_color(accent))
                            .child(div().text_sm().font_weight(FontWeight::BOLD).child("Drop Pocket"))
                            .child(div().text_size(px(10.0)).text_color(secondary).child(format!("{} staged", items.len()))),
                    )
                    .child(
                        div()
                            .id("dp-clear")
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded_full()
                            .bg(field)
                            .text_size(px(10.0))
                            .text_color(secondary)
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                                cx.stop_propagation();
                                me.store.clear();
                                cx.notify();
                            }))
                            .child("Clear"),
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
                                .py(px(46.0))
                                .px(px(16.0))
                                .gap(px(6.0))
                                .rounded(px(10.0))
                                .border_1()
                                .border_color(sep)
                                .child(Icon::new(L::Download).size(px(22.0)).text_color(accent))
                                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child("Drag & drop files or folders here"))
                                .child(div().text_size(px(10.0)).text_color(secondary).child("Hold staged files across apps & spaces")),
                        )
                    })
                    .children(items.into_iter().map(|it| {
                        let id = it.id;
                        let path_opt = it.path.clone();
                        let copy_val = path_opt.as_ref().map_or_else(|| it.title.clone(), |p| p.display().to_string());
                        h_flex()
                            .id(("dp-item", id as usize))
                            .w_full()
                            .p(px(8.0))
                            .gap(px(8.0))
                            .items_center()
                            .rounded(px(9.0))
                            .bg(field)
                            .border_1()
                            .border_color(sep)
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                cx.stop_propagation();
                                if let Some(ref p) = path_opt {
                                    super::actions::open_in_explorer(p, true);
                                } else {
                                    rf_win::sysstatus::clipboard::copy_text_to_clipboard(&copy_val);
                                    super::osd::show(super::osd::OsdKind::Toggle(L::Copy, "Copied from Pocket", true));
                                }
                            })
                            .child(Icon::new(if it.path.is_some() { L::FileText } else { L::Copy }).size(px(14.0)).text_color(accent))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(1.5))
                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).truncate().child(it.title))
                                    .child(div().text_size(px(9.5)).text_color(secondary).truncate().child(it.detail)),
                            )
                            .child(
                                div()
                                    .id(("dp-del", id as usize))
                                    .size(px(22.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(move |s| s.bg(hover))
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                        cx.stop_propagation();
                                        me.store.remove(id);
                                        cx.notify();
                                    }))
                                    .child(Icon::new(L::X).size(px(11.0)).text_color(secondary)),
                            )
                    })),
            )
            .into_any_element()
    }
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
            move |window, _| PocketView::new(crate::look::window::hwnd_of(window), island),
            cx,
        ) else {
            return;
        };
        cx.set_global(PocketHost { handle, shown: false });
    }
    let handle = cx.global::<PocketHost>().handle;
    let _ = handle.update(cx, |v, _, cx| v.open(dark, cx));
    cx.global_mut::<PocketHost>().shown = true;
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
    let hwnd = handle.update(cx, |_, window, _| crate::look::window::hwnd_of(window)).unwrap_or(0);
    if hwnd != 0 {
        host::on_message_loop(cx, move || rf_win::dock::island::set_visible(hwnd, false));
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
    use super::PocketStore;
    use std::path::PathBuf;

    #[test]
    fn pocket_store_dedupes_paths_and_stages_text() {
        let mut s = PocketStore::default();
        s.add_paths(&[PathBuf::from(r"C:\Temp\a.txt"), PathBuf::from(r"C:\Temp\a.txt")]);
        assert_eq!(s.items().len(), 1);
        assert_eq!(s.items()[0].title, "a.txt");
        s.add_text("hello staging".into());
        assert_eq!(s.items().len(), 2);
        let id = s.items()[0].id;
        s.remove(id);
        assert_eq!(s.items().len(), 1);
    }
}
