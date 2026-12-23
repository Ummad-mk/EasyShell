//! Unified HyperGlass OSD HUD: floating click-through glass pill displaying hardware & shell changes
//! (Volume, Mute, Power Mode Efficiency/Balanced/Performance, EasyAwake, DND, Caps/Num/Scroll Lock, Brightness)
//! without stealing focus or blocking mouse input. Supports all 8 EasyShell themes.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures::StreamExt;
use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL, VK_NUMLOCK, VK_SCROLL};

use super::host;
use crate::glass_watch::{self, PopupGlass};
use crate::settings::ThemePref;

const OSD_W: f32 = 308.0;
const OSD_H: f32 = 58.0;
const HOLD_MS: u64 = 1450;
const FADE_IN_MS: u64 = 90;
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
static WAKE_TX: OnceLock<Mutex<Option<futures::channel::mpsc::UnboundedSender<()>>>> = OnceLock::new();

fn signal_osd() {
    if let Some(lock) = WAKE_TX.get()
        && let Ok(g) = lock.lock()
        && let Some(tx) = g.as_ref()
    {
        let _ = tx.unbounded_send(());
    }
}

/// Pushes an OSD pill notification from any Dock control or watcher.
pub fn show(kind: OsdKind) {
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed).wrapping_add(1);
    let mut g = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    *g = Some(OsdEvent { kind, seq });
    drop(g);
    signal_osd();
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
    if elapsed_ms <= FADE_IN_MS {
        (elapsed_ms as f32 / FADE_IN_MS as f32).clamp(0.0, 1.0)
    } else if elapsed_ms <= HOLD_MS {
        1.0
    } else {
        let fade = (elapsed_ms - HOLD_MS) as f32 / FADE_MS as f32;
        (1.0 - fade).clamp(0.0, 1.0)
    }
}

struct ThemeStyle {
    bg: Hsla,
    border: Hsla,
    inner_rim: Hsla,
    fg: Hsla,
    muted: Hsla,
    accent: Hsla,
    track: Hsla,
    badge_on_bg: Hsla,
    badge_on_fg: Hsla,
    badge_off_bg: Hsla,
}

fn style_for(theme: ThemePref, dark: bool, op: f32, kind: &OsdKind, sys_accent: Hsla) -> ThemeStyle {
    let gold: Hsla = rgb(super::look::EMPEROR_GOLD).into();
    let semantic_dark = match kind {
        OsdKind::PowerMode(m) if m.contains("Efficiency") => Some(rgb(0x34D399).into()),
        OsdKind::PowerMode(m) if m.contains("Performance") => Some(rgb(0xF59E0B).into()),
        _ => None,
    };
    let semantic_light = match kind {
        OsdKind::PowerMode(m) if m.contains("Efficiency") => Some(rgb(0x16A34A).into()),
        OsdKind::PowerMode(m) if m.contains("Performance") => Some(rgb(0xD97706).into()),
        _ => None,
    };

    match theme {
        ThemePref::Emperor => ThemeStyle {
            bg: rgb(0xFFFFFF).into(),
            border: gold,
            inner_rim: rgba(0xD4AF3728).into(),
            fg: rgb(0x1A1A1A).into(),
            muted: rgb(0x6E5D38).into(),
            accent: semantic_light.unwrap_or(rgb(0xC59B27).into()),
            track: rgba(0xD4AF372C).into(),
            badge_on_bg: rgba(0xD4AF3726).into(),
            badge_on_fg: rgb(0x9A7616).into(),
            badge_off_bg: rgba(0x1A1A1A10).into(),
        },
        ThemePref::EmperorDark => ThemeStyle {
            bg: rgb(0x09090B).into(),
            border: gold,
            inner_rim: rgba(0xD4AF3730).into(),
            fg: rgb(0xFFFFFF).into(),
            muted: rgb(0xD4C59A).into(),
            accent: semantic_dark.unwrap_or(gold),
            track: rgba(0xD4AF372E).into(),
            badge_on_bg: rgba(0xD4AF372A).into(),
            badge_on_fg: gold,
            badge_off_bg: rgba(0xFFFFFF16).into(),
        },
        ThemePref::Black => ThemeStyle {
            bg: rgb(0x000000).into(),
            border: rgba(0xFFFFFF2E).into(),
            inner_rim: rgba(0xFFFFFF12).into(),
            fg: rgb(0xFFFFFF).into(),
            muted: rgba(0xFFFFFFA8).into(),
            accent: semantic_dark.unwrap_or(sys_accent),
            track: rgba(0xFFFFFF26).into(),
            badge_on_bg: rgba(0x22C55E30).into(),
            badge_on_fg: rgb(0x4ADE80).into(),
            badge_off_bg: rgba(0xFFFFFF1A).into(),
        },
        ThemePref::Translucent => {
            let mut bg = super::look::fallback_fill_for(dark, ThemePref::Translucent, op, false).hsla();
            bg.a = (bg.a + 0.34).clamp(0.55, 0.90);
            if dark {
                ThemeStyle {
                    bg,
                    border: rgba(0xFFFFFF30).into(),
                    inner_rim: rgba(0xFFFFFF16).into(),
                    fg: rgb(0xF8FAFC).into(),
                    muted: rgba(0xFFFFFF9C).into(),
                    accent: semantic_dark.unwrap_or(sys_accent),
                    track: rgba(0xFFFFFF22).into(),
                    badge_on_bg: rgba(0x22C55E30).into(),
                    badge_on_fg: rgb(0x4ADE80).into(),
                    badge_off_bg: rgba(0xFFFFFF18).into(),
                }
            } else {
                ThemeStyle {
                    bg,
                    border: rgba(0x0F172A24).into(),
                    inner_rim: rgba(0xFFFFFF70).into(),
                    fg: rgb(0x0F172A).into(),
                    muted: rgba(0x0F172A94).into(),
                    accent: semantic_light.unwrap_or(sys_accent),
                    track: rgba(0x0F172A1A).into(),
                    badge_on_bg: rgba(0x16A34A24).into(),
                    badge_on_fg: rgb(0x15803D).into(),
                    badge_off_bg: rgba(0x0F172A12).into(),
                }
            }
        }
        ThemePref::Acrylic => {
            let mut bg = super::look::fallback_fill_for(dark, ThemePref::Acrylic, op, false).hsla();
            bg.a = (bg.a + 0.38).clamp(0.62, 0.93);
            if dark {
                ThemeStyle {
                    bg,
                    border: rgba(0xFFFFFF34).into(),
                    inner_rim: rgba(0xFFFFFF1C).into(),
                    fg: rgb(0xF8FAFC).into(),
                    muted: rgba(0xFFFFFF9C).into(),
                    accent: semantic_dark.unwrap_or(sys_accent),
                    track: rgba(0xFFFFFF24).into(),
                    badge_on_bg: rgba(0x22C55E30).into(),
                    badge_on_fg: rgb(0x4ADE80).into(),
                    badge_off_bg: rgba(0xFFFFFF1A).into(),
                }
            } else {
                ThemeStyle {
                    bg,
                    border: rgba(0x0F172A28).into(),
                    inner_rim: rgba(0xFFFFFF85).into(),
                    fg: rgb(0x0F172A).into(),
                    muted: rgba(0x0F172A94).into(),
                    accent: semantic_light.unwrap_or(sys_accent),
                    track: rgba(0x0F172A1C).into(),
                    badge_on_bg: rgba(0x16A34A24).into(),
                    badge_on_fg: rgb(0x15803D).into(),
                    badge_off_bg: rgba(0x0F172A12).into(),
                }
            }
        }
        ThemePref::Light | ThemePref::Dark | ThemePref::System => {
            let is_dark = match theme {
                ThemePref::Light => false,
                ThemePref::Dark => true,
                _ => dark,
            };
            if is_dark {
                ThemeStyle {
                    bg: rgba(0x1C1E26EB).into(),
                    border: rgba(0xFFFFFF2A).into(),
                    inner_rim: rgba(0xFFFFFF14).into(),
                    fg: rgb(0xF8FAFC).into(),
                    muted: rgba(0xFFFFFF98).into(),
                    accent: semantic_dark.unwrap_or(sys_accent),
                    track: rgba(0xFFFFFF22).into(),
                    badge_on_bg: rgba(0x22C55E30).into(),
                    badge_on_fg: rgb(0x4ADE80).into(),
                    badge_off_bg: rgba(0xFFFFFF18).into(),
                }
            } else {
                ThemeStyle {
                    bg: rgba(0xF8FAFCF2).into(),
                    border: rgba(0x0F172A22).into(),
                    inner_rim: rgba(0xFFFFFF88).into(),
                    fg: rgb(0x0F172A).into(),
                    muted: rgba(0x0F172A8F).into(),
                    accent: semantic_light.unwrap_or(sys_accent),
                    track: rgba(0x0F172A18).into(),
                    badge_on_bg: rgba(0x16A34A24).into(),
                    badge_on_fg: rgb(0x15803D).into(),
                    badge_off_bg: rgba(0x0F172A12).into(),
                }
            }
        }
    }
}

struct OsdState {
    window: AnyWindowHandle,
    _task: Task<()>,
    _obs: Subscription,
}

impl Global for OsdState {}

struct OsdView {
    hwnd: isize,
    popup: Option<PopupGlass>,
    kind: Option<OsdKind>,
    shown_at: Option<Instant>,
    theme: ThemePref,
    opacity: f32,
    dark: bool,
    hold_scheduled_for: Option<Instant>,
}

impl OsdView {
    fn new(hwnd: isize) -> Self {
        Self {
            hwnd,
            popup: None,
            kind: None,
            shown_at: None,
            theme: ThemePref::System,
            opacity: 0.38,
            dark: true,
            hold_scheduled_for: None,
        }
    }

    fn ensure_glass(&mut self) {
        let needs_glass = !matches!(self.theme, ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark);
        if needs_glass && self.popup.is_none() && self.hwnd != 0 {
            self.popup = Some(PopupGlass::start_dock_panel(self.hwnd, self.dark));
        } else if !needs_glass && self.popup.is_some() {
            self.popup = None;
        }
    }

    fn drop_glass(&mut self) {
        self.popup = None;
        self.hold_scheduled_for = None;
    }
}

impl Render for OsdView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ref kind) = self.kind else {
            return div().into_any_element();
        };
        let elapsed_ms = self.shown_at.map_or(HOLD_MS + FADE_MS, |t| t.elapsed().as_millis() as u64);
        let alpha = opacity_at(elapsed_ms);
        if alpha <= 0.01 {
            return div().into_any_element();
        }
        // Only run display-rate animation frames during fade-in and fade-out (never during the 1360ms flat hold).
        if elapsed_ms < FADE_IN_MS || elapsed_ms >= HOLD_MS {
            window.request_animation_frame();
        } else if self.hold_scheduled_for != self.shown_at {
            self.hold_scheduled_for = self.shown_at;
            let until_fade = Duration::from_millis((HOLD_MS - elapsed_ms).max(16));
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(until_fade).await;
                let _ = this.update(cx, |v, cx| {
                    if v.kind.is_some() {
                        cx.notify();
                    }
                });
            })
            .detach();
        }

        let sys_pal = match self.theme {
            ThemePref::Emperor => crate::theme::Palette::emperor(),
            ThemePref::EmperorDark => crate::theme::Palette::emperor_dark(),
            ThemePref::Black => crate::theme::Palette::black(),
            ThemePref::Light => crate::theme::Palette::light(),
            ThemePref::Dark => crate::theme::Palette::dark(),
            ThemePref::Translucent => crate::theme::Palette::translucent(self.dark, self.opacity),
            ThemePref::Acrylic => crate::theme::Palette::acrylic(self.dark, self.opacity),
            ThemePref::System => {
                if self.dark {
                    crate::theme::Palette::dark()
                } else {
                    crate::theme::Palette::light()
                }
            }
        };
        let st = style_for(self.theme, self.dark, self.opacity, kind, sys_pal.accent);
        let fallback = self.popup.as_ref().is_none_or(|g| g.fallback());
        let bg = if !fallback && matches!(self.theme, ThemePref::Translucent | ThemePref::Acrylic | ThemePref::System | ThemePref::Light | ThemePref::Dark) {
            let mut w = glass_watch::dock_panel_fill(self.dark, false);
            w.a = (w.a + 0.25).clamp(0.42, 0.85);
            w
        } else {
            st.bg
        };

        let icon = kind.icon();
        let _label = kind.label();
        let frac = kind.fraction();

        let (kicker, title, badge): (Option<&'static str>, String, Option<(&'static str, bool)>) = match kind {
            OsdKind::PowerMode(m) => (Some("POWER MODE"), (*m).to_string(), None),
            OsdKind::Toggle(_, name, on) => (Some("STATUS"), (*name).to_string(), Some((if *on { "ON" } else { "OFF" }, *on))),
            OsdKind::LockKey(name, on) => (Some("KEY LOCK"), (*name).to_string(), Some((if *on { "ON" } else { "OFF" }, *on))),
            OsdKind::Volume(_, true) => (None, "Muted".into(), None),
            OsdKind::Volume(_, false) => (None, "Volume".into(), None),
            OsdKind::Brightness(_) => (None, "Brightness".into(), None),
        };
        let pct_text = match kind {
            OsdKind::Volume(_, true) => Some("0%".to_string()),
            OsdKind::Volume(p, false) | OsdKind::Brightness(p) => Some(format!("{p}%")),
            _ => None,
        };

        let body: AnyElement = if let Some((b_txt, b_on)) = badge {
            h_flex()
                .items_center()
                .justify_between()
                .gap(px(14.0))
                .child(
                    v_flex()
                        .gap(px(1.0))
                        .when_some(kicker, |d, k| {
                            d.child(div().text_size(px(8.5)).line_height(px(10.0)).font_weight(FontWeight::BOLD).text_color(st.muted).child(k))
                        })
                        .child(div().text_size(px(13.0)).line_height(px(15.5)).font_weight(FontWeight::SEMIBOLD).text_color(st.fg).whitespace_nowrap().child(title)),
                )
                .child(
                    div()
                        .px(px(9.0))
                        .py(px(3.0))
                        .rounded_full()
                        .bg(if b_on { st.badge_on_bg } else { st.badge_off_bg })
                        .border_1()
                        .border_color(if b_on { Hsla { a: 0.35, ..st.badge_on_fg } } else { st.border })
                        .text_size(px(9.5))
                        .line_height(px(11.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(if b_on { st.badge_on_fg } else { st.muted })
                        .child(b_txt),
                )
                .into_any_element()
        } else if let Some(k) = kicker {
            v_flex()
                .flex_shrink_0()
                .gap(px(1.5))
                .child(div().text_size(px(9.0)).line_height(px(10.5)).font_weight(FontWeight::BOLD).text_color(st.muted).child(k))
                .child(div().text_size(px(13.0)).line_height(px(15.5)).font_weight(FontWeight::SEMIBOLD).text_color(st.fg).whitespace_nowrap().child(title))
                .into_any_element()
        } else if let Some(f) = frac {
            v_flex()
                .w(px(184.0))
                .gap(px(5.5))
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(div().text_size(px(12.5)).line_height(px(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(st.fg).child(title))
                        .when_some(pct_text, |d, t| {
                            d.child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded_full()
                                    .bg(Hsla { a: 0.14, ..st.accent })
                                    .text_size(px(10.5))
                                    .line_height(px(12.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(st.accent)
                                    .child(t),
                            )
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(5.5))
                        .rounded_full()
                        .bg(st.track)
                        .overflow_hidden()
                        .child(div().h_full().w(relative(f)).rounded_full().bg(st.accent)),
                )
                .into_any_element()
        } else {
            div().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).text_color(st.fg).whitespace_nowrap().child(title).into_any_element()
        };

        div()
            .w(px(OSD_W))
            .h(px(OSD_H))
            .flex()
            .items_center()
            .justify_center()
            .child(
                h_flex()
                    .h(px(46.0))
                    .min_w(px(182.0))
                    .max_w(px(OSD_W - 4.0))
                    .rounded_full()
                    .bg(bg)
                    .border_1()
                    .border_color(st.border)
                    .opacity(alpha)
                    .child(
                        h_flex()
                            .size_full()
                            .pl(px(9.0))
                            .pr(px(16.0))
                            .gap(px(11.0))
                            .items_center()
                            .rounded_full()
                            .border_1()
                            .border_color(st.inner_rim)
                            .child(
                                div()
                                    .w(px(30.0))
                                    .h(px(30.0))
                                    .rounded_full()
                                    .bg(Hsla { a: 0.18, ..st.accent })
                                    .border_1()
                                    .border_color(Hsla { a: 0.42, ..st.accent })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(Icon::new(icon).size(px(14.5)).text_color(st.accent)),
                            )
                            .child(body),
                    ),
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
    let Ok(win) = cx.open_window(opts, |_, cx| cx.new(|_| OsdView::new(0))) else {
        return;
    };
    let hwnd = win
        .update(cx, |v, window, _| {
            let h = raw_window_handle::HasWindowHandle::window_handle(window)
                .ok()
                .and_then(|h| match h.as_raw() {
                    raw_window_handle::RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
                    _ => None,
                })
                .unwrap_or(0);
            v.hwnd = h;
            h
        })
        .unwrap_or(0);
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            let _ = island::make_popup(hwnd);
        });
    }
    let (wake_tx, mut wake_rx) = futures::channel::mpsc::unbounded::<()>();
    let cell = WAKE_TX.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = Some(wake_tx.clone());
    }

    // Wake OSD immediately when SysState volume changes without polling the UI thread.
    let mut last_vol = cx.try_global::<super::sysstate::SysState>().and_then(|s| s.audio.as_ref()).map(|a| {
        let pct = if a.muted { 0 } else { (a.volume * 100.0).round().clamp(0.0, 100.0) as u8 };
        (pct, a.muted)
    });
    let obs = cx.observe_global::<super::sysstate::SysState>(move |cx| {
        let cur = cx.try_global::<super::sysstate::SysState>().and_then(|s| s.audio.as_ref()).map(|a| {
            let pct = if a.muted { 0 } else { (a.volume * 100.0).round().clamp(0.0, 100.0) as u8 };
            (pct, a.muted)
        });
        if let (Some(prev), Some(now)) = (last_vol, cur)
            && prev != now
        {
            last_vol = Some(now);
            let mut g = PENDING.lock().unwrap_or_else(|e| e.into_inner());
            if g.is_none() {
                let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed).wrapping_add(1);
                *g = Some(OsdEvent { kind: OsdKind::Volume(now.0, now.1), seq });
            }
            drop(g);
            signal_osd();
        } else if cur.is_some() {
            last_vol = cur;
        }
    });

    // Background lock-key monitor: runs off UI thread and NEVER calls cx.update unless lock state changed.
    std::thread::Builder::new().name("rf-osd-locks".into()).spawn(move || {
        rf_win::power_lifecycle::apply_eco_qos();
        let mut last_locks = lock_key_states();
        loop {
            if rf_win::power_lifecycle::is_suspended() {
                rf_win::power_lifecycle::wait_while_suspended(Duration::from_secs(60));
                last_locks = lock_key_states();
                continue;
            }
            let wait = rf_win::power_lifecycle::tier_duration(
                Duration::from_millis(250),
                Duration::from_millis(450),
                Duration::from_millis(650),
            );
            std::thread::sleep(wait);
            if rf_win::power_lifecycle::is_suspended() || rf_win::power_lifecycle::in_wake_window(1_200) {
                continue;
            }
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
        }
    }).ok();

    let any_win: AnyWindowHandle = win.into();
    let entity = win.entity(cx).ok();
    let task = cx.spawn(async move |cx| {
        let mut last_seq = SEQ.load(std::sync::atomic::Ordering::Relaxed);
        let mut visible = false;
        let mut hide_at: Option<Instant> = None;
        loop {
            // If hidden, wait indefinitely with ZERO wakeups until signal_osd() triggers!
            if !visible {
                if wake_rx.next().await.is_none() {
                    break;
                }
            } else if let Some(deadline) = hide_at {
                let now = Instant::now();
                if now < deadline {
                    let rem = deadline.saturating_duration_since(now).min(Duration::from_millis(250));
                    futures::select! {
                        msg = wake_rx.next() => {
                            if msg.is_none() { break; }
                        }
                        _ = futures::FutureExt::fuse(cx.background_executor().timer(rem)) => {}
                    }
                }
            }
            while wake_rx.try_recv().is_ok() {}
            if rf_win::power_lifecycle::is_suspended() || rf_win::power_lifecycle::in_wake_window(1_200) {
                continue;
            }
            let incoming = {
                let mut g = PENDING.lock().unwrap_or_else(|e| e.into_inner());
                g.take().filter(|ev| ev.seq != last_seq)
            };
            if incoming.is_none() && !visible {
                continue;
            }
            let cont = cx.update(|cx| {
                if !cx.has_global::<OsdState>() {
                    return false;
                }
                let full = host::is_fullscreen(cx);
                let theme = host::effective_panel_theme(cx);
                let opacity = host::effective_panel_opacity(cx);
                let sys_dark = host::is_dark(cx);
                let dark = match theme {
                    ThemePref::Light | ThemePref::Emperor => false,
                    ThemePref::Dark | ThemePref::Black | ThemePref::EmperorDark => true,
                    ThemePref::System | ThemePref::Translucent | ThemePref::Acrylic => sys_dark,
                };
                let top_bar = cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_top_pill.menu_bar_mode);
                if let Some(ev) = incoming {
                    last_seq = ev.seq;
                    hide_at = Some(Instant::now() + Duration::from_millis(HOLD_MS + FADE_MS));
                    if let Some(ref ent) = entity {
                        let _ = ent.update(cx, |v, cx| {
                            v.kind = Some(ev.kind);
                            v.shown_at = Some(Instant::now());
                            v.hold_scheduled_for = None;
                            v.theme = theme;
                            v.opacity = opacity;
                            v.dark = dark;
                            v.ensure_glass();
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
                            v.drop_glass();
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
    cx.set_global(OsdState { window: any_win, _task: task, _obs: obs });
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
