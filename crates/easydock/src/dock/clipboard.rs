//! Privacy-safe Clipboard History popup opened from EasyBar: search, pin, 1-click copy, remove, and clear unpinned items, also by
//! the keyboard (arrows, Enter, Ctrl+P, Shift+Delete). Uses `rf_win::sysstatus::clipboard` which skips password managers and
//! Windows excluded clipboard formats automatically. The history lives in memory only. Windows' own list (Win+V) stays one click
//! away.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;
use rf_win::dock::panel as geo;
use rf_win::sysstatus::clipboard::{self, ClipEntry, ClipKind};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON, VK_SPACE};

use super::card::{self, Card};
use super::backdrop::IslandGlass;
use super::host::{self, MonId};
use crate::glass_watch::{self, PopupGlass};
use crate::t;

const CARD_W: f32 = 368.0;
const CARD_H: f32 = 436.0;
const QL_W: f32 = 520.0;
const QL_H: f32 = 420.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum ClipFilter {
    #[default]
    All,
    Images,
    Text,
    Files,
}

impl ClipFilter {
    fn next(self) -> Self {
        match self {
            ClipFilter::All => ClipFilter::Images,
            ClipFilter::Images => ClipFilter::Text,
            ClipFilter::Text => ClipFilter::Files,
            ClipFilter::Files => ClipFilter::All,
        }
    }

    fn label(self) -> &'static str {
        match self {
            ClipFilter::All => "All",
            ClipFilter::Images => "Images",
            ClipFilter::Text => "Text",
            ClipFilter::Files => "Files",
        }
    }

    fn matches(self, e: &ClipEntry) -> bool {
        match self {
            ClipFilter::All => true,
            ClipFilter::Images => matches!(e.kind, ClipKind::Image { .. }),
            ClipFilter::Text => matches!(e.kind, ClipKind::Text) && !rf_core::clip_utils::is_file_path_text(&e.text),
            ClipFilter::Files => matches!(e.kind, ClipKind::Text) && rf_core::clip_utils::is_file_path_text(&e.text),
        }
    }
}

/// The entries the list shows: those with every letter of `query` (capitals do not matter), pinned ones first.
fn listed(entries: &[ClipEntry], query: &str, pins_only: bool) -> Vec<ClipEntry> {
    listed_filtered(entries, query, pins_only, ClipFilter::All)
}

fn listed_filtered(entries: &[ClipEntry], query: &str, pins_only: bool, kind_filter: ClipFilter) -> Vec<ClipEntry> {
    let query = query.trim().to_lowercase();
    let mut list: Vec<ClipEntry> = entries
        .iter()
        .filter(|e| (!pins_only || e.pinned) && kind_filter.matches(e) && (query.is_empty() || e.text.to_lowercase().contains(&query)))
        .cloned()
        .collect();
    list.sort_by_key(|e| !e.pinned);
    list
}

fn qr_image_for_url(url: &str) -> Option<Arc<RenderImage>> {
    let matrix = rf_core::clip_utils::encode_qr(url)?;
    let scale = if matrix.size <= 29 { 6 } else if matrix.size <= 41 { 5 } else { 4 };
    let (w, h, mut rgba) = matrix.render_rgba(scale, 3);
    // GPUI RenderImage expects BGRA byte order.
    for px in rgba.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let buf = image::RgbaImage::from_raw(w, h, rgba)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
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

fn copy_and_close(id: u64, target_hwnd: isize, cx: &mut App) {
    if clipboard::copy_entry_id(id).is_some() {
        cx.defer(dismiss);
        clipboard::paste_into_window(target_hwnd);
    }
}

/// Keeps the history while EasyClip is on the bar or `Win+V` replacement is enabled.
pub fn sync(cx: &mut App) {
    let on = cx.try_global::<crate::settings::Settings>().is_some_and(|s| {
        s.easy_clip_policy.win_v_replace
            || (s.dock_layout_mode == crate::settings::DockLayoutMode::EdgeAndTopPill && s.dock_top_pill.menu_bar_mode && s.dock_top_pill.bar_show_quick_clip)
    });
    clipboard::set_recording(on);
}

// ------------------------------------------------------------------ Quick Look mini window (Spacebar preview)

struct QuickLookHost {
    handle: WindowHandle<QuickLookView>,
    hwnd: isize,
}
impl Global for QuickLookHost {}

fn quick_look_open(cx: &App) -> bool {
    cx.has_global::<QuickLookHost>()
}

fn quick_look_hwnd(cx: &App) -> Option<isize> {
    cx.try_global::<QuickLookHost>().map(|h| h.hwnd)
}

fn close_quick_look(cx: &mut App) {
    if let Some(h) = cx.try_global::<QuickLookHost>().map(|g| g.handle) {
        let _ = cx.remove_global::<QuickLookHost>();
        let _ = h.update(cx, |_, window, _| window.remove_window());
    }
}

fn update_quick_look(entry: ClipEntry, cx: &mut App) {
    if let Some(h) = cx.try_global::<QuickLookHost>().map(|g| g.handle) {
        let _ = h.update(cx, |v, _, cx| {
            if v.entry.id != entry.id {
                v.qr_cache = build_qr_cache(&entry);
                v.status_msg = None;
                v.ocr_busy = false;
                v.entry = entry;
                cx.notify();
            }
        });
    }
}

fn build_qr_cache(entry: &ClipEntry) -> Option<(String, Arc<RenderImage>)> {
    if !matches!(entry.kind, ClipKind::Text) {
        return None;
    }
    let url = rf_core::clip_utils::extract_url(&entry.text)?;
    let img = qr_image_for_url(url)?;
    Some((url.to_string(), img))
}

fn open_quick_look(entry: ClipEntry, clip_hwnd: isize, target_hwnd: isize, cx: &mut App) {
    close_quick_look(cx);
    let dark = host::is_dark(cx);
    let scale = host::home_work(cx).map_or(1.0, |(s, _)| s);
    let work = host::home_work(cx).map_or(Rect::new(0, 0, 1920, 1080), |(_, w)| w);
    let qw = (QL_W * scale).round() as i32;
    let qh = (QL_H * scale).round() as i32;
    let gap = (12.0 * scale).round() as i32;
    let (x, y) = if let Some(cr) = island::rect(clip_hwnd) {
        let prefer_right = cr.right + gap + qw <= work.right;
        let x = if prefer_right {
            cr.right + gap
        } else {
            (cr.left - gap - qw).max(work.left + gap)
        };
        let y = cr.top.clamp(work.top + gap, (work.bottom - gap - qh).max(work.top));
        (x, y)
    } else {
        (work.left + (work.width() - qw) / 2, work.top + (work.height() - qh) / 2)
    };
    let rect = Rect::from_xywh(x, y, qw.max(1), qh.max(1));
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(x as f32 / scale), px(y as f32 / scale)),
            size(px(QL_W), px(QL_H)),
        ))),
        display_id: cx.primary_display().map(|d| d.id()),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    let Ok(handle) = cx.open_window(opts, move |window, cx| {
        let hwnd = crate::look::window::hwnd_of(window);
        cx.new(|cx| QuickLookView::new(hwnd, entry, target_hwnd, dark, cx))
    }) else {
        return;
    };
    let hwnd = handle.update(cx, |v, _, _| v.hwnd).unwrap_or(0);
    cx.set_global(QuickLookHost { handle, hwnd });
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            let _ = island::place(hwnd, rect);
            island::set_visible(hwnd, true);
        });
    }
}

struct QuickLookView {
    hwnd: isize,
    entry: ClipEntry,
    target_hwnd: isize,
    dark: bool,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    qr_cache: Option<(String, Arc<RenderImage>)>,
    ocr_busy: bool,
    status_msg: Option<(String, bool)>,
}

impl QuickLookView {
    fn new(hwnd: isize, entry: ClipEntry, target_hwnd: isize, dark: bool, cx: &mut Context<Self>) -> Self {
        let popup = (hwnd != 0).then(|| PopupGlass::start_dock_panel(hwnd, dark));
        let watch = (hwnd != 0).then(|| glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
        let qr_cache = build_qr_cache(&entry);
        Self { hwnd, entry, target_hwnd, dark, popup, _watch: watch, qr_cache, ocr_busy: false, status_msg: None }
    }

    fn run_ocr(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        if self.ocr_busy {
            return;
        }
        self.ocr_busy = true;
        self.status_msg = Some(("Reading text…".to_string(), true));
        cx.notify();
        let entity = cx.entity().downgrade();
        let expected_id = self.entry.id;
        cx.spawn(async move |_, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { rf_win::dock::snip_ocr::ocr_image_file(&path) })
                .await;
            let (msg, ok) = match res {
                Ok(text) if !text.is_empty() => {
                    let copied = clipboard::copy_text_to_clipboard(&text);
                    let chars = text.chars().count();
                    if copied { (format!("Copied {chars} chars"), true) } else { ("Copy failed".to_string(), false) }
                }
                Ok(_) => ("No text found in image".to_string(), false),
                Err(e) => (e, false),
            };
            let _ = cx.update(|cx| {
                let _ = entity.update(cx, |me, cx| {
                    if me.entry.id == expected_id {
                        me.ocr_busy = false;
                        me.status_msg = Some((msg, ok));
                        cx.notify();
                    }
                });
            });
        })
        .detach();
    }
}

impl Render for QuickLookView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = self.dark;
        let theme = if dark { crate::theme::Palette::dark() } else { crate::theme::Palette::light() };
        let fallback = self.popup.as_ref().is_none_or(|g| g.fallback());
        let fill = glass_watch::dock_panel_fill(dark, fallback);
        let (btn, hover) = card::buttons(dark);
        let text = theme.text;
        let secondary = theme.text_secondary;
        let sep = theme.border;
        let id = self.entry.id;
        let target_hwnd = self.target_hwnd;
        let now = now_secs();
        let time_label = ago(now.saturating_sub(self.entry.copied_unix_secs));
        let src = if self.entry.source_app.is_empty() { "EasyClip".to_string() } else { self.entry.source_app.clone() };
        let ocr_path = match &self.entry.kind {
            ClipKind::Image { preview_path: Some(p), .. } => Some(std::path::PathBuf::from(p)),
            _ => None,
        };
        let status_msg = self.status_msg.clone();

        let (title, meta, body): (String, String, AnyElement) = match &self.entry.kind {
            ClipKind::Image { width: _, height: _, bytes_len, preview_path, .. } => {
                let kb = (*bytes_len).div_ceil(1024);
                let title = "Screenshot".to_string();
                let meta = format!("{src}  ·  {kb} KB  ·  {time_label}");
                let el = if let Some(p) = preview_path {
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .p(px(8.0))
                        .rounded(px(12.0))
                        .bg(if dark { rgba(0x00000040) } else { rgba(0x0F172A0A) })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            img(std::path::PathBuf::from(p))
                                .max_w_full()
                                .max_h_full()
                                .rounded(px(8.0))
                                .object_fit(ObjectFit::Contain),
                        )
                        .into_any_element()
                } else {
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(secondary)
                        .child("Preview image unavailable")
                        .into_any_element()
                };
                (title, meta, el)
            }
            ClipKind::Text => {
                if let Some((url, qr_img)) = self.qr_cache.clone() {
                    let title = "Link Preview · QR Code".to_string();
                    let meta = format!("{src}  ·  {} chars  ·  {time_label}", url.chars().count());
                    let el = v_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .p(px(14.0))
                        .gap(px(12.0))
                        .rounded(px(12.0))
                        .bg(if dark { rgba(0xFFFFFF0C) } else { rgba(0x0F172A08) })
                        .border_1()
                        .border_color(sep)
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .p(px(10.0))
                                .rounded(px(14.0))
                                .bg(rgb(0xFFFFFF))
                                .shadow_md()
                                .child(img(qr_img).size(px(196.0)).object_fit(ObjectFit::Contain)),
                        )
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(secondary).child("Scan with your phone"))
                        .child(
                            div()
                                .w_full()
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(8.0))
                                .bg(if dark { rgba(0x00000038) } else { rgba(0x0F172A0A) })
                                .text_xs()
                                .text_color(text)
                                .truncate()
                                .text_center()
                                .child(url),
                        )
                        .into_any_element();
                    (title, meta, el)
                } else if let Some((r, g, b)) = rf_core::clip_utils::parse_hex_color(&self.entry.text) {
                    let swatch_hex = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                    let rgb_str = rf_core::clip_utils::format_rgb(r, g, b);
                    let hsl_str = rf_core::clip_utils::format_hsl(r, g, b);
                    let rgb_copy = rgb_str.clone();
                    let hsl_copy = hsl_str.clone();
                    let title = format!("Color · {}", self.entry.text.trim());
                    let meta = format!("{src}  ·  {rgb_str}  ·  {time_label}");
                    let el = v_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .p(px(16.0))
                        .gap(px(14.0))
                        .rounded(px(12.0))
                        .bg(if dark { rgba(0xFFFFFF0C) } else { rgba(0x0F172A08) })
                        .border_1()
                        .border_color(sep)
                        .items_center()
                        .justify_center()
                        .child(div().w(px(180.0)).h(px(110.0)).rounded(px(16.0)).bg(rgb(swatch_hex)).border_1().border_color(sep).shadow_md())
                        .child(
                            h_flex()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .id("ql-copy-rgb")
                                        .px(px(12.0))
                                        .py(px(6.0))
                                        .rounded_full()
                                        .bg(btn)
                                        .border_1()
                                        .border_color(sep)
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(hover))
                                        .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                        .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                            cx.stop_propagation();
                                            let _ = clipboard::copy_text_to_clipboard(&rgb_copy);
                                            me.status_msg = Some((format!("Copied {rgb_copy}"), true));
                                            cx.notify();
                                        }))
                                        .child(rgb_str),
                                )
                                .child(
                                    div()
                                        .id("ql-copy-hsl")
                                        .px(px(12.0))
                                        .py(px(6.0))
                                        .rounded_full()
                                        .bg(btn)
                                        .border_1()
                                        .border_color(sep)
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(hover))
                                        .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                        .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                            cx.stop_propagation();
                                            let _ = clipboard::copy_text_to_clipboard(&hsl_copy);
                                            me.status_msg = Some((format!("Copied {hsl_copy}"), true));
                                            cx.notify();
                                        }))
                                        .child(hsl_str),
                                ),
                        )
                        .into_any_element();
                    (title, meta, el)
                } else {
                    let chars = self.entry.text.chars().count();
                    let lines = self.entry.text.lines().count().max(1);
                    let title = "Text Preview".to_string();
                    let meta = format!("{src}  ·  {lines} lines  ·  {chars} chars  ·  {time_label}");
                    let full_text = self.entry.text.clone();
                    let el = v_flex()
                        .id("ql-text-scroll")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scroll()
                        .p(px(12.0))
                        .rounded(px(12.0))
                        .bg(if dark { rgba(0xFFFFFF0C) } else { rgba(0x0F172A08) })
                        .border_1()
                        .border_color(sep)
                        .child(div().text_xs().line_height(px(18.0)).text_color(text).child(full_text))
                        .into_any_element();
                    (title, meta, el)
                }
            }
        };

        v_flex()
            .id("easyclip-quicklook")
            .size_full()
            .p(px(14.0))
            .gap(px(10.0))
            .rounded(crate::theme::RADIUS)
            .overflow_hidden()
            .bg(fill)
            .border_1()
            .border_color(sep)
            .text_color(text)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(1.0))
                            .child(div().text_sm().font_weight(FontWeight::BOLD).truncate().child(title))
                            .child(div().text_size(px(11.0)).text_color(secondary).truncate().child(meta)),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .when_some(ocr_path, |h, p| {
                                h.child(
                                    div()
                                        .id("ql-ocr")
                                        .px(px(10.0))
                                        .py(px(4.0))
                                        .rounded_full()
                                        .bg(btn)
                                        .border_1()
                                        .border_color(sep)
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(text)
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(hover))
                                        .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                        .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                            cx.stop_propagation();
                                            me.run_ocr(p.clone(), cx);
                                        }))
                                        .child(if self.ocr_busy { "Reading…" } else { "Copy Text" }),
                                )
                            })
                            .child(
                                div()
                                    .id("ql-paste")
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded_full()
                                    .bg(theme.accent)
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(gpui_kit::white())
                                    .cursor_pointer()
                                    .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                        cx.stop_propagation();
                                        cx.defer(move |cx| {
                                            close_quick_look(cx);
                                            copy_and_close(id, target_hwnd, cx);
                                        });
                                    })
                                    .child("Paste"),
                            )
                            .child(
                                div()
                                    .id("ql-close")
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded_full()
                                    .bg(btn)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover))
                                    .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                        cx.defer(close_quick_look);
                                    })
                                    .child(Icon::new(L::X).size(px(13.0)).text_color(secondary)),
                            ),
                    ),
            )
            .child(body)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .text_size(px(10.5))
                    .text_color(secondary)
                    .child("Ctrl+Space · Esc to close   ·   Quick Look")
                    .when_some(status_msg, |h, (msg, ok)| {
                        h.child(div().font_weight(FontWeight::SEMIBOLD).text_color(if ok { rgb(0x34D399) } else { rgb(0xF87171) }).child(msg))
                    }),
            )
    }
}

struct ClipView {
    hwnd: isize,
    target_hwnd: isize,
    hovered_id: Option<u64>,
    island: Rc<RefCell<IslandGlass>>,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    _esc_watch: Option<Task<()>>,
    open: bool,
    dragging: bool,
    entries: Vec<ClipEntry>,
    filter_pins_only: bool,
    type_filter: ClipFilter,
    search: Entity<InputState>,
    _search_events: Subscription,
    /// The row the keys are on, in the list as it is shown.
    at: usize,
    scroll: ScrollHandle,
    ec_available: bool,
    ec_peers: Vec<rf_win::easyconnect_ipc::PeerSummary>,
    ec_status_msg: Option<(u64, String, bool)>,
    _ec_task: Option<Task<()>>,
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
            target_hwnd: 0,
            hovered_id: None,
            island,
            popup: None,
            _watch: None,
            _esc_watch: None,
            open: false,
            dragging: false,
            entries: clipboard::entries(),
            filter_pins_only: false,
            type_filter: ClipFilter::All,
            ec_available: false,
            ec_peers: Vec::new(),
            ec_status_msg: None,
            _ec_task: None,
        }
    }

    fn begin_drag(&mut self, cx: &mut Context<Self>) {
        if self.dragging || self.hwnd == 0 {
            return;
        }
        let Some(c0) = geo::cursor() else { return };
        let Some(r0) = island::rect(self.hwnd) else { return };
        self.dragging = true;
        // Release the separate glass backdrop while dragging so no stale frame lags behind.
        self._watch = None;
        self.popup = None;
        cx.notify();
        let hwnd = self.hwnd;
        let (sx0, sy0) = (r0.left, r0.top);
        let (w, h) = (r0.width().max(1), r0.height().max(1));
        cx.spawn(async move |this, cx| {
            let mut last = (sx0, sy0);
            loop {
                cx.background_executor().timer(Duration::from_millis(8)).await;
                let down = geo::any_button_down();
                let cursor = geo::cursor();
                if let Some((cx1, cy1)) = cursor {
                    let nx = sx0 + (cx1 - c0.0);
                    let ny = sy0 + (cy1 - c0.1);
                    if (nx, ny) != last {
                        last = (nx, ny);
                        let rect = Rect::from_xywh(nx, ny, w, h);
                        let _ = cx.update(|cx| {
                            host::on_message_loop(cx, move || {
                                let _ = island::place(hwnd, rect);
                            });
                        });
                    }
                }
                if !down {
                    break;
                }
            }
            let _ = cx.update(|cx| {
                crate::settings::update(cx, |s| {
                    s.easy_clip_pos = Some([last.0, last.1]);
                });
                let dark = host::is_dark(cx);
                let _ = this.update(cx, |me, cx| {
                    me.dragging = false;
                    if me.open && me.hwnd != 0 {
                        me.popup = Some(PopupGlass::start_dock_panel(me.hwnd, dark));
                        me._watch = Some(glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn refresh_entries(&mut self) {
        self.entries = clipboard::entries();
    }

    fn shown(&self, cx: &App) -> Vec<ClipEntry> {
        listed_filtered(&self.entries, &self.search.read(cx).value(), self.filter_pins_only, self.type_filter)
    }

    fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let list = self.shown(cx);
        let row = list.get(self.at.min(list.len().saturating_sub(1))).map(|e| e.id);
        match (ks.key.as_str(), row) {
            ("escape", _) => cx.defer(dismiss),
            ("tab", _) if ks.modifiers.control => {
                self.type_filter = self.type_filter.next();
                self.at = 0;
            }
            ("up", _) => {
                self.at = self.at.saturating_sub(1);
                self.hovered_id = None;
                if quick_look_open(cx)
                    && let Some(selected) = list.get(self.at).cloned()
                {
                    update_quick_look(selected, cx);
                }
            }
            ("down", _) => {
                self.at = (self.at + 1).min(list.len().saturating_sub(1));
                self.hovered_id = None;
                if quick_look_open(cx)
                    && let Some(selected) = list.get(self.at).cloned()
                {
                    update_quick_look(selected, cx);
                }
            }
            ("enter", Some(id)) => copy_and_close(id, self.target_hwnd, cx),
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
        let fg = rf_win::dock::foreground_root();
        if fg != 0 && fg != self.hwnd {
            self.target_hwnd = fg;
        }
        self.open = true;
        self.ec_status_msg = None;
        self.refresh_entries();
        self.at = 0;
        // Poll optional EasyConnect agent strictly off the UI thread; zero impact when absent.
        let ec_entity = cx.entity().downgrade();
        self._ec_task = Some(cx.spawn(async move |_, cx| {
            loop {
                let (available, trusted_peers, merged) = cx
                    .background_executor()
                    .spawn(async move {
                        if rf_win::power_lifecycle::is_suspended() {
                            return (false, Vec::new(), 0usize);
                        }
                        let Ok(status) = rf_win::easyconnect_ipc::status() else {
                            return (false, Vec::new(), 0usize);
                        };
                        let peers = rf_win::easyconnect_ipc::list_peers()
                            .unwrap_or_default()
                            .into_iter()
                            .filter(|p| p.trusted)
                            .collect::<Vec<_>>();
                        let merged = if status.pending_clipboard == 0 { 0 } else { rf_win::easyconnect_ipc::list_incoming_clipboard()
                            .map(|items| clipboard::merge_remote_entries(&items))
                            .unwrap_or(0) };
                        (true, peers, merged)
                    })
                    .await;
                let _ = cx.update(|cx| {
                    let _ = ec_entity.update(cx, |me, cx| {
                        let changed = me.ec_available != available || me.ec_peers != trusted_peers || merged > 0;
                        me.ec_available = available;
                        me.ec_peers = trusted_peers;
                        if merged > 0 {
                            me.refresh_entries();
                        }
                        if changed {
                            cx.notify();
                        }
                    });
                });
                cx.background_executor().timer(Duration::from_millis(1200)).await;
            }
        }));
        self.search.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        if self.popup.is_none() && self.hwnd != 0 {
            self.popup = Some(PopupGlass::start_dock_panel(self.hwnd, dark));
            self._watch = Some(glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
        }
        let hwnd = self.hwnd;
        let entity = cx.entity().downgrade();
        self._esc_watch = Some(cx.spawn(async move |_, cx| {
            // Brief grace so the click/hotkey that opened EasyClip never dismisses it immediately.
            cx.background_executor().timer(Duration::from_millis(160)).await;
            let mut prev_l = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
            let mut prev_r = unsafe { (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0 };
            let mut prev_esc = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
            let mut prev_ql_combo = unsafe {
                (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0
                    && (GetAsyncKeyState(VK_SPACE.0 as i32) as u16 & 0x8000) != 0
            };
            loop {
                cx.background_executor().timer(Duration::from_millis(30)).await;
                let esc_down = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
                let esc_edge = esc_down && !prev_esc;
                prev_esc = esc_down;
                if esc_edge {
                    let closed_ql = cx.update(|cx| {
                        if quick_look_open(cx) {
                            close_quick_look(cx);
                            true
                        } else {
                            false
                        }
                    });
                    if !closed_ql {
                        let _ = cx.update(dismiss);
                        break;
                    }
                    continue;
                }

                // Ctrl+Space Quick Look toggle: closes if open, opens for hovered entry (or selected row) if closed.
                let ctrl_down = unsafe { (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };
                let space_down = unsafe { (GetAsyncKeyState(VK_SPACE.0 as i32) as u16 & 0x8000) != 0 };
                let ql_combo = ctrl_down && space_down;
                let ql_edge = ql_combo && !prev_ql_combo;
                prev_ql_combo = ql_combo;
                if ql_edge {
                    let _ = cx.update(|cx| {
                        if quick_look_open(cx) {
                            close_quick_look(cx);
                        } else if let Some((entry, target_hwnd)) = entity
                            .read_with(cx, |me, cx| {
                                let list = me.shown(cx);
                                let entry = me
                                    .hovered_id
                                    .and_then(|hid| list.iter().find(|e| e.id == hid).cloned())
                                    .or_else(|| list.get(me.at.min(list.len().saturating_sub(1))).cloned())?;
                                Some((entry, me.target_hwnd))
                            })
                            .ok()
                            .flatten()
                        {
                            open_quick_look(entry, hwnd, target_hwnd, cx);
                        }
                    });
                }

                let l_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                let r_down = unsafe { (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                let freshly_clicked = (l_down && !prev_l) || (r_down && !prev_r);
                prev_l = l_down;
                prev_r = r_down;
                if freshly_clicked {
                    let (is_dragging, ql_hwnd) = cx.update(|cx| {
                        let drag = entity.read_with(cx, |me, _| me.dragging).unwrap_or(false);
                        (drag, quick_look_hwnd(cx))
                    });
                    if !is_dragging
                        && hwnd != 0
                        && let Some((cx_px, cy_px)) = geo::cursor()
                    {
                        let inside = |h: isize| {
                            island::rect(h).is_some_and(|r| cx_px >= r.left && cx_px <= r.right && cy_px >= r.top && cy_px <= r.bottom)
                        };
                        let in_clip = inside(hwnd);
                        let in_ql = ql_hwnd.is_some_and(inside);
                        if !in_clip && !in_ql {
                            let _ = cx.update(dismiss);
                            break;
                        }
                    }
                }
            }
        }));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.dragging = false;
        self.hovered_id = None;
        self.ec_status_msg = None;
        self._ec_task = None;
        self._esc_watch = None;
        self._watch = None;
        self.popup = None;
        cx.defer(close_quick_look);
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
        let hover = card::buttons(dark).1;
        let field = if dark { rgba(0xFFFFFF12).into() } else { pal.field_fill().hsla() };
        let sep = pal.separator().hsla();
        let accent = if emperor { rgb(super::look::EMPEROR_GOLD).into() } else { theme.accent };

        let list = self.shown(cx);
        let at = self.at.min(list.len().saturating_sub(1));
        let none = if self.entries.is_empty() { t!("Pano geçmişi boş") } else { t!("Eşleşen yok") };
        let now = now_secs();
        let ec_target_peer = if self.ec_available { self.ec_peers.first().cloned() } else { None };
        let ec_status_msg = self.ec_status_msg.clone();

        let target_hwnd = self.target_hwnd;
        v_flex()
            .id("clip-card")
            .capture_key_down(cx.listener(|me, ev: &KeyDownEvent, _, cx| me.on_key(ev, cx)))
            .size_full()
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
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .id("clip-drag-handle")
                            .flex_1()
                            .min_w_0()
                            .gap(px(7.0))
                            .items_center()
                            .cursor(CursorStyle::OpenHand)
                            .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                                cx.stop_propagation();
                                me.begin_drag(cx);
                            }))
                            .child(Icon::new(L::Copy).size(px(15.0)).text_color(accent))
                            .child(div().text_sm().font_weight(FontWeight::BOLD).child("EasyClip")),
                    )
                    .child(
                        h_flex()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .id("clip-type-filter")
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded_full()
                                    .bg(if self.type_filter != ClipFilter::All { Hsla { a: 0.22, ..accent } } else { field })
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if self.type_filter != ClipFilter::All { accent } else { secondary })
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover))
                                    .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                                        cx.stop_propagation();
                                        me.type_filter = me.type_filter.next();
                                        me.at = 0;
                                        cx.notify();
                                    }))
                                    .child(self.type_filter.label()),
                            )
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
                                    .active(|s| s.opacity(0.72))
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
                                    .active(|s| s.opacity(0.72))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                                        cx.stop_propagation();
                                        clipboard::clear_unpinned();
                                        me.refresh_entries();
                                        cx.notify();
                                    }))
                                    .child(t!("Temizle")),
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
                        let img_thumb = match &entry.kind {
                            ClipKind::Image { preview_path: Some(p), .. } => Some(std::path::PathBuf::from(p)),
                            _ => None,
                        };
                        let preview: String = match &entry.kind {
                            ClipKind::Text => entry.text.lines().take(2).collect::<Vec<_>>().join(" ").chars().take(120).collect(),
                            ClipKind::Image { width: _, height: _, bytes_len, .. } => {
                                let kb = (*bytes_len).div_ceil(1024);
                                format!("Screenshot · {kb} KB")
                            }
                        };
                        let from = if entry.source_app.is_empty() {
                            match &entry.kind {
                                ClipKind::Text => t!("Kopyalanan metin").to_string(),
                                ClipKind::Image { .. } => "Screenshot".to_string(),
                            }
                        } else {
                            entry.source_app.clone()
                        };
                        let origin_device = entry.origin_device.clone();
                        let is_text = matches!(entry.kind, ClipKind::Text);
                        let img_ocr_path = match &entry.kind {
                            ClipKind::Image { preview_path: Some(p), .. } => Some(std::path::PathBuf::from(p)),
                            _ => None,
                        };
                        let text_for_send = if is_text { entry.text.clone() } else { String::new() };
                        let send_peer = if is_text { ec_target_peer.clone() } else { None };
                        let row_status = ec_status_msg
                            .as_ref()
                            .filter(|(eid, _, _)| *eid == id)
                            .map(|(_, msg, ok)| (msg.clone(), *ok));
                        let meta = format!("{from}  ·  {}", ago(now.saturating_sub(entry.copied_unix_secs)));
                        let entry_for_hover = entry.clone();
                        let entry_for_move = entry.clone();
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
                            .on_hover(cx.listener(move |me, hovered: &bool, _, cx| {
                                if *hovered {
                                    me.hovered_id = Some(id);
                                    me.at = row;
                                    if quick_look_open(cx) {
                                        update_quick_look(entry_for_hover.clone(), cx);
                                    }
                                    cx.notify();
                                } else if me.hovered_id == Some(id) {
                                    me.hovered_id = None;
                                }
                            }))
                            .on_mouse_move(cx.listener(move |me, _, _, cx| {
                                if me.hovered_id != Some(id) || me.at != row {
                                    me.hovered_id = Some(id);
                                    me.at = row;
                                    if quick_look_open(cx) {
                                        update_quick_look(entry_for_move.clone(), cx);
                                    }
                                    cx.notify();
                                }
                            }))
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                cx.stop_propagation();
                                copy_and_close(id, target_hwnd, cx);
                            })
                            .when_some(img_thumb, |d, path| {
                                d.child(
                                    img(path)
                                        .w(px(44.0))
                                        .h(px(32.0))
                                        .rounded(px(5.0))
                                        .object_fit(ObjectFit::Cover)
                                        .flex_shrink_0(),
                                )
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
                                    .child(
                                        h_flex()
                                            .gap(px(6.0))
                                            .items_center()
                                            .min_w_0()
                                            .when_some(origin_device, |h, dev| {
                                                h.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded_full()
                                                        .bg(Hsla { a: 0.16, ..accent })
                                                        .text_size(px(10.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(accent)
                                                        .flex_shrink_0()
                                                        .child(format!("from {dev}")),
                                                )
                                            })
                                            .child(div().text_size(px(11.0)).text_color(secondary).truncate().child(meta)),
                                    )
                                    .when_some(row_status, |v, (msg, ok)| {
                                        v.child(
                                            div()
                                                .text_size(px(10.0))
                                                .text_color(if ok { rgb(0x34D399) } else { rgb(0xF87171) })
                                                .truncate()
                                                .child(msg),
                                        )
                                    }),
                            )
                            .when_some(img_ocr_path, |h, path| {
                                h.child(
                                    div()
                                        .id(("clip-ocr", id as usize))
                                        .size(px(24.0))
                                        .rounded(px(6.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(move |s| s.bg(hover))
                                        .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                        .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                            cx.stop_propagation();
                                            let p = path.clone();
                                            me.ec_status_msg = Some((id, "Reading text…".to_string(), true));
                                            cx.notify();
                                            let entity = cx.entity().downgrade();
                                            cx.spawn(async move |_, cx| {
                                                let res = cx
                                                    .background_executor()
                                                    .spawn(async move { rf_win::dock::snip_ocr::ocr_image_file(&p) })
                                                    .await;
                                                let (msg, ok) = match res {
                                                    Ok(t) if !t.is_empty() => {
                                                        if clipboard::copy_text_to_clipboard(&t) {
                                                            (format!("OCR copied ({} chars)", t.chars().count()), true)
                                                        } else {
                                                            ("Copy failed".to_string(), false)
                                                        }
                                                    }
                                                    Ok(_) => ("No text found".to_string(), false),
                                                    Err(e) => (e, false),
                                                };
                                                let _ = cx.update(|cx| {
                                                    let _ = entity.update(cx, |me, cx| {
                                                        me.ec_status_msg = Some((id, msg, ok));
                                                        cx.notify();
                                                    });
                                                });
                                            })
                                            .detach();
                                        }))
                                        .child(Icon::new(L::ScanText).size(px(12.0)).text_color(accent)),
                                )
                            })
                            .when_some(send_peer, |h, peer| {
                                let send_text = text_for_send.clone();
                                h.child(
                                    div()
                                        .id(("clip-send", id as usize))
                                        .size(px(24.0))
                                        .rounded(px(6.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(move |s| s.bg(hover))
                                        .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                            cx.stop_propagation();
                                            let Some(addr) = peer.last_addr.clone() else {
                                                me.ec_status_msg = Some((id, "Peer address unavailable".to_string(), false));
                                                cx.notify();
                                                return;
                                            };
                                            let peer_id = peer.id.clone();
                                            let peer_name = peer.name.clone();
                                            let txt = send_text.clone();
                                            let sensitive = clipboard::is_sensitive_text(&txt);
                                            let entity = cx.entity().downgrade();
                                            cx.spawn(async move |_, cx| {
                                                let res = cx
                                                    .background_executor()
                                                    .spawn(async move {
                                                        rf_win::easyconnect_ipc::send_clipboard(&peer_id, &addr, &txt, sensitive)
                                                    })
                                                    .await;
                                                let (msg, ok) = match res {
                                                    Ok(_) => (format!("Sent to {peer_name}"), true),
                                                    Err(e) => (e.to_string(), false),
                                                };
                                                let _ = cx.update(|cx| {
                                                    let _ = entity.update(cx, |me, cx| {
                                                        me.ec_status_msg = Some((id, msg, ok));
                                                        cx.notify();
                                                    });
                                                });
                                                cx.background_executor().timer(Duration::from_millis(2500)).await;
                                                let _ = cx.update(|cx| {
                                                    let _ = entity.update(cx, |me, cx| {
                                                        if me.ec_status_msg.as_ref().is_some_and(|(eid, _, _)| *eid == id) {
                                                            me.ec_status_msg = None;
                                                            cx.notify();
                                                        }
                                                    });
                                                });
                                            })
                                            .detach();
                                        }))
                                        .child(Icon::new(L::Send).size(px(12.0)).text_color(accent)),
                                )
                            })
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
            .child(div().text_size(px(10.5)).text_color(secondary).child("Ctrl+Space preview · Ctrl+Tab filter · ↑↓ · Enter · Ctrl+P · Shift+Del"))
            .map(|el| card::appear::<ClipView>(el, cx))
    }
}

pub fn toggle(mon: MonId, cx: &mut App) {
    rf_win::sysstatus::clipboard::start();
    card::toggle::<ClipView>(mon, cx);
}

pub fn toggle_home(cx: &mut App) {
    toggle(MonId::HOME, cx);
}

pub fn dismiss(cx: &mut App) {
    card::dismiss::<ClipView>(cx);
}

pub fn stop(cx: &mut App) {
    card::stop::<ClipView>(cx);
}

pub fn window_ids(cx: &App) -> Vec<WindowId> {
    card::window_ids::<ClipView>(cx)
}

impl Card for ClipView {
    const SIZE: (f32, f32) = (CARD_W, CARD_H);
    const TYPES: bool = true;
    fn make(hwnd: isize, island: Rc<RefCell<IslandGlass>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new(hwnd, island, window, cx)
    }
    fn opened(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open(dark, window, cx);
    }
    fn closed(&mut self, cx: &mut Context<Self>) {
        self.close(cx);
    }

    fn saved_pos(cx: &App) -> Option<(i32, i32)> {
        cx.try_global::<crate::settings::Settings>()
            .and_then(|s| s.easy_clip_pos.map(|[x, y]| (x, y)))
    }
}

#[cfg(test)]
mod tests {
    use super::{ClipEntry, ClipFilter, listed, listed_filtered};

    #[test]
    fn the_search_ignores_capitals_and_pins_stand_first() {
        let e = |id, text: &str, pinned| ClipEntry { id, text: text.into(), source_app: String::new(), copied_unix_secs: 0, pinned, kind: super::ClipKind::Text, origin_device: None, remote_event_id: None };
        let all = [e(1, "Hello World", false), e(2, "other", false), e(3, "hello again", true)];
        let ids = |q: &str, pins| listed(&all, q, pins).iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids("", false), [3, 1, 2]);
        assert_eq!(ids(" HELLO ", false), [3, 1]);
        assert_eq!(ids("world", true), [] as [u64; 0]);
    }

    #[test]
    fn type_filter_separates_images_text_and_files() {
        let text = ClipEntry { id: 1, text: "hello".into(), source_app: String::new(), copied_unix_secs: 0, pinned: false, kind: super::ClipKind::Text, origin_device: None, remote_event_id: None };
        let file = ClipEntry { id: 2, text: r"C:\Temp\a.png".into(), source_app: String::new(), copied_unix_secs: 0, pinned: false, kind: super::ClipKind::Text, origin_device: None, remote_event_id: None };
        let shot = ClipEntry { id: 3, text: "Screenshot".into(), source_app: String::new(), copied_unix_secs: 0, pinned: false, kind: super::ClipKind::Image { width: 10, height: 10, bytes_len: 100, preview_path: None, content_hash: None }, origin_device: None, remote_event_id: None };
        let all = [text, file, shot];
        let ids = |f| listed_filtered(&all, "", false, f).iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(ClipFilter::All), [1, 2, 3]);
        assert_eq!(ids(ClipFilter::Images), [3]);
        assert_eq!(ids(ClipFilter::Text), [1]);
        assert_eq!(ids(ClipFilter::Files), [2]);
        assert_eq!(ClipFilter::All.next().next().next().next(), ClipFilter::All);
    }
}
