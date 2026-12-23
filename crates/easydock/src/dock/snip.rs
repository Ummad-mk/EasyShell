//! Instant Region Snip, Offline Windows OCR & Pixel Eyedropper overlay triggered from EasyBar (`easybar-snip-btn`).
//! Captures the primary display desktop into memory immediately so selection works cleanly over menus/hover states.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::layout::Rect;
use rf_win::dock::snip_ocr::{self, CapturedScreen};

use super::host;

struct SnipState {
    window: AnyWindowHandle,
}

impl Global for SnipState {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragMode {
    None,
    Drawing,
    Selected,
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
    ocr_busy: bool,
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
            ocr_busy: false,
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
        let (hx, hy) = self.hover_px;
        let picked = self.cap.pixel_hex_at(hx, hy).unwrap_or_else(|| ("#000000".into(), 0, 0, 0));
        let swatch = rgb((u32::from(picked.1) << 16) | (u32::from(picked.2) << 8) | u32::from(picked.3));
        let w_lp = self.bounds.width() as f32 / scale;
        let h_lp = self.bounds.height() as f32 / scale;

        let mut root = div()
            .id("snip-overlay")
            .track_focus(&self.focus_handle)
            .relative()
            .w(px(w_lp))
            .h(px(h_lp))
            .cursor_crosshair()
            .bg(rgba(0x00000068))
            .on_key_down(|ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    dismiss(window, cx);
                }
            })
            .on_mouse_down(MouseButton::Left, cx.listener(|me, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                let pt = me.to_phys(ev.position);
                me.start_px = pt;
                me.cur_px = pt;
                me.hover_px = pt;
                me.drag_mode = DragMode::Drawing;
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|me, ev: &MouseMoveEvent, _, cx| {
                let pt = me.to_phys(ev.position);
                me.hover_px = pt;
                if me.drag_mode == DragMode::Drawing {
                    me.cur_px = pt;
                }
                cx.notify();
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|me, ev: &MouseUpEvent, _, cx| {
                let pt = me.to_phys(ev.position);
                if me.drag_mode == DragMode::Drawing {
                    me.cur_px = pt;
                    if me.selected_rect().is_some() {
                        me.drag_mode = DragMode::Selected;
                    } else {
                        me.drag_mode = DragMode::None;
                    }
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Right, |_, window, cx| {
                cx.stop_propagation();
                dismiss(window, cx);
            });

        // Eyedropper & Esc hint HUD pill top-center
        root = root.child(
            h_flex()
                .id("snip-hud")
                .absolute()
                .top(px(18.0))
                .left(px((w_lp - 340.0).max(16.0) * 0.5))
                .h(px(36.0))
                .px(px(12.0))
                .gap(px(10.0))
                .items_center()
                .rounded_full()
                .bg(rgba(0x0F172AE6))
                .border_1()
                .border_color(rgba(0xFFFFFF2A))
                .child(div().size(px(14.0)).rounded_full().bg(swatch).border_1().border_color(rgb(0xFFFFFF)))
                .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(rgb(0xF8FAFC)).child(picked.0.clone()))
                .child(
                    div()
                        .id("snip-copy-hex")
                        .px(px(7.0))
                        .py(px(2.5))
                        .rounded_full()
                        .bg(rgba(0x38BDF82E))
                        .text_size(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0x38BDF8))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            if rf_win::sysstatus::clipboard::copy_text_to_clipboard(&picked.0) {
                                super::osd::show(super::osd::OsdKind::Toggle(L::Sparkles, "Color Copied", true));
                            } else {
                                super::osd::show(super::osd::OsdKind::Toggle(L::Sparkles, "Copy Failed", false));
                            }
                            dismiss(window, cx);
                        })
                        .child("Copy Hex"),
                )
                .child(div().text_size(px(10.5)).text_color(rgba(0x94A3B8FF)).child("Drag to snip · Right-click cancel")),
        );

        if let Some((sx, sy, sw, sh)) = sel {
            let lx = sx as f32 / scale;
            let ly = sy as f32 / scale;
            let lw = sw as f32 / scale;
            let lh = sh as f32 / scale;
            let cap_copy = Arc::clone(&self.cap);
            let cap_ocr = Arc::clone(&self.cap);
            let cap_save = Arc::clone(&self.cap);
            let ocr_busy = self.ocr_busy;

            let act_btn = |id: &'static str, icon: L, label: &'static str, accent_bg: bool| {
                h_flex()
                    .id(id)
                    .h(px(28.0))
                    .px(px(9.0))
                    .gap(px(5.0))
                    .items_center()
                    .rounded(px(6.0))
                    .bg(if accent_bg { rgb(0x0284C7) } else { rgba(0xFFFFFF18) })
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.88))
                    .child(Icon::new(icon).size(px(12.5)).text_color(rgb(0xFFFFFF)))
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(0xFFFFFF)).child(label))
            };

            let bar_y = if ly + lh + 48.0 < h_lp { ly + lh + 10.0 } else { (ly - 44.0).max(16.0) };
            let bar_x = (lx + lw - 310.0).max(16.0).min((w_lp - 320.0).max(16.0));

            root = root
                .child(
                    div()
                        .absolute()
                        .left(px(lx))
                        .top(px(ly))
                        .w(px(lw))
                        .h(px(lh))
                        .border_2()
                        .border_color(rgb(0x38BDF8))
                        .bg(rgba(0xFFFFFF0C))
                        .child(
                            div()
                                .px(px(6.0))
                                .py(px(2.0))
                                .bg(rgba(0x0F172AD8))
                                .text_size(px(10.0))
                                .text_color(rgb(0xE2E8F0))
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
                            .bg(rgba(0x0F172AEF))
                            .border_1()
                            .border_color(rgba(0xFFFFFF2A))
                            .child(act_btn("snip-act-copy", L::Copy, "Copy", true).on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                if cap_copy.copy_crop_to_clipboard(sx, sy, sw, sh) {
                                    super::osd::show(super::osd::OsdKind::Toggle(L::Scissors, "Snip Copied", true));
                                } else {
                                    super::osd::show(super::osd::OsdKind::Toggle(L::Scissors, "Copy Failed", false));
                                }
                                dismiss(window, cx);
                            }))
                            .child(act_btn("snip-act-ocr", L::FileText, if ocr_busy { "OCR..." } else { "OCR Text" }, false).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |me, _, _, cx| {
                                    cx.stop_propagation();
                                    if me.ocr_busy {
                                        return;
                                    }
                                    me.ocr_busy = true;
                                    cx.notify();
                                    let cap = Arc::clone(&cap_ocr);
                                    cx.spawn(async move |_, cx| {
                                        let res = cx.background_executor().spawn(async move { cap.ocr_crop(sx, sy, sw, sh) }).await;
                                        let _ = cx.update(|cx| {
                                            match res {
                                                Ok(txt) if !txt.is_empty() => {
                                                    rf_win::sysstatus::clipboard::copy_text_to_clipboard(&txt);
                                                    super::osd::show(super::osd::OsdKind::Toggle(L::FileText, "OCR Text Copied", true));
                                                }
                                                Ok(_) => {
                                                    super::osd::show(super::osd::OsdKind::Toggle(L::FileText, "No Text Detected", false));
                                                }
                                                Err(e) => {
                                                    log::warn!("snip ocr failed: {e}");
                                                    super::osd::show(super::osd::OsdKind::Toggle(L::FileText, "OCR Failed", false));
                                                }
                                            }
                                            close(cx);
                                        });
                                    })
                                    .detach();
                                }),
                            ))
                            .child(act_btn("snip-act-save", L::Download, "Save PNG", false).on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                dismiss(window, cx);
                                let cap = Arc::clone(&cap_save);
                                let out = screenshot_save_path();
                                cx.spawn(async move |cx| {
                                    let res = cx.background_executor().spawn(async move { cap.save_crop_png(sx, sy, sw, sh, &out) }).await;
                                    match res {
                                        Ok(()) => super::osd::show(super::osd::OsdKind::Toggle(L::Download, "Saved Screenshot", true)),
                                        Err(e) => {
                                            log::warn!("snip save failed: {e}");
                                            super::osd::show(super::osd::OsdKind::Toggle(L::Download, "Save Failed", false));
                                        }
                                    }
                                })
                                .detach();
                            }))
                            .child(act_btn("snip-act-close", L::X, "Cancel", false).on_mouse_down(MouseButton::Left, |_, window, cx| {
                                cx.stop_propagation();
                                dismiss(window, cx);
                            })),
                    )
                });
        }

        root.into_any_element()
    }
}

pub fn launch(cx: &mut App) {
    if cx.has_global::<SnipState>() {
        close(cx);
        return;
    }
    let Some(home) = host::home_monitor(cx) else { return };
    let bounds = rf_win::dock::monitors::displays()
        .into_iter()
        .find(|d| d.primary)
        .map(|d| d.info.rect)
        .unwrap_or(home.work);
    let Some(cap) = snip_ocr::capture_screen(bounds) else {
        super::panel_parts::open_uri("ms-screenclip:");
        return;
    };
    let scale = home.scale;
    let (lx, ly, lw, lh) = (bounds.left as f32 / scale, bounds.top as f32 / scale, bounds.width() as f32 / scale, bounds.height() as f32 / scale);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(lx), px(ly)), size(px(lw), px(lh))))),
        window_min_size: Some(size(px(1.0), px(1.0))),
        display_id: cx.primary_display().map(|d| d.id()),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        window_background: WindowBackgroundAppearance::Transparent,
        window_decorations: Some(WindowDecorations::Client),
        ..Default::default()
    };
    let Ok(win) = cx.open_window(opts, move |window, cx| {
        let view = cx.new(move |cx| SnipView::new(cap, bounds, scale, cx));
        let fh = view.read(cx).focus_handle.clone();
        window.focus(&fh, cx);
        window.activate_window();
        view
    }) else {
        return;
    };
    let hwnd = win
        .update(cx, |_, window, _| crate::look::window::hwnd_of(window))
        .unwrap_or(0);
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            let _ = rf_win::dock::island::place_behind(hwnd, bounds, 0);
        });
    }
    cx.set_global(SnipState { window: win.into() });
}

fn dismiss(window: &mut Window, cx: &mut App) {
    if cx.has_global::<SnipState>() {
        cx.remove_global::<SnipState>();
    }
    window.remove_window();
}

pub fn close(cx: &mut App) {
    if cx.has_global::<SnipState>() {
        let s = cx.remove_global::<SnipState>();
        let win = s.window;
        if win.update(cx, |_, window, _| window.remove_window()).is_err() {
            cx.defer(move |cx| {
                let _ = win.update(cx, |_, window, _| window.remove_window());
            });
        }
    }
}

pub fn window_ids(cx: &App) -> Vec<WindowId> {
    cx.try_global::<SnipState>().map(|s| vec![s.window.window_id()]).unwrap_or_default()
}
