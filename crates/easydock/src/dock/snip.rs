//! Instant Region Snip, Offline Windows OCR & Pixel Eyedropper overlay triggered from EasyBar (`easybar-snip-btn`).
//! Every monitor is captured into memory at once and gets its own overlay, so selection works over menus and hover states.
//! A selection can be moved and resized; Enter or Ctrl+C copies it, Ctrl+S saves it. A click holds the colour under it.

use crate::t;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::layout::Rect;
use rf_win::dock::snip_ocr::{self, CapturedScreen, Mark};

use super::host;

struct SnipState {
    /// One overlay for each monitor.
    windows: Vec<WindowHandle<SnipView>>,
}

impl Global for SnipState {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragMode {
    None,
    Drawing,
    Selected,
    /// The selection is pulled by an edge or a corner, or moved (`edges` 0): from where, and what it was then.
    Adjusting { edges: u8, from: (i32, i32), was: Area },
    /// An arrow or a blurred place is being drawn on the selection.
    Marking { from: (i32, i32) },
}

/// What a drag does besides choosing the area.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Area,
    /// A click takes the window under the pointer.
    Window,
    Arrow,
    Blur,
}

/// The window under `p`, as an area of a `(bw, bh)` picture; `frames` are in the picture's own pixels, the topmost first.
fn window_at(frames: &[Rect], p: (i32, i32), (bw, bh): (i32, i32)) -> Option<Area> {
    let f = frames.iter().find(|f| p.0 >= f.left && p.0 < f.right && p.1 >= f.top && p.1 < f.bottom)?;
    snip_ocr::clamp_crop_rect(f.left, f.top, f.right, f.bottom, bw, bh)
}

/// The mark a drag from `a` to `b` leaves with `tool`; a click leaves none.
fn mark_of(tool: Tool, a: (i32, i32), b: (i32, i32), thick: i32) -> Option<Mark> {
    if (a.0 - b.0).abs() < 4 && (a.1 - b.1).abs() < 4 {
        return None;
    }
    match tool {
        Tool::Arrow => Some(Mark::Arrow { from: a, to: b, thick }),
        Tool::Blur => Some(Mark::Blur { x: a.0.min(b.0), y: a.1.min(b.1), w: (a.0 - b.0).abs(), h: (a.1 - b.1).abs() }),
        Tool::Area | Tool::Window => None,
    }
}

/// A selection: `(x, y, width, height)` in device px of its monitor's picture.
type Area = (i32, i32, i32, i32);

const LEFT: u8 = 1;
const TOP: u8 = 2;
const RIGHT: u8 = 4;
const BOTTOM: u8 = 8;

/// What a press at `p` takes hold of: edges of `r` within `reach`, the whole selection (0) inside it, nothing outside.
fn grab(r: Area, p: (i32, i32), reach: i32) -> Option<u8> {
    let (x, y, w, h) = r;
    if p.0 < x - reach || p.0 > x + w + reach || p.1 < y - reach || p.1 > y + h + reach {
        return None;
    }
    let near = |a: i32, b: i32| (a - b).abs() <= reach;
    let mut edges = 0;
    if near(p.0, x) {
        edges |= LEFT;
    } else if near(p.0, x + w) {
        edges |= RIGHT;
    }
    if near(p.1, y) {
        edges |= TOP;
    } else if near(p.1, y + h) {
        edges |= BOTTOM;
    }
    let inside = p.0 >= x && p.0 <= x + w && p.1 >= y && p.1 <= y + h;
    (edges != 0 || inside).then_some(edges)
}

/// The two corners of `r` after its `edges` were pulled by `(dx, dy)`; with no edge it moves as a whole and stays on the screen.
fn adjusted(r: Area, edges: u8, (dx, dy): (i32, i32), (bw, bh): (i32, i32)) -> ((i32, i32), (i32, i32)) {
    let (x, y, w, h) = r;
    if edges == 0 {
        let (nx, ny) = ((x + dx).clamp(0, (bw - w).max(0)), (y + dy).clamp(0, (bh - h).max(0)));
        return ((nx, ny), (nx + w, ny + h));
    }
    let pull = |edge: u8, v: i32, d: i32| if edges & edge != 0 { v + d } else { v };
    ((pull(LEFT, x, dx), pull(TOP, y, dy)), (pull(RIGHT, x + w, dx), pull(BOTTOM, y + h, dy)))
}

fn cursor_for(edges: u8) -> CursorStyle {
    match edges {
        0 => CursorStyle::OpenHand,
        LEFT | RIGHT => CursorStyle::ResizeLeftRight,
        TOP | BOTTOM => CursorStyle::ResizeUpDown,
        e if e == LEFT | TOP || e == RIGHT | BOTTOM => CursorStyle::ResizeUpLeftDownRight,
        _ => CursorStyle::ResizeUpRightDownLeft,
    }
}

struct SnipView {
    cap: Arc<CapturedScreen>,
    bounds: Rect,
    scale: f32,
    focus_handle: FocusHandle,
    drag_mode: DragMode,
    start_px: (i32, i32),
    cur_px: (i32, i32),
    hover_px: (i32, i32),
    /// The pointer is on this monitor, over the picture (not over a bar): the magnifier follows it.
    pointing: bool,
    /// The pixel whose colour a click holds.
    held_px: Option<(i32, i32)>,
    ocr_busy: bool,
    tool: Tool,
    marks: Vec<Mark>,
    /// The other programs' windows as they were when the picture was taken (its own pixels, topmost first).
    frames: Vec<Rect>,
}

impl SnipView {
    fn new(cap: CapturedScreen, bounds: Rect, scale: f32, cx: &mut Context<Self>) -> Self {
        Self {
            cap: Arc::new(cap),
            bounds,
            scale: scale.max(0.5),
            focus_handle: cx.focus_handle(),
            drag_mode: DragMode::None,
            start_px: (0, 0),
            cur_px: (0, 0),
            hover_px: (bounds.width() / 2, bounds.height() / 2),
            pointing: false,
            held_px: None,
            ocr_busy: false,
            tool: Tool::Area,
            marks: Vec::new(),
            frames: rf_win::dock::covered::task_window_frames()
                .into_iter()
                .map(|f| Rect { left: f.left - bounds.left, top: f.top - bounds.top, right: f.right - bounds.left, bottom: f.bottom - bounds.top })
                .collect(),
        }
    }

    fn selected_rect(&self) -> Option<(i32, i32, i32, i32)> {
        if self.drag_mode == DragMode::None {
            return None;
        }
        snip_ocr::clamp_crop_rect(self.start_px.0, self.start_px.1, self.cur_px.0, self.cur_px.1, self.cap.width, self.cap.height)
    }

    fn to_phys(&self, p: Point<Pixels>) -> (i32, i32) {
        (
            (f32::from(p.x) * self.scale).round() as i32,
            (f32::from(p.y) * self.scale).round() as i32,
        )
    }

    fn reach(&self) -> i32 {
        (8.0 * self.scale).round() as i32
    }

    fn colour_hex(&self, (x, y): (i32, i32)) -> String {
        self.cap.pixel_hex_at(x, y).map_or_else(|| "#000000".into(), |c| c.0)
    }

    /// The picture as it leaves: with the marks in it.
    fn picture(&self) -> Arc<CapturedScreen> {
        if self.marks.is_empty() { Arc::clone(&self.cap) } else { Arc::new(self.cap.marked(&self.marks)) }
    }

    fn use_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.tool = if self.tool == tool { Tool::Area } else { tool };
        cx.notify();
    }

    fn thickness(&self) -> i32 {
        (3.0 * self.scale).round() as i32
    }

    fn copy_colour(&mut self, at: (i32, i32), window: &mut Window, cx: &mut Context<Self>) {
        if rf_win::sysstatus::clipboard::copy_text_to_clipboard(&self.colour_hex(at)) {
            super::osd::show(super::osd::OsdKind::Done(L::Sparkles, t!("EasySnip rengi kopyalandı"), true));
        } else {
            super::osd::show(super::osd::OsdKind::Done(L::Sparkles, t!("Kopyalanamadı"), false));
        }
        dismiss(window, cx);
    }

    fn copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((x, y, w, h)) = self.selected_rect() else { return };
        if self.picture().copy_crop_to_clipboard(x, y, w, h) {
            super::osd::show(super::osd::OsdKind::Done(L::Scissors, t!("EasySnip kopyalandı"), true));
        } else {
            super::osd::show(super::osd::OsdKind::Done(L::Scissors, t!("Kopyalanamadı"), false));
        }
        dismiss(window, cx);
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((x, y, w, h)) = self.selected_rect() else { return };
        let cap = self.picture();
        dismiss(window, cx);
        let out = screenshot_save_path();
        cx.to_async()
            .spawn(async move |cx| {
                let file = out.clone();
                match cx.background_executor().spawn(async move { cap.save_crop_png(x, y, w, h, &file) }).await {
                    Ok(()) => {
                        let _ = cx.update(|cx| {
                            super::osd::offer_action(cx, L::Download, t!("Görüntü kaydedildi"), t!("Klasörü aç"), move |_| {
                                super::actions::open_in_explorer(&out, true);
                            });
                        });
                    }
                    Err(e) => {
                        log::warn!("easysnip save failed: {e}");
                        super::osd::failed(t!("Görüntü kaydedilemedi"), e);
                    }
                }
            })
            .detach();
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let ctrl = ks.modifiers.control;
        match ks.key.as_str() {
            "escape" if self.tool != Tool::Area => self.use_tool(Tool::Area, cx),
            "escape" => dismiss(window, cx),
            "w" if !ks.modifiers.alt && !ks.modifiers.platform && !ctrl => self.use_tool(Tool::Window, cx),
            "a" if self.drag_mode == DragMode::Selected && !ctrl => self.use_tool(Tool::Arrow, cx),
            "b" if self.drag_mode == DragMode::Selected && !ctrl => self.use_tool(Tool::Blur, cx),
            "z" if ctrl => {
                self.marks.pop();
                cx.notify();
            }
            "enter" => self.copy(window, cx),
            "c" if ctrl => self.copy(window, cx),
            "s" if ctrl => self.save(window, cx),
            "c" if !ks.modifiers.alt && !ks.modifiers.platform => {
                let at = self.held_px.filter(|_| !self.pointing).unwrap_or(self.hover_px);
                self.copy_colour(at, window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn press(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        // a selection begun here puts away the one on another monitor
        let here = window.window_handle().window_id();
        cx.defer(move |cx| {
            let others = cx.try_global::<SnipState>().map(|s| s.windows.clone()).unwrap_or_default();
            for other in others.into_iter().filter(|w| w.window_id() != here) {
                let _ = other.update(cx, |v, _, cx| {
                    v.drag_mode = DragMode::None;
                    cx.notify();
                });
            }
        });
        let pt = self.to_phys(ev.position);
        self.hover_px = pt;
        if self.tool == Tool::Window {
            if let Some((x, y, w, h)) = window_at(&self.frames, pt, (self.cap.width, self.cap.height)) {
                (self.start_px, self.cur_px) = ((x, y), (x + w, y + h));
                (self.drag_mode, self.tool) = (DragMode::Selected, Tool::Area);
                self.marks.clear();
            }
            cx.notify();
            return;
        }
        if matches!(self.tool, Tool::Arrow | Tool::Blur)
            && self.drag_mode == DragMode::Selected
            && self.selected_rect().is_some_and(|r| grab(r, pt, 0).is_some())
        {
            self.drag_mode = DragMode::Marking { from: pt };
            cx.notify();
            return;
        }
        let held = self.selected_rect().filter(|_| self.drag_mode == DragMode::Selected).and_then(|r| Some((grab(r, pt, self.reach())?, r)));
        self.drag_mode = match held {
            Some((edges, was)) => DragMode::Adjusting { edges, from: pt, was },
            None => {
                // a new area: what was drawn on the old one goes with it
                self.marks.clear();
                self.tool = Tool::Area;
                (self.start_px, self.cur_px) = (pt, pt);
                DragMode::Drawing
            }
        };
        cx.notify();
    }

    fn moved(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        // the keys follow the pointer from monitor to monitor
        if !window.is_window_active() {
            window.activate_window();
            window.focus(&self.focus_handle, cx);
        }
        let pt = self.to_phys(ev.position);
        (self.hover_px, self.pointing) = (pt, true);
        match self.drag_mode {
            DragMode::Drawing => self.cur_px = pt,
            DragMode::Adjusting { edges, from, was } => {
                (self.start_px, self.cur_px) = adjusted(was, edges, (pt.0 - from.0, pt.1 - from.1), (self.cap.width, self.cap.height));
            }
            DragMode::None | DragMode::Selected | DragMode::Marking { .. } => {}
        }
        cx.notify();
    }

    fn release(&mut self, ev: &MouseUpEvent, cx: &mut Context<Self>) {
        let pt = self.to_phys(ev.position);
        match self.drag_mode {
            DragMode::Drawing => {
                self.cur_px = pt;
                // a click, not a drag: its colour is held for t!("Hex kopyala")
                if self.selected_rect().is_none() {
                    self.held_px = Some(pt);
                }
            }
            DragMode::Adjusting { .. } => {}
            DragMode::Marking { from } => self.marks.extend(mark_of(self.tool, from, pt, self.thickness())),
            DragMode::None | DragMode::Selected => return,
        }
        self.drag_mode = if self.selected_rect().is_some() { DragMode::Selected } else { DragMode::None };
        cx.notify();
    }

    /// The pointer is over one of the overlay's own bars.
    fn over_bar(&mut self, _: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.drag_mode, DragMode::None | DragMode::Selected) {
            cx.stop_propagation();
            if std::mem::take(&mut self.pointing) {
                cx.notify();
            }
        }
    }

    /// How a blurred place will look: its blocks in their mean colours (drawn for at most a couple of thousand blocks).
    fn blurred(&self, x: i32, y: i32, w: i32, h: i32) -> Div {
        let block = snip_ocr::BLUR_BLOCK.max(((w * h) as f32 / 2000.0).sqrt() as i32 + 1);
        let s = self.scale;
        let mut d = div().absolute().left(px(x as f32 / s)).top(px(y as f32 / s)).w(px(w as f32 / s)).h(px(h as f32 / s));
        for by in (0..h).step_by(block as usize) {
            for bx in (0..w).step_by(block as usize) {
                let (bw, bh) = (block.min(w - bx), block.min(h - by));
                let (r, g, b) = self.cap.mean(x + bx, y + by, bw, bh);
                d = d.child(div().absolute().left(px(bx as f32 / s)).top(px(by as f32 / s)).w(px(bw as f32 / s)).h(px(bh as f32 / s)).bg(rgb((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b))));
            }
        }
        d
    }

    /// The pixels around the pointer, enlarged, with the colour of the middle one.
    fn loupe(&self, w_lp: f32, h_lp: f32) -> Div {
        const HALF: i32 = 5;
        const CELL: f32 = 10.0;
        const SIDE: f32 = (2 * HALF + 1) as f32 * CELL;
        let (hx, hy) = self.hover_px;
        let (px_x, px_y) = (hx as f32 / self.scale, hy as f32 / self.scale);
        let left = if px_x + 20.0 + SIDE + 8.0 < w_lp { px_x + 20.0 } else { px_x - 20.0 - SIDE };
        let top = if px_y + 20.0 + SIDE + 30.0 < h_lp { px_y + 20.0 } else { px_y - 44.0 - SIDE };
        let grid = (-HALF..=HALF).fold(div().flex().flex_col(), |col, dy| {
            col.child((-HALF..=HALF).fold(div().flex(), |row, dx| {
                let (r, g, b) = self.cap.pixel_at(hx + dx, hy + dy).unwrap_or_default();
                let colour = rgb((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b));
                let cell = div().size(px(CELL)).bg(colour);
                row.child(if (dx, dy) == (0, 0) { cell.border_1().border_color(rgba(if u32::from(r) + u32::from(g) + u32::from(b) > 382 { 0x000000FF } else { 0xFFFFFFFF })) } else { cell })
            }))
        });
        div()
            .absolute()
            .left(px(left.max(0.0)))
            .top(px(top.max(0.0)))
            .p(px(3.0))
            .rounded(px(6.0))
            .bg(rgba(0x111318F0))
            .border_1()
            .border_color(rgba(0xFFFFFF30))
            .child(grid)
            .child(div().pt(px(3.0)).text_size(px(11.0)).text_center().text_color(rgb(0xF8FAFC)).child(self.colour_hex(self.hover_px)))
    }
}

/// An arrow's lines, drawn over the overlay as they will be drawn into the picture.
fn arrow(strokes: [((i32, i32), (i32, i32)); 3], width: f32, scale: f32) -> impl IntoElement {
    let (r, g, b) = snip_ocr::ARROW_RGB;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let at = |p: (i32, i32)| bounds.origin + point(px(p.0 as f32 / scale), px(p.1 as f32 / scale));
            for (a, z) in strokes {
                let mut path = PathBuilder::stroke(px(width));
                path.move_to(at(a));
                path.line_to(at(z));
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgb((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)));
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

fn screenshot_save_path() -> PathBuf {
    let base = dirs::picture_dir().unwrap_or_else(|| PathBuf::from(r"C:\Users\Public\Pictures")).join("Screenshots");
    let ts = chrono::Local::now().format("EasyShell-%Y%m%d-%H%M%S.png").to_string();
    base.join(ts)
}

impl Render for SnipView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = self.scale;
        let sel = self.selected_rect();
        let colour_px = self.held_px.unwrap_or(self.hover_px);
        let picked = self.cap.pixel_hex_at(colour_px.0, colour_px.1).unwrap_or_else(|| ("#000000".into(), 0, 0, 0));
        let cursor = match self.drag_mode {
            DragMode::Adjusting { edges, .. } => cursor_for(edges),
            DragMode::Selected => sel.and_then(|r| grab(r, self.hover_px, self.reach())).map_or(CursorStyle::Crosshair, cursor_for),
            _ => CursorStyle::Crosshair,
        };
        let swatch = rgb((u32::from(picked.1) << 16) | (u32::from(picked.2) << 8) | u32::from(picked.3));
        let w_lp = self.bounds.width() as f32 / scale;
        let h_lp = self.bounds.height() as f32 / scale;

        let mut root = div()
            .id("snip-overlay")
            .track_focus(&self.focus_handle)
            .relative()
            .w(px(w_lp))
            .h(px(h_lp))
            .cursor(cursor)
            .bg(rgba(0x0000005C))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_move(cx.listener(Self::moved))
            .on_mouse_up(MouseButton::Left, cx.listener(|me, ev: &MouseUpEvent, _, cx| me.release(ev, cx)))
            .on_hover(cx.listener(|me, on: &bool, _, cx| {
                if !on && std::mem::take(&mut me.pointing) {
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Right, |_, window, cx| {
                cx.stop_propagation();
                dismiss(window, cx);
            });

        // Subtle glass EasySnip HUD pill top-center (eyecatcher-free neutral styling)
        root = root.child(
            h_flex()
                .id("snip-hud")
                .absolute()
                .top(px(18.0))
                .left(px((w_lp - 404.0).max(16.0) * 0.5))
                .h(px(36.0))
                .px(px(13.0))
                .gap(px(10.0))
                .items_center()
                .rounded_full()
                .bg(rgba(0x111318E8))
                .border_1()
                .border_color(rgba(0xFFFFFF24))
                .cursor(CursorStyle::Arrow)
                .on_mouse_move(cx.listener(Self::over_bar))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    h_flex()
                        .gap(px(5.0))
                        .items_center()
                        .child(Icon::new(L::Scissors).size(px(12.5)).text_color(rgba(0xE2E8F0FF)))
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(0xF8FAFC)).child("EasySnip")),
                )
                .child(div().w(px(1.0)).h(px(14.0)).bg(rgba(0xFFFFFF1F)))
                .child(div().size(px(13.0)).rounded_full().bg(swatch).border_1().border_color(rgba(0xFFFFFFCC)))
                .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(rgb(0xE5E7EB)).child(picked.0.clone()))
                .child(
                    div()
                        .id("snip-copy-hex")
                        .px(px(8.0))
                        .py(px(2.5))
                        .rounded_full()
                        .bg(rgba(0xFFFFFF18))
                        .border_1()
                        .border_color(rgba(0xFFFFFF20))
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(0xF8FAFC))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgba(0xFFFFFF28)))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, window, cx| {
                            cx.stop_propagation();
                            me.copy_colour(colour_px, window, cx);
                        }))
                        .child(t!("Hex kopyala")),
                )
                .child(div().text_size(px(11.0)).text_color(rgba(0x9CA3AFFF)).child(if self.tool == Tool::Window { t!("Bir pencereye tıklayın · Esc") } else { t!("Sürükleyin · W pencere · C renk · Esc") })),
        );

        // the window a click would take
        if self.tool == Tool::Window
            && self.pointing
            && let Some((x, y, w, h)) = window_at(&self.frames, self.hover_px, (self.cap.width, self.cap.height))
        {
            root = root.child(div().absolute().left(px(x as f32 / scale)).top(px(y as f32 / scale)).w(px(w as f32 / scale)).h(px(h as f32 / scale)).border_2().border_color(rgb(0xF8FAFC)).bg(rgba(0xFFFFFF14)));
        }
        // the marks, the one being drawn among them
        let drawing = match self.drag_mode {
            DragMode::Marking { from } => mark_of(self.tool, from, self.hover_px, self.thickness()),
            _ => None,
        };
        for mark in self.marks.iter().copied().chain(drawing) {
            root = root.child(match mark {
                Mark::Blur { x, y, w, h } => self.blurred(x, y, w, h).into_any_element(),
                Mark::Arrow { from, to, thick } => arrow(snip_ocr::arrow_strokes(from, to, thick), thick as f32 / scale, scale).into_any_element(),
            });
        }

        if let Some((sx, sy, sw, sh)) = sel {
            let lx = sx as f32 / scale;
            let ly = sy as f32 / scale;
            let lw = sw as f32 / scale;
            let lh = sh as f32 / scale;
            let ocr_busy = self.ocr_busy;

            let act_btn = |id: &'static str, icon: L, label: &'static str, primary: bool| {
                h_flex()
                    .id(id)
                    .h(px(28.0))
                    .px(px(9.5))
                    .gap(px(5.0))
                    .items_center()
                    .rounded(px(7.0))
                    .bg(if primary { rgb(0xF4F4F5) } else { rgba(0xFFFFFF14) })
                    .border_1()
                    .border_color(if primary { rgb(0xFFFFFF) } else { rgba(0xFFFFFF1A) })
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.88))
                    .child(Icon::new(icon).size(px(12.0)).text_color(if primary { rgb(0x09090B) } else { rgb(0xF4F4F5) }))
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(if primary { rgb(0x09090B) } else { rgb(0xF4F4F5) }).child(label))
            };

            let bar_y = if ly + lh + 48.0 < h_lp { ly + lh + 10.0 } else { (ly - 44.0).max(16.0) };
            let bar_x = (lx + lw - 470.0).max(16.0).min((w_lp - 480.0).max(16.0));
            let tool = self.tool;
            let corner_len = 12.0_f32.min(lw * 0.25).min(lh * 0.25).max(4.0);
            let corner_col = rgba(0xFFFFFFD8);
            let dims_top = if ly >= 26.0 { px(-24.0) } else { px(6.0) };

            root = root
                .child(
                    div()
                        .absolute()
                        .left(px(lx))
                        .top(px(ly))
                        .w(px(lw))
                        .h(px(lh))
                        .border_1()
                        .border_color(rgba(0xFFFFFF80))
                        .bg(rgba(0xFFFFFF06))
                        // Subtle dark outer halo for crisp legibility on bright wallpapers without harsh blue
                        .child(
                            div()
                                .absolute()
                                .inset(px(-1.0))
                                .border_1()
                                .border_color(rgba(0x00000040)),
                        )
                        // Subtle L-corner precision crop brackets
                        .child(div().absolute().left(px(-1.0)).top(px(-1.0)).w(px(corner_len)).h(px(1.75)).bg(corner_col))
                        .child(div().absolute().left(px(-1.0)).top(px(-1.0)).w(px(1.75)).h(px(corner_len)).bg(corner_col))
                        .child(div().absolute().right(px(-1.0)).top(px(-1.0)).w(px(corner_len)).h(px(1.75)).bg(corner_col))
                        .child(div().absolute().right(px(-1.0)).top(px(-1.0)).w(px(1.75)).h(px(corner_len)).bg(corner_col))
                        .child(div().absolute().left(px(-1.0)).bottom(px(-1.0)).w(px(corner_len)).h(px(1.75)).bg(corner_col))
                        .child(div().absolute().left(px(-1.0)).bottom(px(-1.0)).w(px(1.75)).h(px(corner_len)).bg(corner_col))
                        .child(div().absolute().right(px(-1.0)).bottom(px(-1.0)).w(px(corner_len)).h(px(1.75)).bg(corner_col))
                        .child(div().absolute().right(px(-1.0)).bottom(px(-1.0)).w(px(1.75)).h(px(corner_len)).bg(corner_col))
                        .child(
                            div()
                                .absolute()
                                .left(px(4.0))
                                .top(dims_top)
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(5.0))
                                .bg(rgba(0x111318CC))
                                .border_1()
                                .border_color(rgba(0xFFFFFF22))
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(0xE5E7EB))
                                .child(format!("{sw} × {sh}")),
                        ),
                )
                .when(self.drag_mode == DragMode::Selected, |d| {
                    d.child(
                        h_flex()
                            .id("snip-actions")
                            .absolute()
                            .left(px(bar_x))
                            .top(px(bar_y))
                            .p(px(5.0))
                            .gap(px(5.0))
                            .rounded(px(10.0))
                            .bg(rgba(0x111318F0))
                            .border_1()
                            .border_color(rgba(0xFFFFFF24))
                            .cursor(CursorStyle::Arrow)
                            .on_mouse_move(cx.listener(Self::over_bar))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(act_btn("snip-act-copy", L::Copy, t!("Kopyala"), true).on_mouse_down(MouseButton::Left, cx.listener(|me, _, window, cx| {
                                cx.stop_propagation();
                                me.copy(window, cx);
                            })))
                            .child(act_btn("snip-act-ocr", L::FileText, if ocr_busy { "OCR..." } else { t!("Metni oku (OCR)") }, false).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |me, _, window, cx| {
                                    cx.stop_propagation();
                                    if me.ocr_busy {
                                        return;
                                    }
                                    me.ocr_busy = true;
                                    cx.notify();
                                    let cap = me.picture();
                                    let this_snip = window.window_handle().window_id();
                                    cx.spawn(async move |_, cx| {
                                        let res = cx.background_executor().spawn(async move { cap.ocr_crop(sx, sy, sw, sh) }).await;
                                        let _ = cx.update(|cx| {
                                            // cancelled while the text was read: copy nothing, and leave a newer snip open
                                            if cx.try_global::<SnipState>().is_none_or(|s| s.windows.iter().all(|w| w.window_id() != this_snip)) {
                                                return;
                                            }
                                            match res {
                                                Ok(txt) if !txt.is_empty() => {
                                                    rf_win::sysstatus::clipboard::copy_text_to_clipboard(&txt);
                                                    super::osd::show(super::osd::OsdKind::Done(L::FileText, t!("EasySnip metni kopyalandı"), true));
                                                }
                                                Ok(_) => {
                                                    super::osd::show(super::osd::OsdKind::Done(L::FileText, t!("Metin bulunamadı"), false));
                                                }
                                                Err(e) => {
                                                    log::warn!("easysnip ocr failed: {e}");
                                                    super::osd::failed(t!("Metin okunamadı"), e);
                                                }
                                            }
                                            close(cx);
                                        });
                                    })
                                    .detach();
                                }),
                            ))
                            .child(act_btn("snip-act-arrow", L::ArrowUpRight, t!("Ok (A)"), tool == Tool::Arrow).on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                                cx.stop_propagation();
                                me.use_tool(Tool::Arrow, cx);
                            })))
                            .child(act_btn("snip-act-blur", L::EyeOff, t!("Bulanıklaştır (B)"), tool == Tool::Blur).on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                                cx.stop_propagation();
                                me.use_tool(Tool::Blur, cx);
                            })))
                            .child(act_btn("snip-act-save", L::Download, t!("PNG kaydet"), false).on_mouse_down(MouseButton::Left, cx.listener(|me, _, window, cx| {
                                cx.stop_propagation();
                                me.save(window, cx);
                            })))
                            .child(act_btn("snip-act-close", L::X, t!("İptal"), false).on_mouse_down(MouseButton::Left, |_, window, cx| {
                                cx.stop_propagation();
                                dismiss(window, cx);
                            })),
                    )
                });
        }

        if let Some((sx, sy, sw, sh)) = sel {
            // the eight places the selection is pulled by
            for (fx, fy) in [(0.0, 0.0), (0.5, 0.0), (1.0, 0.0), (0.0, 0.5), (1.0, 0.5), (0.0, 1.0), (0.5, 1.0), (1.0, 1.0)] {
                let (cx_, cy_) = ((sx as f32 + sw as f32 * fx) / scale, (sy as f32 + sh as f32 * fy) / scale);
                root = root.child(div().absolute().left(px(cx_ - 3.5)).top(px(cy_ - 3.5)).size(px(7.0)).bg(rgb(0xF8FAFC)).border_1().border_color(rgba(0x00000080)));
            }
        }
        if self.pointing && self.drag_mode != DragMode::Selected {
            root = root.child(self.loupe(w_lp, h_lp));
        }

        root.into_any_element()
    }
}

pub fn launch(cx: &mut App) {
    if cx.has_global::<SnipState>() {
        close(cx);
        return;
    }
    // every monitor is pictured before any overlay is shown, so that none is in another's picture (the primary one first)
    let shots: Vec<_> = rf_win::dock::monitors::displays()
        .into_iter()
        .filter_map(|d| Some((snip_ocr::capture_screen(d.info.rect)?, d.info)))
        .collect();
    let windows: Vec<_> = shots.into_iter().enumerate().filter_map(|(i, (cap, info))| open_overlay(cap, info, i == 0, cx)).collect();
    if windows.is_empty() {
        super::panel_parts::open_uri("ms-screenclip:");
        return;
    }
    cx.set_global(SnipState { windows });
}

fn open_overlay(cap: CapturedScreen, info: rf_win::dock::system::MonitorInfo, focus: bool, cx: &mut App) -> Option<WindowHandle<SnipView>> {
    let bounds = info.rect;
    let scale = (info.dpi.max(96) as f32) / 96.0;
    let (lx, ly, lw, lh) = (bounds.left as f32 / scale, bounds.top as f32 / scale, bounds.width() as f32 / scale, bounds.height() as f32 / scale);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(lx), px(ly)), size(px(lw), px(lh))))),
        window_min_size: Some(size(px(1.0), px(1.0))),
        display_id: Some(DisplayId::new(info.handle as u64)),
        titlebar: None,
        focus,
        show: true,
        kind: WindowKind::PopUp,
        window_background: WindowBackgroundAppearance::Transparent,
        window_decorations: Some(WindowDecorations::Client),
        ..Default::default()
    };
    let win = cx
        .open_window(opts, move |window, cx| {
            let view = cx.new(move |cx| SnipView::new(cap, bounds, scale, cx));
            if focus {
                let fh = view.read(cx).focus_handle.clone();
                window.focus(&fh, cx);
                window.activate_window();
            }
            view
        })
        .ok()?;
    let hwnd = win
        .update(cx, |_, window, _| crate::look::window::hwnd_of(window))
        .unwrap_or(0);
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            let _ = rf_win::dock::island::place_behind(hwnd, bounds, 0);
        });
    }
    Some(win)
}

fn dismiss(window: &mut Window, cx: &mut App) {
    window.remove_window();
    close(cx);
}

pub fn close(cx: &mut App) {
    if !cx.has_global::<SnipState>() {
        return;
    }
    for win in cx.remove_global::<SnipState>().windows {
        // (the window whose event this is cannot be reached from inside it)
        if win.update(cx, |_, window, _| window.remove_window()).is_err() {
            cx.defer(move |cx| {
                let _ = win.update(cx, |_, window, _| window.remove_window());
            });
        }
    }
}

pub fn window_ids(cx: &App) -> Vec<WindowId> {
    cx.try_global::<SnipState>().map(|s| s.windows.iter().map(|w| w.window_id()).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{BOTTOM, LEFT, RIGHT, Rect, TOP, Tool, adjusted, grab, mark_of, window_at};

    #[test]
    fn a_window_is_the_topmost_under_the_pointer_and_a_click_leaves_no_mark() {
        let frames = [Rect { left: 50, top: 50, right: 150, bottom: 150 }, Rect { left: -20, top: 0, right: 400, bottom: 300 }];
        assert_eq!(window_at(&frames, (60, 60), (200, 200)), Some((50, 50, 100, 100)));
        assert_eq!(window_at(&frames, (10, 10), (200, 200)), Some((0, 0, 200, 200)), "cut to the screen");
        assert_eq!(window_at(&frames[..1], (10, 10), (200, 200)), None);
        assert!(mark_of(Tool::Arrow, (5, 5), (6, 6), 3).is_none());
        assert!(mark_of(Tool::Blur, (30, 30), (10, 10), 3).is_some());
    }

    #[test]
    fn a_selection_is_taken_by_its_edges_corners_or_middle() {
        let r = (100, 100, 200, 100);
        assert_eq!(grab(r, (103, 98), 8), Some(LEFT | TOP));
        assert_eq!(grab(r, (300, 150), 8), Some(RIGHT));
        assert_eq!(grab(r, (200, 204), 8), Some(BOTTOM));
        assert_eq!(grab(r, (200, 150), 8), Some(0));
        assert_eq!(grab(r, (50, 150), 8), None);
    }

    #[test]
    fn pulling_resizes_and_moving_stays_on_the_screen() {
        let r = (100, 100, 200, 100);
        assert_eq!(adjusted(r, RIGHT | BOTTOM, (10, -5), (1000, 800)), ((100, 100), (310, 195)));
        assert_eq!(adjusted(r, LEFT, (20, 99), (1000, 800)), ((120, 100), (300, 200)));
        assert_eq!(adjusted(r, 0, (-500, 900), (1000, 800)), ((0, 700), (200, 800)));
    }
}
