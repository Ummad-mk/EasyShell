//! Unified HyperGlass OSD HUD: floating click-through glass pill displaying hardware & shell changes
//! (Volume, Mute, Power Mode Efficiency/Balanced/Performance, EasyAwake, DND, Caps/Num/Scroll Lock, Brightness)
//! without stealing focus or blocking mouse input.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::layout::Rect;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL, VK_NUMLOCK, VK_SCROLL};

use super::host;

const OSD_W: f32 = 280.0;
const OSD_H: f32 = 52.0;
const HOLD_MS: u64 = 1450;
const FADE_MS: u64 = 240;

#[derive(Clone, Debug, PartialEq)]
pub enum OsdKind {
    Volume(u8, bool),
    PowerMode(&'static str),
    Brightness(u8),
    Toggle(L, &'static str, bool),
    LockKey(&'static str, bool),
}

impl OsdKind {
    fn icon(&self) -> L {
        match self {
            OsdKind::Volume(_, true) => L::VolumeX,
            OsdKind::Volume(_, false) => L::Volume2,
            OsdKind::PowerMode(m) if m.contains("Efficiency") => L::Leaf,
            OsdKind::PowerMode(m) if m.contains("Balanced") => L::Gauge,
            OsdKind::PowerMode(_) => L::Zap,
            OsdKind::Brightness(_) => L::Sun,
            OsdKind::Toggle(ic, ..) => *ic,
            OsdKind::LockKey(..) => L::Lock,
        }
    }

    fn label(&self) -> String {
        match self {
            OsdKind::Volume(_, true) => "Muted".into(),
            OsdKind::Volume(p, false) => format!("Volume {p}%"),
            OsdKind::PowerMode(m) => format!("Power · {m}"),
            OsdKind::Brightness(p) => format!("Brightness {p}%"),
            OsdKind::Toggle(_, name, on) => format!("{name} {}", if *on { "On" } else { "Off" }),
            OsdKind::LockKey(name, on) => format!("{name} {}", if *on { "ON" } else { "OFF" }),
        }
    }

    fn fraction(&self) -> Option<f32> {
        match self {
            OsdKind::Volume(_, true) => Some(0.0),
            OsdKind::Volume(p, false) | OsdKind::Brightness(p) => Some((*p as f32 / 100.0).clamp(0.0, 1.0)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
struct OsdEvent {
    kind: OsdKind,
    seq: u64,
}

static PENDING: Mutex<Option<OsdEvent>> = Mutex::new(None);
static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Pushes an OSD pill notification from any Dock control or watcher.
pub fn show(kind: OsdKind) {
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed).wrapping_add(1);
    let mut g = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    *g = Some(OsdEvent { kind, seq });
}

fn lock_key_states() -> [bool; 3] {
    unsafe {
        [
            (GetKeyState(VK_CAPITAL.0 as i32) & 1) != 0,
            (GetKeyState(VK_NUMLOCK.0 as i32) & 1) != 0,
            (GetKeyState(VK_SCROLL.0 as i32) & 1) != 0,
        ]
    }
}

/// Computes OSD placement rectangle (physical device px) centered near top EasyBar or bottom work area.
pub fn osd_rect(work: Rect, scale: f32, top_bar: bool) -> Rect {
    let w_px = (OSD_W * scale).round() as i32;
    let h_px = (OSD_H * scale).round() as i32;
    let x = work.left + (work.width() - w_px) / 2;
    let y = if top_bar {
        work.top + (12.0 * scale).round() as i32
    } else {
        work.bottom - h_px - (24.0 * scale).round() as i32
    };
    Rect::from_xywh(x, y, w_px, h_px)
}

pub fn opacity_at(elapsed_ms: u64) -> f32 {
    if elapsed_ms <= 90 {
        (elapsed_ms as f32 / 90.0).clamp(0.0, 1.0)
    } else if elapsed_ms <= HOLD_MS {
        1.0
    } else {
        let fade = (elapsed_ms - HOLD_MS) as f32 / FADE_MS as f32;
        (1.0 - fade).clamp(0.0, 1.0)
    }
}

struct OsdState {
    window: AnyWindowHandle,
    _task: Task<()>,
}

impl Global for OsdState {}

struct OsdView {
    kind: Option<OsdKind>,
    shown_at: Option<Instant>,
    dark: bool,
    emperor: bool,
    emp_dark: bool,
}

impl OsdView {
    fn new() -> Self {
        Self { kind: None, shown_at: None, dark: true, emperor: false, emp_dark: false }
    }
}

impl Render for OsdView {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ref kind) = self.kind else {
            return div().into_any_element();
        };
        let elapsed_ms = self.shown_at.map_or(HOLD_MS + FADE_MS, |t| t.elapsed().as_millis() as u64);
        let alpha = opacity_at(elapsed_ms);
        if alpha <= 0.01 {
            return div().into_any_element();
        }
        window.request_animation_frame();

        let (bg, border, fg, accent, track): (Hsla, Hsla, Hsla, Hsla, Hsla) = if self.emperor {
            let gold: Hsla = rgb(super::look::EMPEROR_GOLD).into();
            if self.emp_dark {
                (rgba(0x09090BEC).into(), gold, rgb(0xFFFFFF).into(), gold, rgba(0xD4AF3733).into())
            } else {
                (rgba(0xFFFFFFF2).into(), gold, rgb(0x09090B).into(), gold, rgba(0xD4AF3733).into())
            }
        } else if self.dark {
            let acc = match kind {
                OsdKind::PowerMode(m) if m.contains("Efficiency") => rgb(0x34D399).into(),
                OsdKind::PowerMode(m) if m.contains("Performance") => rgb(0xF59E0B).into(),
                _ => rgb(0x38BDF8).into(),
            };
            (rgba(0x161B26E8).into(), rgba(0xFFFFFF26).into(), rgb(0xF8FAFC).into(), acc, rgba(0xFFFFFF20).into())
        } else {
            let acc = match kind {
                OsdKind::PowerMode(m) if m.contains("Efficiency") => rgb(0x16A34A).into(),
                OsdKind::PowerMode(m) if m.contains("Performance") => rgb(0xD97706).into(),
                _ => rgb(0x0284C7).into(),
            };
            (rgba(0xF8FAFCF2).into(), rgba(0x0F172A22).into(), rgb(0x0F172A).into(), acc, rgba(0x0F172A18).into())
        };

        let icon = kind.icon();
        let label = kind.label();
        let frac = kind.fraction();

        let (kicker, title, badge): (Option<&'static str>, String, Option<(&'static str, bool)>) = match kind {
            OsdKind::PowerMode(m) => (Some("POWER MODE"), (*m).to_string(), None),
            OsdKind::Toggle(_, name, on) => (None, (*name).to_string(), Some((if *on { "ON" } else { "OFF" }, *on))),
            OsdKind::LockKey(name, on) => (None, (*name).to_string(), Some((if *on { "ON" } else { "OFF" }, *on))),
            OsdKind::Volume(_, true) => (None, "Muted".into(), None),
            OsdKind::Volume(_, false) => (None, "Volume".into(), None),
            OsdKind::Brightness(_) => (None, "Brightness".into(), None),
        };
        let pct_text = match kind {
            OsdKind::Volume(_, true) => Some("0%".to_string()),
            OsdKind::Volume(p, false) | OsdKind::Brightness(p) => Some(format!("{p}%")),
            _ => None,
        };
        let _ = label;

        let muted_fg: Hsla = if self.dark { rgba(0xFFFFFF94).into() } else { rgba(0x0F172A8F).into() };
        let badge_on_bg: Hsla = if self.emperor { rgba(0xD4AF372A).into() } else if self.dark { rgba(0x22C55E2E).into() } else { rgba(0x16A34A22).into() };
        let badge_on_fg: Hsla = if self.emperor { rgb(super::look::EMPEROR_GOLD).into() } else if self.dark { rgb(0x4ADE80).into() } else { rgb(0x15803D).into() };
        let badge_off_bg: Hsla = if self.dark { rgba(0xFFFFFF18).into() } else { rgba(0x0F172A12).into() };

        let body: AnyElement = if let Some(k) = kicker {
            v_flex()
                .flex_shrink_0()
                .gap(px(1.0))
                .child(div().text_size(px(9.5)).line_height(px(11.0)).font_weight(FontWeight::BOLD).text_color(muted_fg).child(k))
                .child(div().text_size(px(12.5)).line_height(px(15.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).whitespace_nowrap().child(title))
                .into_any_element()
        } else if let Some((b_txt, b_on)) = badge {
            h_flex()
                .items_center()
                .gap(px(10.0))
                .child(div().text_size(px(12.5)).line_height(px(15.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).whitespace_nowrap().child(title))
                .child(
                    div()
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded_full()
                        .bg(if b_on { badge_on_bg } else { badge_off_bg })
                        .text_size(px(9.5))
                        .line_height(px(11.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(if b_on { badge_on_fg } else { muted_fg })
                        .child(b_txt),
                )
                .into_any_element()
        } else if let Some(f) = frac {
            v_flex()
                .w(px(172.0))
                .gap(px(5.0))
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(div().text_size(px(12.0)).line_height(px(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(title))
                        .when_some(pct_text, |d, t| {
                            d.child(div().text_size(px(11.5)).line_height(px(13.0)).font_weight(FontWeight::BOLD).text_color(accent).child(t))
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(4.5))
                        .rounded_full()
                        .bg(track)
                        .overflow_hidden()
                        .child(div().h_full().w(relative(f)).rounded_full().bg(accent)),
                )
                .into_any_element()
        } else {
            div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(fg).whitespace_nowrap().child(title).into_any_element()
        };

        div()
            .w(px(OSD_W))
            .h(px(OSD_H))
            .flex()
            .items_center()
            .justify_center()
            .child(
                h_flex()
                    .h(px(44.0))
                    .min_w(px(164.0))
                    .max_w(px(OSD_W - 4.0))
                    .pl(px(9.0))
                    .pr(px(14.0))
                    .gap(px(10.0))
                    .items_center()
                    .rounded_full()
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .opacity(alpha)
                    .child(
                        div()
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded_full()
                            .bg(Hsla { a: 0.16, ..accent })
                            .border_1()
                            .border_color(Hsla { a: 0.30, ..accent })
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(Icon::new(icon).size(px(14.0)).text_color(accent)),
                    )
                    .child(body),
            )
            .into_any_element()
    }
}

pub(super) fn start(cx: &mut App) {
    if cx.has_global::<OsdState>() {
        return;
    }
    let Some(home) = host::home_monitor(cx) else { return };
    let rect = osd_rect(home.work, home.scale, true);
    let (lx, ly, lw, lh) = (rect.left as f32 / home.scale, rect.top as f32 / home.scale, OSD_W, OSD_H);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(lx), px(ly)), size(px(lw), px(lh))))),
        window_min_size: Some(size(px(1.0), px(1.0))),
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
    let Ok(win) = cx.open_window(opts, |_, cx| cx.new(|_| OsdView::new())) else {
        return;
    };
    let hwnd = win
        .update(cx, |_, window, _| {
            raw_window_handle::HasWindowHandle::window_handle(window).ok().and_then(|h| match h.as_raw() {
                raw_window_handle::RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
                _ => None,
            })
        })
        .ok()
        .flatten()
        .unwrap_or(0);
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            let _ = rf_win::dock::island::make_clickthrough(hwnd);
        });
    }
    let any_win: AnyWindowHandle = win.into();
    let entity = win.entity(cx).ok();
    let task = cx.spawn(async move |cx| {
        let mut last_locks = lock_key_states();
        let mut last_vol: Option<(u8, bool)> = None;
        let mut last_seq = SEQ.load(std::sync::atomic::Ordering::Relaxed);
        let mut visible = false;
        let mut hide_at: Option<Instant> = None;
        loop {
            let wait = if rf_win::power_lifecycle::is_suspended() {
                Duration::from_millis(1_000)
            } else {
                Duration::from_millis(120)
            };
            cx.background_executor().timer(wait).await;
            if rf_win::power_lifecycle::is_suspended() || rf_win::power_lifecycle::in_wake_window(1200) {
                continue;
            }
            // Detect keyboard lock toggles
            let cur_locks = lock_key_states();
            if cur_locks != last_locks {
                for (i, (&now_on, &was_on)) in cur_locks.iter().zip(&last_locks).enumerate() {
                    if now_on != was_on {
                        let name = match i {
                            0 => "Caps Lock",
                            1 => "Num Lock",
                            _ => "Scroll Lock",
                        };
                        show(OsdKind::LockKey(name, now_on));
                    }
                }
                last_locks = cur_locks;
            }
            // Detect system master volume / mute changes via lightweight SysState snapshot
            let incoming = {
                let mut g = PENDING.lock().unwrap_or_else(|e| e.into_inner());
                g.take().filter(|ev| ev.seq != last_seq)
            };
            let cont = cx.update(|cx| {
                if !cx.has_global::<OsdState>() {
                    return false;
                }
                let mut event = incoming;
                if let Some(sys) = cx.try_global::<super::sysstate::SysState>()
                    && let Some(ref aud) = sys.audio
                {
                    let pct = if aud.muted { 0 } else { (aud.volume * 100.0).round().clamp(0.0, 100.0) as u8 };
                    let cur = (pct, aud.muted);
                    if let Some(prev) = last_vol
                        && prev != cur
                        && event.is_none()
                    {
                        event = Some(OsdEvent { kind: OsdKind::Volume(cur.0, cur.1), seq: last_seq });
                    }
                    last_vol = Some(cur);
                }

                let full = host::is_fullscreen(cx);
                let dark = host::is_dark(cx);
                let (emperor, emp_dark) = host::effective_panel_emperor(cx);
                let top_bar = cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_top_pill.menu_bar_mode);
                if let Some(ev) = event {
                    last_seq = ev.seq;
                    hide_at = Some(Instant::now() + Duration::from_millis(HOLD_MS + FADE_MS));
                    if let Some(ref ent) = entity {
                        let _ = ent.update(cx, |v, cx| {
                            v.kind = Some(ev.kind);
                            v.shown_at = Some(Instant::now());
                            v.dark = dark;
                            v.emperor = emperor;
                            v.emp_dark = emp_dark;
                            cx.notify();
                        });
                    }
                    if !full && hwnd != 0
                        && let Some(hm) = host::home_monitor(cx)
                    {
                        let r = osd_rect(hm.work, hm.scale, top_bar);
                        let need_show = !visible;
                        visible = true;
                        host::on_message_loop(cx, move || {
                            let _ = rf_win::dock::island::place_behind(hwnd, r, 0);
                            if need_show {
                                rf_win::dock::island::set_visible(hwnd, true);
                            }
                        });
                    }
                } else if visible && (full || hide_at.is_some_and(|deadline| Instant::now() >= deadline)) {
                    visible = false;
                    hide_at = None;
                    if let Some(ref ent) = entity {
                        let _ = ent.update(cx, |v, cx| {
                            v.kind = None;
                            cx.notify();
                        });
                    }
                    if hwnd != 0 {
                        host::on_message_loop(cx, move || {
                            rf_win::dock::island::set_visible(hwnd, false);
                        });
                    }
                }
                true
            });
            if !cont {
                break;
            }
        }
    });
    cx.set_global(OsdState { window: any_win, _task: task });
}

pub(super) fn stop(cx: &mut App) {
    if cx.has_global::<OsdState>() {
        let s = cx.remove_global::<OsdState>();
        let win = s.window;
        let _ = win.update(cx, |_, window, _| window.remove_window());
    }
}

pub(super) fn window_ids(cx: &App) -> Vec<WindowId> {
    cx.try_global::<OsdState>().map(|s| vec![s.window.window_id()]).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{OsdKind, opacity_at, osd_rect};
    use rf_win::dock::layout::Rect;

    #[test]
    fn osd_rect_centers_cleanly_on_top_and_bottom() {
        let work = Rect::new(0, 32, 1920, 1080);
        let top = osd_rect(work, 1.0, true);
        assert_eq!((top.left + top.right) / 2, 960);
        assert!(top.top > 32 && top.top < 100);
        let bot = osd_rect(work, 1.0, false);
        assert!(bot.bottom < 1080 && bot.top > 980);
    }

    #[test]
    fn osd_opacity_fades_in_holds_and_fades_out() {
        assert!(opacity_at(0) < 0.05);
        assert_eq!(opacity_at(200), 1.0);
        assert_eq!(opacity_at(2000), 0.0);
        assert_eq!(OsdKind::PowerMode("Performance").label(), "Power · Performance");
        assert_eq!(OsdKind::PowerMode("Best Power Efficiency").label(), "Power · Best Power Efficiency");
    }
}
