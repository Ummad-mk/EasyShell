//! Unified rounded-capsule OSD pill displaying EasyShell's own actions
//! (EasyPower Mode, EasyAwake, Do Not Disturb, EasySnip, EasyPocket, EasySpaces)
//! without stealing focus or blocking mouse input. Supports all 8 EasyShell themes.
//! System hardware OSDs (Volume, Brightness, Caps/Num/Scroll/Fn Lock) are intentionally left to Windows.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures::StreamExt;
use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;

use super::host;
use crate::settings::ThemePref;
use crate::t;

const OSD_W: f32 = 400.0;
const OSD_H: f32 = 66.0;
const HOLD_MS: u64 = 1450;
/// A failure has a reason to read; an "Undo" has to be reached with the pointer.
const FAILED_HOLD_MS: u64 = 4_000;
const UNDO_HOLD_MS: u64 = 6_000;
const FADE_IN_MS: u64 = 90;
const FADE_MS: u64 = 240;

#[derive(Clone, Debug, PartialEq)]
pub enum OsdKind {
    Volume(u8, bool),
    PowerMode(&'static str),
    Brightness(u8),
    /// Something that was switched on or off.
    Toggle(L, &'static str, bool),
    /// Something that happened once (`true`) or failed (`false`): there is no "on" or "off" to it.
    Done(L, &'static str, bool),
    /// Something that failed: what was tried, and why it did not work.
    Failed(&'static str, String),
    /// Something that happened and can be taken back ([`offer_undo`]).
    Undoable(L, &'static str),
    LockKey(&'static str, bool),
    Info(L, String),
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
            OsdKind::Toggle(ic, ..) | OsdKind::Done(ic, ..) | OsdKind::Info(ic, ..) | OsdKind::Undoable(ic, _) => *ic,
            OsdKind::Failed(..) => L::TriangleAlert,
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
            OsdKind::Done(_, name, _) | OsdKind::Undoable(_, name) => (*name).to_string(),
            OsdKind::Failed(what, why) => format!("{what}: {why}"),
            OsdKind::Info(_, text) => text.clone(),
        }
    }

    /// How long the message stays before it fades.
    fn hold_ms(&self) -> u64 {
        match self {
            OsdKind::Failed(..) | OsdKind::Done(_, _, false) => FAILED_HOLD_MS,
            OsdKind::Undoable(..) => UNDO_HOLD_MS,
            _ => HOLD_MS,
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

/// Pushes an OSD pill notification from any EasyShell control.
/// System OSDs (Volume, Brightness, Caps/Num/Scroll/Fn Lock) are ignored so Windows' native overlays handle them.
pub fn show(kind: OsdKind) {
    if matches!(kind, OsdKind::Volume(..) | OsdKind::Brightness(..) | OsdKind::LockKey(..)) {
        return;
    }
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed).wrapping_add(1);
    let mut g = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    *g = Some(OsdEvent { kind, seq });
    drop(g);
    signal_osd();
}

/// The one way to say that something did not work: what was tried (`what`) and why (`why`, an error).
pub fn failed(what: &'static str, why: impl std::fmt::Display) {
    show(OsdKind::Failed(what, reason(&why.to_string())));
}

/// The part of an error a person can read: the first line, without the error number, not longer than the message.
fn reason(why: &str) -> String {
    let line = why.lines().next().unwrap_or_default();
    let line = line.split(" (0x").next().unwrap_or(line).split(" (os error").next().unwrap_or(line);
    let line = line.trim().trim_end_matches('.');
    let mut short: String = line.chars().take(52).collect();
    if short.len() < line.len() {
        short.push('…');
    }
    short
}

/// What the button on the message does ("Undo", or what [`offer_action`] names). Only the newest one is kept: a later message
/// replaces it.
#[derive(Default)]
struct Undo {
    act: Option<Box<dyn FnOnce(&mut App)>>,
    button: &'static str,
    /// The button takes something back, and that is said afterwards.
    undoes: bool,
}

impl Global for Undo {}

/// Says that `title` happened and offers "Undo" for a few seconds.
pub fn offer_undo(cx: &mut App, icon: L, title: &'static str, undo: impl FnOnce(&mut App) + 'static) {
    cx.set_global(Undo { act: Some(Box::new(undo)), button: t!("Geri al"), undoes: true });
    show(OsdKind::Undoable(icon, title));
}

/// Says that `title` happened and offers one thing to do about it for a few seconds.
pub fn offer_action(cx: &mut App, icon: L, title: &'static str, button: &'static str, act: impl FnOnce(&mut App) + 'static) {
    cx.set_global(Undo { act: Some(Box::new(act)), button, undoes: false });
    show(OsdKind::Undoable(icon, title));
}

fn take_undo(cx: &mut App) {
    if !cx.has_global::<Undo>() {
        return;
    }
    let undoes = cx.global::<Undo>().undoes;
    let act = cx.global_mut::<Undo>().act.take();
    if let Some(act) = act {
        act(cx);
        if undoes {
            show(OsdKind::Done(L::Undo2, t!("Geri alındı"), true));
        }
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

pub fn opacity_at(elapsed_ms: u64, hold_ms: u64) -> f32 {
    if elapsed_ms <= FADE_IN_MS {
        (elapsed_ms as f32 / FADE_IN_MS as f32).clamp(0.0, 1.0)
    } else if elapsed_ms <= hold_ms {
        1.0
    } else {
        let fade = (elapsed_ms - hold_ms) as f32 / FADE_MS as f32;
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
    let semantic_dark: Option<Hsla> = match kind {
        OsdKind::PowerMode(m) if m.contains("Efficiency") => Some(rgb(0x34D399).into()),
        OsdKind::PowerMode(m) if m.contains("Balanced") => Some(rgb(0x22D3EE).into()),
        OsdKind::PowerMode(_) => Some(rgb(0xF59E0B).into()),
        OsdKind::Failed(..) | OsdKind::Done(_, _, false) => Some(rgb(0xF43F5E).into()),
        OsdKind::Done(_, _, true) => Some(rgb(0x22C55E).into()),
        OsdKind::Undoable(..) => Some(rgb(0x38BDF8).into()),
        OsdKind::Toggle(_, _, true) => Some(rgb(0x34D399).into()),
        _ => None,
    };
    let semantic_light: Option<Hsla> = match kind {
        OsdKind::PowerMode(m) if m.contains("Efficiency") => Some(rgb(0x16A34A).into()),
        OsdKind::PowerMode(m) if m.contains("Balanced") => Some(rgb(0x0284C7).into()),
        OsdKind::PowerMode(_) => Some(rgb(0xD97706).into()),
        OsdKind::Failed(..) | OsdKind::Done(_, _, false) => Some(rgb(0xE11D48).into()),
        OsdKind::Done(_, _, true) => Some(rgb(0x16A34A).into()),
        OsdKind::Undoable(..) => Some(rgb(0x0284C7).into()),
        OsdKind::Toggle(_, _, true) => Some(rgb(0x16A34A).into()),
        _ => None,
    };

    match theme {
        ThemePref::Emperor => ThemeStyle {
            bg: rgb(0xFFFFFF).into(),
            border: gold,
            inner_rim: rgba(0xD4AF3732).into(),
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
            inner_rim: rgba(0xD4AF3738).into(),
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
            border: rgba(0xFFFFFF32).into(),
            inner_rim: rgba(0xFFFFFF14).into(),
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
            bg.a = (op + 0.20).clamp(0.42, 0.80);
            if dark {
                ThemeStyle {
                    bg,
                    border: rgba(0xFFFFFF38).into(),
                    inner_rim: rgba(0xFFFFFF1C).into(),
                    fg: rgb(0xF8FAFC).into(),
                    muted: rgba(0xFFFFFFA6).into(),
                    accent: semantic_dark.unwrap_or(sys_accent),
                    track: rgba(0xFFFFFF22).into(),
                    badge_on_bg: rgba(0x22C55E30).into(),
                    badge_on_fg: rgb(0x4ADE80).into(),
                    badge_off_bg: rgba(0xFFFFFF18).into(),
                }
            } else {
                ThemeStyle {
                    bg,
                    border: rgba(0x0F172A26).into(),
                    inner_rim: rgba(0xFFFFFF82).into(),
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
            bg.a = (op + 0.28).clamp(0.52, 0.86);
            if dark {
                ThemeStyle {
                    bg,
                    border: rgba(0xFFFFFF3C).into(),
                    inner_rim: rgba(0xFFFFFF22).into(),
                    fg: rgb(0xF8FAFC).into(),
                    muted: rgba(0xFFFFFFA6).into(),
                    accent: semantic_dark.unwrap_or(sys_accent),
                    track: rgba(0xFFFFFF24).into(),
                    badge_on_bg: rgba(0x22C55E30).into(),
                    badge_on_fg: rgb(0x4ADE80).into(),
                    badge_off_bg: rgba(0xFFFFFF1A).into(),
                }
            } else {
                ThemeStyle {
                    bg,
                    border: rgba(0x0F172A2A).into(),
                    inner_rim: rgba(0xFFFFFF90).into(),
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
                    bg: rgba(0x181A20DC).into(),
                    border: rgba(0xFFFFFF34).into(),
                    inner_rim: rgba(0xFFFFFF18).into(),
                    fg: rgb(0xF8FAFC).into(),
                    muted: rgba(0xFFFFFFA2).into(),
                    accent: semantic_dark.unwrap_or(sys_accent),
                    track: rgba(0xFFFFFF22).into(),
                    badge_on_bg: rgba(0x22C55E30).into(),
                    badge_on_fg: rgb(0x4ADE80).into(),
                    badge_off_bg: rgba(0xFFFFFF18).into(),
                }
            } else {
                ThemeStyle {
                    bg: rgba(0xF8FAFCE6).into(),
                    border: rgba(0x0F172A24).into(),
                    inner_rim: rgba(0xFFFFFF90).into(),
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

/// Top & bottom tapered luminous specular rim highlights on the OSD pill (matching the reference glow).
fn pill_specular_sheen(accent: Hsla) -> impl IntoElement {
    canvas(
        move |_, _, _| {},
        move |bounds, _, window, _| {
            let x0 = f32::from(bounds.origin.x);
            let y0 = f32::from(bounds.origin.y);
            let w = f32::from(bounds.size.width).max(1.0);
            let h = f32::from(bounds.size.height).max(1.0);
            let start = x0 + w * 0.16;
            let span = w * 0.68;
            let segs = 22usize;
            for i in 0..segs {
                let t0 = i as f32 / segs as f32;
                let t1 = (i + 1) as f32 / segs as f32;
                let mid = (t0 + t1) * 0.5;
                let env = (mid * std::f32::consts::PI).sin().powf(1.6);
                let top_col = Hsla { a: 0.72 * env, ..accent };
                let bot_col = Hsla { a: 0.42 * env, ..accent };
                let sx0 = start + span * t0;
                let sx1 = start + span * t1 + 0.5;

                let mut top = PathBuilder::stroke(px(1.6));
                top.move_to(point(px(sx0), px(y0 + 0.8)));
                top.line_to(point(px(sx1), px(y0 + 0.8)));
                if let Ok(p) = top.build() {
                    window.paint_path(p, top_col);
                }

                let mut bot = PathBuilder::stroke(px(1.3));
                bot.move_to(point(px(sx0), px(y0 + h - 0.8)));
                bot.line_to(point(px(sx1), px(y0 + h - 0.8)));
                if let Ok(p) = bot.build() {
                    window.paint_path(p, bot_col);
                }
            }
        },
    )
    .size_full()
}

struct OsdState {
    window: AnyWindowHandle,
    _task: Task<()>,
}

impl Global for OsdState {}

struct OsdView {
    hwnd: isize,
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
            kind: None,
            shown_at: None,
            theme: ThemePref::System,
            opacity: 0.38,
            dark: true,
            hold_scheduled_for: None,
        }
    }

    fn reset_hold(&mut self) {
        self.hold_scheduled_for = None;
    }
}

impl Render for OsdView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ref kind) = self.kind else {
            return div().into_any_element();
        };
        let hold_ms = kind.hold_ms();
        let elapsed_ms = self.shown_at.map_or(hold_ms + FADE_MS, |t| t.elapsed().as_millis() as u64);
        let alpha = opacity_at(elapsed_ms, hold_ms);
        if alpha <= 0.01 {
            return div().into_any_element();
        }
        // Only run display-rate animation frames during fade-in and fade-out (never during the 1360ms flat hold).
        if elapsed_ms < FADE_IN_MS || elapsed_ms >= hold_ms {
            window.request_animation_frame();
        } else if self.hold_scheduled_for != self.shown_at {
            self.hold_scheduled_for = self.shown_at;
            let until_fade = Duration::from_millis((hold_ms - elapsed_ms).max(16));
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
        // Never attach PopupGlass to the wider OSD host HWND; paint ONLY the exact rounded-full capsule pill
        // so zero rectangular glass halo ever appears around the pill across all 8 themes.
        let bg = st.bg;

        let icon = kind.icon();
        let failed = matches!(kind, OsdKind::Done(_, _, false) | OsdKind::Failed(..));
        let _label = kind.label();
        let frac = kind.fraction();

        let (kicker, title, badge): (Option<&'static str>, String, Option<(&'static str, bool)>) = match kind {
            OsdKind::PowerMode(m) => (Some("POWER MODE"), (*m).to_string(), None),
            OsdKind::Toggle(_, name, on) => (Some("STATUS"), (*name).to_string(), Some((if *on { "ON" } else { "OFF" }, *on))),
            OsdKind::LockKey(name, on) => (Some("KEY LOCK"), (*name).to_string(), Some((if *on { "ON" } else { "OFF" }, *on))),
            OsdKind::Volume(_, true) => (None, "Muted".into(), None),
            OsdKind::Volume(_, false) => (None, "Volume".into(), None),
            OsdKind::Brightness(_) => (None, "Brightness".into(), None),
            OsdKind::Info(_, text) => (Some("INFO"), text.clone(), None),
            OsdKind::Done(_, name, worked) => (Some(if *worked { "DONE" } else { "FAILED" }), (*name).to_string(), None),
            OsdKind::Failed(what, why) => (Some(*what), why.clone(), None),
            OsdKind::Undoable(_, name) => (None, (*name).to_string(), None),
        };
        let pct_text = match kind {
            OsdKind::Volume(_, true) => Some("0%".to_string()),
            OsdKind::Volume(p, false) | OsdKind::Brightness(p) => Some(format!("{p}%")),
            _ => None,
        };
        let status_dot_col = if failed { rgb(0xF43F5E).into() } else { st.accent };
        let show_status_dot = !matches!(kind, OsdKind::Undoable(..) | OsdKind::Toggle(..) | OsdKind::LockKey(..)) && frac.is_none();

        let button = cx.try_global::<Undo>().map_or("", |u| u.button);
        let body: AnyElement = if matches!(kind, OsdKind::Undoable(..)) {
            h_flex()
                .items_center()
                .gap(px(14.0))
                .child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).text_color(st.fg).whitespace_nowrap().child(title))
                .child(
                    div()
                        .id("osd-undo")
                        .px(px(12.0))
                        .py(px(5.0))
                        .rounded_full()
                        .bg(Hsla { a: 0.22, ..st.accent })
                        .border_1()
                        .border_color(Hsla { a: 0.55, ..st.accent })
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(st.fg)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.defer(take_undo))
                        .child(button),
                )
                .into_any_element()
        } else if let Some((b_txt, b_on)) = badge {
            h_flex()
                .items_center()
                .justify_between()
                .gap(px(14.0))
                .child(
                    v_flex()
                        .gap(px(1.0))
                        .when_some(kicker, |d, k| {
                            d.child(div().text_size(px(10.5)).line_height(px(12.5)).font_weight(FontWeight::BOLD).text_color(st.muted).child(k))
                        })
                        .child(div().text_size(px(14.0)).line_height(px(17.0)).font_weight(FontWeight::BOLD).text_color(st.fg).whitespace_nowrap().child(title)),
                )
                .child(
                    h_flex()
                        .px(px(9.0))
                        .py(px(3.5))
                        .gap(px(5.0))
                        .rounded_full()
                        .bg(if b_on { st.badge_on_bg } else { st.badge_off_bg })
                        .border_1()
                        .border_color(if b_on { Hsla { a: 0.45, ..st.badge_on_fg } } else { st.border })
                        .items_center()
                        .child(div().w(px(5.5)).h(px(5.5)).rounded_full().bg(if b_on { st.badge_on_fg } else { st.muted }))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .line_height(px(12.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(if b_on { st.badge_on_fg } else { st.muted })
                                .child(b_txt),
                        ),
                )
                .into_any_element()
        } else if let Some(k) = kicker {
            v_flex()
                .min_w_0()
                .gap(px(1.5))
                .child(div().text_size(px(10.5)).line_height(px(12.5)).font_weight(FontWeight::BOLD).text_color(if failed { rgb(0xF43F5E).into() } else { st.muted }).truncate().child(k))
                .child(div().text_size(px(14.5)).line_height(px(17.5)).font_weight(FontWeight::BOLD).text_color(st.fg).truncate().child(title))
                .into_any_element()
        } else if let Some(f) = frac {
            v_flex()
                .w(px(188.0))
                .gap(px(5.5))
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(div().text_size(px(13.0)).line_height(px(15.0)).font_weight(FontWeight::BOLD).text_color(st.fg).child(title))
                        .when_some(pct_text, |d, t| {
                            d.child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded_full()
                                    .bg(Hsla { a: 0.16, ..st.accent })
                                    .text_size(px(11.0))
                                    .line_height(px(13.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(st.accent)
                                    .child(t),
                            )
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(6.0))
                        .rounded_full()
                        .bg(st.track)
                        .overflow_hidden()
                        .child(div().h_full().w(relative(f)).rounded_full().bg(st.accent)),
                )
                .into_any_element()
        } else {
            div().text_size(px(14.0)).font_weight(FontWeight::BOLD).text_color(st.fg).whitespace_nowrap().child(title).into_any_element()
        };

        div()
            .w(px(OSD_W))
            .h(px(OSD_H))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .relative()
                    .h(px(54.0))
                    .min_w(px(204.0))
                    .max_w(px(OSD_W - 6.0))
                    .rounded_full()
                    .bg(bg)
                    .border_1()
                    .border_color(st.border)
                    .opacity(alpha)
                    .overflow_hidden()
                    // Luminous top & bottom specular accent sheen
                    .child(div().absolute().inset_0().child(pill_specular_sheen(status_dot_col)))
                    .child(
                        h_flex()
                            .size_full()
                            .pl(px(8.0))
                            .pr(px(16.0))
                            .gap(px(12.0))
                            .items_center()
                            .rounded_full()
                            .border_1()
                            .border_color(st.inner_rim)
                            // Glowing double-ring circular accent orb
                            .child(
                                div()
                                    .w(px(38.0))
                                    .h(px(38.0))
                                    .rounded_full()
                                    .bg(Hsla { a: 0.16, ..status_dot_col })
                                    .border_1()
                                    .border_color(Hsla { a: 0.50, ..status_dot_col })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .w(px(30.0))
                                            .h(px(30.0))
                                            .rounded_full()
                                            .bg(status_dot_col)
                                            .border_1()
                                            .border_color(rgba(0xFFFFFF68))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(Icon::new(icon).size(px(15.5)).text_color(gpui_kit::white())),
                                    ),
                            )
                            .child(body)
                            // Glowing right status dot
                            .when(show_status_dot, |d| {
                                d.child(
                                    div()
                                        .w(px(12.0))
                                        .h(px(12.0))
                                        .rounded_full()
                                        .bg(Hsla { a: 0.24, ..status_dot_col })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .flex_shrink_0()
                                        .child(div().w(px(6.5)).h(px(6.5)).rounded_full().bg(status_dot_col)),
                                )
                            }),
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
            if rf_win::power_lifecycle::is_suspended() || rf_win::power_lifecycle::in_wake_window(rf_win::power_lifecycle::Wake::Volume.ms()) {
                rf_win::power_lifecycle::resumed().await;
                // (a visible pill past its time has nothing else to wait for: without this wait the loop took a whole core)
                cx.background_executor().timer(Duration::from_millis(250)).await;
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
                    hide_at = Some(Instant::now() + Duration::from_millis(ev.kind.hold_ms() + FADE_MS));
                    if !matches!(ev.kind, OsdKind::Undoable(..)) {
                        cx.set_global(Undo::default());
                    }
                    if let Some(ref ent) = entity {
                        let _ = ent.update(cx, |v, cx| {
                            v.kind = Some(ev.kind);
                            v.shown_at = Some(Instant::now());
                            v.hold_scheduled_for = None;
                            v.theme = theme;
                            v.opacity = opacity;
                            v.dark = dark;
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
                    cx.set_global(Undo::default());
                    if let Some(ref ent) = entity {
                        let _ = ent.update(cx, |v, cx| {
                            v.kind = None;
                            v.reset_hold();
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
    fn a_reason_is_one_short_line_without_the_error_number() {
        assert_eq!(super::reason("The system cannot find the file specified. (0x80070002)\nat x"), "The system cannot find the file specified");
        assert_eq!(super::reason("Access is denied. (os error 5)"), "Access is denied");
        assert_eq!(super::reason(&"a".repeat(80)).chars().count(), 53);
        assert!(OsdKind::Failed("x", "y".into()).hold_ms() > OsdKind::Done(super::L::Copy, "x", true).hold_ms());
    }

    #[test]
    fn osd_opacity_fades_in_holds_and_fades_out() {
        assert!(opacity_at(0, 1450) < 0.05);
        assert_eq!(opacity_at(200, 1450), 1.0);
        assert_eq!(opacity_at(2000, 1450), 0.0);
        assert_eq!(opacity_at(2000, 4000), 1.0);
        assert_eq!(OsdKind::PowerMode("Performance").label(), "Power · Performance");
        assert_eq!(OsdKind::Done(super::L::Copy, "Copied EasyNote", true).label(), "Copied EasyNote");
        assert_eq!(OsdKind::PowerMode("Best Power Efficiency").label(), "Power · Best Power Efficiency");
    }
}
