//! **EasyIsland**: EasyShell's unified macOS/iOS-style Dynamic Island.
//!
//! Replaces the old Now Playing pill & floating OSD pill with a single morphing capsule inside
//! EasyBar plus a sleek 4-tab expanded popup card (`Media · Timer · Usage · Alerts`).
//!
//! Features:
//! - Form factors: `Idle`, `Compact`, `Split` (two live activities side by side), `Transient`
//!   (preempting alert banner for OSDs & app notifications), and `Expanded`.
//! - Visual style: `Adaptive` (follows active EasyShell theme/glass) or `ClassicBlack` (`#000000`).
//! - Hardware OSDs: Volume, Brightness, Caps/Num/Scroll Lock, Charger, Power Mode, DND, Screenshot,
//!   EasyPocket copy — all routed through `push_alert` with zero startup noise.
//! - Notifications: transient ~4s banner morph triggered by Windows toast folder changes (respects DND).
//! - Unified Timers: mirrors `cal_view`'s Focus/Pomodoro timer AND adds quick countdowns + stopwatch.
//! - Multi-app & multi-account AI Token Usage: reads local JSONL logs & hook file strictly off the UI thread.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;
use rf_win::island_model::{
    IslandForm, IslandSignals, IslandStyle, IslandTab, format_duration, format_tokens, resolve_presentation,
};
use rf_win::system_osd_watch::{self, HardwareOsdState, SystemOsdEvent};
use rf_win::sysstatus::media::Transport;
use rf_win::token_usage::{self, UsageSummary};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};

use super::host::{self, MonId};
use crate::glass_watch::{self, PopupGlass};

const MAX_RECENT_ALERTS: usize = 24;
const DEFAULT_ALERT_MS: u64 = 1_800;
const NOTIF_ALERT_MS: u64 = 4_000;

#[derive(Clone, Debug)]
pub struct IslandAlertItem {
    pub id: u64,
    pub icon: L,
    pub title: String,
    pub detail: String,
    pub fraction: Option<f32>,
    pub is_notification: bool,
    pub is_critical: bool,
    pub expires_at: Instant,
    pub created_unix: u64,
}

#[derive(Clone, Debug)]
pub struct QuickTimer {
    pub label: String,
    pub total_secs: u64,
    pub remaining_secs: u64,
    pub running: bool,
    pub ends_at: Instant,
}

impl Default for QuickTimer {
    fn default() -> Self {
        Self {
            label: "Timer".into(),
            total_secs: 5 * 60,
            remaining_secs: 5 * 60,
            running: false,
            ends_at: Instant::now(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct StopwatchState {
    pub running: bool,
    pub elapsed_before_ms: u64,
    pub started_at: Option<Instant>,
}

impl StopwatchState {
    pub fn elapsed_secs(&self) -> u64 {
        let extra = self
            .started_at
            .filter(|_| self.running)
            .map_or(0, |t| t.elapsed().as_millis() as u64);
        (self.elapsed_before_ms + extra) / 1000
    }
}

pub struct IslandState {
    pub active_tab: IslandTab,
    pub active_alert: Option<IslandAlertItem>,
    pub recent_alerts: VecDeque<IslandAlertItem>,
    pub quick_timer: QuickTimer,
    pub stopwatch: StopwatchState,
    pub usage: UsageSummary,
    pub usage_refreshing: bool,
    next_id: u64,
    _hw_watch: Option<Task<()>>,
    _usage_task: Option<Task<()>>,
    _alert_clear_task: Option<Task<()>>,
}

impl Global for IslandState {}

struct IslandPanelHost {
    handle: WindowHandle<IslandPanelView>,
    hwnd: isize,
}
impl Global for IslandPanelHost {}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn is_open(cx: &App) -> bool {
    cx.has_global::<IslandPanelHost>()
}

pub fn window_ids(cx: &App) -> Vec<WindowId> {
    cx.try_global::<IslandPanelHost>()
        .map(|h| vec![h.handle.window_id()])
        .unwrap_or_default()
}

pub fn ensure_init(cx: &mut App) {
    if cx.has_global::<IslandState>() {
        return;
    }
    cx.set_global(IslandState {
        active_tab: IslandTab::Media,
        active_alert: None,
        recent_alerts: VecDeque::new(),
        quick_timer: QuickTimer::default(),
        stopwatch: StopwatchState::default(),
        usage: UsageSummary::default(),
        usage_refreshing: false,
        next_id: 1,
        _hw_watch: None,
        _usage_task: None,
        _alert_clear_task: None,
    });
    start_hardware_watcher(cx);
    refresh_token_usage(cx);
}

fn start_hardware_watcher(cx: &mut App) {
    let task = cx.spawn(async move |cx| {
        let mut hw = HardwareOsdState::default();
        // Seed initial states without firing alerts.
        let (c, n, s) = system_osd_watch::read_lock_keys();
        let _ = hw.observe_locks(c, n, s);
        if let Some(plugged) = system_osd_watch::read_charger_plugged() {
            let _ = hw.observe_charger(plugged);
        }
        let mut tick = 0u64;
        loop {
            cx.background_executor().timer(Duration::from_millis(180)).await;
            if rf_win::power_lifecycle::is_suspended() {
                continue;
            }
            let enabled = cx
                .update(|cx| {
                    cx.try_global::<crate::settings::Settings>()
                        .is_none_or(|st| st.dock_top_pill.island_system_osds)
                });
            if !enabled {
                continue;
            }
            let (c, n, s) = system_osd_watch::read_lock_keys();
            let mut events = hw.observe_locks(c, n, s);
            tick = tick.wrapping_add(1);
            if tick.is_multiple_of(8)
                && let Some(plugged) = system_osd_watch::read_charger_plugged()
                && let Some(ev) = hw.observe_charger(plugged)
            {
                events.push(ev);
            }
            if !events.is_empty() {
                let _ = cx.update(|cx| {
                    for ev in events {
                        match ev {
                            SystemOsdEvent::LockKey(name, on) => {
                                push_alert(
                                    L::Lock,
                                    format!("{name} {}", if on { "ON" } else { "OFF" }),
                                    String::new(),
                                    None,
                                    false,
                                    false,
                                    cx,
                                );
                            }
                            SystemOsdEvent::Charger(plugged) => {
                                push_alert(
                                    if plugged { L::Zap } else { L::Battery },
                                    if plugged { "Charging".into() } else { "On Battery".into() },
                                    String::new(),
                                    None,
                                    false,
                                    false,
                                    cx,
                                );
                            }
                            SystemOsdEvent::Volume(pct, muted) => {
                                push_alert(
                                    if muted { L::VolumeX } else { L::Volume2 },
                                    if muted { "Muted".into() } else { format!("Volume {pct}%") },
                                    String::new(),
                                    Some(if muted { 0.0 } else { pct as f32 / 100.0 }),
                                    false,
                                    false,
                                    cx,
                                );
                            }
                            SystemOsdEvent::Brightness(pct) => {
                                push_alert(
                                    L::Sun,
                                    format!("Brightness {pct}%"),
                                    String::new(),
                                    Some(pct as f32 / 100.0),
                                    false,
                                    false,
                                    cx,
                                );
                            }
                        }
                    }
                });
            }
        }
    });
    if cx.has_global::<IslandState>() {
        cx.global_mut::<IslandState>()._hw_watch = Some(task);
    }
}

/// Refreshes local AI token usage strictly off the UI thread.
pub fn refresh_token_usage(cx: &mut App) {
    if !cx.has_global::<IslandState>() {
        return;
    }
    cx.global_mut::<IslandState>().usage_refreshing = true;
    let task = cx.spawn(async move |cx| {
        let summary = cx
            .background_executor()
            .spawn(async move {
                if rf_win::power_lifecycle::is_suspended() {
                    return UsageSummary::default();
                }
                token_usage::load_and_summarize()
            })
            .await;
        let _ = cx.update(|cx| {
            if cx.has_global::<IslandState>() {
                let st = cx.global_mut::<IslandState>();
                st.usage = summary;
                st.usage_refreshing = false;
                cx.refresh_windows();
            }
        });
    });
    cx.global_mut::<IslandState>()._usage_task = Some(task);
}

/// Pushes an alert or transient notification banner into EasyIsland.
pub fn push_alert(
    icon: L,
    title: String,
    detail: String,
    fraction: Option<f32>,
    is_notification: bool,
    is_critical: bool,
    cx: &mut App,
) {
    if !cx.has_global::<IslandState>() {
        ensure_init(cx);
    }
    let dnd = cx
        .try_global::<crate::settings::Settings>()
        .is_some_and(|s| s.dock_dnd);
    let notif_enabled = cx
        .try_global::<crate::settings::Settings>()
        .is_none_or(|s| s.dock_top_pill.island_notifications);
    if is_notification && (!notif_enabled || (dnd && !is_critical)) {
        return;
    }
    let hold_ms = if is_notification { NOTIF_ALERT_MS } else { DEFAULT_ALERT_MS };
    let st = cx.global_mut::<IslandState>();
    let id = st.next_id;
    st.next_id += 1;
    let item = IslandAlertItem {
        id,
        icon,
        title,
        detail,
        fraction,
        is_notification,
        is_critical,
        expires_at: Instant::now() + Duration::from_millis(hold_ms),
        created_unix: now_unix(),
    };
    st.recent_alerts.push_front(item.clone());
    st.recent_alerts.truncate(MAX_RECENT_ALERTS);
    st.active_alert = Some(item);
    let clear_task = cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(hold_ms + 30)).await;
        let _ = cx.update(|cx| {
            if cx.has_global::<IslandState>()
                && cx.global::<IslandState>().active_alert.as_ref().is_some_and(|a| a.id == id)
            {
                cx.global_mut::<IslandState>().active_alert = None;
                cx.refresh_windows();
            }
        });
    });
    cx.global_mut::<IslandState>()._alert_clear_task = Some(clear_task);
    cx.refresh_windows();
}

/// Convenience helper for incoming app notifications (WhatsApp, Discord, Snipping Tool, etc.).
pub fn push_notification(app: &str, title: &str, body: &str, cx: &mut App) {
    let heading = if title.trim().is_empty() {
        app.to_string()
    } else {
        title.to_string()
    };
    let detail = if body.trim().is_empty() {
        app.to_string()
    } else if !app.trim().is_empty() && !title.trim().is_empty() {
        format!("{app} · {body}")
    } else {
        body.to_string()
    };
    push_alert(L::Bell, heading, detail, None, true, false, cx);
}

/// Returns active timer info `(label, remaining_secs, total_secs, running)` checking both Focus Timer and Quick Timer.
pub fn active_timer_snapshot(cx: &App) -> Option<(String, u64, u64, bool)> {
    let (focus_rem, focus_tot, focus_run) = super::cal_view::focus_state();
    if focus_run {
        return Some(("Focus".into(), focus_rem, focus_tot.max(1), true));
    }
    if let Some(st) = cx.try_global::<IslandState>() {
        let qt = &st.quick_timer;
        if qt.running {
            let rem = qt.ends_at.saturating_duration_since(Instant::now()).as_millis().div_ceil(1000) as u64;
            if rem > 0 {
                return Some((qt.label.clone(), rem, qt.total_secs.max(1), true));
            }
        }
        if st.stopwatch.running {
            return Some(("Stopwatch".into(), st.stopwatch.elapsed_secs(), 0, true));
        }
    }
    None
}

pub fn quick_timer_start(label: &str, mins: u64, cx: &mut App) {
    ensure_init(cx);
    let secs = mins.saturating_mul(60).max(1);
    let st = cx.global_mut::<IslandState>();
    st.quick_timer = QuickTimer {
        label: label.to_string(),
        total_secs: secs,
        remaining_secs: secs,
        running: true,
        ends_at: Instant::now() + Duration::from_secs(secs),
    };
    let end_at = st.quick_timer.ends_at;
    let lbl = label.to_string();
    cx.spawn(async move |cx| {
        loop {
            let left = end_at.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            cx.background_executor().timer(left.min(Duration::from_secs(1))).await;
            let still = cx.update(|cx| {
                cx.try_global::<IslandState>()
                    .is_some_and(|s| s.quick_timer.running && s.quick_timer.ends_at == end_at)
            });
            if !still {
                return;
            }
            let _ = cx.update(|cx| cx.refresh_windows());
        }
        let _ = cx.update(|cx| {
            if cx.has_global::<IslandState>() {
                let s = cx.global_mut::<IslandState>();
                if s.quick_timer.running && s.quick_timer.ends_at == end_at {
                    s.quick_timer.running = false;
                    s.quick_timer.remaining_secs = 0;
                }
            }
            push_alert(L::Clock, format!("{lbl} done"), String::new(), None, true, true, cx);
            rf_win::sound::notify();
        });
    })
    .detach();
    cx.refresh_windows();
}

pub fn quick_timer_reset(cx: &mut App) {
    if cx.has_global::<IslandState>() {
        let s = cx.global_mut::<IslandState>();
        s.quick_timer.running = false;
        s.quick_timer.remaining_secs = s.quick_timer.total_secs;
        cx.refresh_windows();
    }
}

pub fn stopwatch_toggle(cx: &mut App) {
    ensure_init(cx);
    let st = cx.global_mut::<IslandState>();
    if st.stopwatch.running {
        if let Some(started) = st.stopwatch.started_at.take() {
            st.stopwatch.elapsed_before_ms += started.elapsed().as_millis() as u64;
        }
        st.stopwatch.running = false;
    } else {
        st.stopwatch.started_at = Some(Instant::now());
        st.stopwatch.running = true;
    }
    cx.refresh_windows();
}

pub fn stopwatch_reset(cx: &mut App) {
    if cx.has_global::<IslandState>() {
        cx.global_mut::<IslandState>().stopwatch = StopwatchState::default();
        cx.refresh_windows();
    }
}

/// Computes the current EasyIsland signals from live media, timer, alert, usage, and DND state.
pub fn current_signals(cx: &App) -> IslandSignals {
    let media = cx
        .try_global::<super::sysstate::SysState>()
        .and_then(|s| s.media.as_ref())
        .and_then(|m| m.session.as_ref());
    let has_media = media.is_some_and(|s| !s.title.trim().is_empty());
    let media_playing = media.is_some_and(|s| s.playing);
    let has_active_timer = active_timer_snapshot(cx).is_some();
    let dnd_on = cx
        .try_global::<crate::settings::Settings>()
        .is_some_and(|s| s.dock_dnd);
    let st = cx.try_global::<IslandState>();
    let has_token_usage = cx
        .try_global::<crate::settings::Settings>()
        .is_none_or(|s| s.dock_top_pill.island_token_usage)
        && st.is_some_and(|s| s.usage.today_total > 0);
    let alert = st.and_then(|s| s.active_alert.as_ref()).filter(|a| Instant::now() < a.expires_at);
    IslandSignals {
        has_media,
        media_playing,
        has_active_timer,
        has_token_usage,
        transient_is_critical: alert.is_some_and(|a| a.is_critical),
        transient_is_osd: alert.is_some_and(|a| !a.is_notification),
        transient_is_notification: alert.is_some_and(|a| a.is_notification),
        dnd_on,
        expanded: is_open(cx),
    }
}

/// Returns the capsule surface colors respecting `IslandStyle::Adaptive` vs `IslandStyle::ClassicBlack`.
pub fn capsule_colors(dark: bool, style: IslandStyle) -> (Hsla, Hsla, Hsla) {
    match style {
        IslandStyle::ClassicBlack => (
            rgb(0x000000).into(),
            rgba(0xFFFFFF2A).into(),
            rgb(0xFFFFFF).into(),
        ),
        IslandStyle::Adaptive => (
            if dark { rgba(0x141820C8).into() } else { rgba(0xF8FAFCDA).into() },
            if dark { rgba(0xFFFFFF28).into() } else { rgba(0x0F172A22).into() },
            if dark { rgb(0xF8FAFC).into() } else { rgb(0x0F172A).into() },
        ),
    }
}

/// Renders the EasyIsland capsule inside EasyBar (`Idle`, `Compact`, `Split`, or `Transient`).
pub fn render_bar_capsule(mon: MonId, dark: bool, accent: Hsla, cx: &App) -> AnyElement {
    let style = cx
        .try_global::<crate::settings::Settings>()
        .map_or(IslandStyle::Adaptive, |s| s.dock_top_pill.island_style);
    let sig = current_signals(cx);
    let res = resolve_presentation(&sig);
    let geom = res.form.bar_geom();
    let (bg, border, fg) = capsule_colors(dark, style);
    let muted = Hsla { a: 0.72, ..fg };
    let st = cx.try_global::<IslandState>();

    let (lead_icon, text_line, frac): (L, String, Option<f32>) = match res.form {
        IslandForm::Transient => {
            if let Some(a) = st.and_then(|s| s.active_alert.as_ref()) {
                (a.icon, a.title.clone(), a.fraction)
            } else {
                (L::Bell, "Alert".into(), None)
            }
        }
        _ => match res.primary {
            IslandTab::Timer => {
                if let Some((lbl, rem, _, _)) = active_timer_snapshot(cx) {
                    (L::Clock, format!("{lbl} · {}", format_duration(rem)), None)
                } else {
                    (L::Clock, "Timer".into(), None)
                }
            }
            IslandTab::Usage => {
                let total = st.map_or(0, |s| s.usage.today_total);
                let top = st
                    .and_then(|s| s.usage.top_provider)
                    .map_or("AI", |p| p.short_label());
                (L::Sparkles, format!("{top} · {} tok", format_tokens(total)), None)
            }
            _ => {
                if let Some(m) = cx
                    .try_global::<super::sysstate::SysState>()
                    .and_then(|s| s.media.as_ref())
                    .and_then(|m| m.session.as_ref())
                    .filter(|s| !s.title.trim().is_empty())
                {
                    let label = if m.artist.trim().is_empty() {
                        m.title.clone()
                    } else {
                        format!("{} — {}", m.title, m.artist)
                    };
                    (if m.playing { L::Music } else { L::Pause }, label, None)
                } else {
                    (L::Sparkles, "EasyIsland".into(), None)
                }
            }
        },
    };

    let primary_pill = h_flex()
        .id("easyisland-capsule")
        .relative()
        .w(px(geom.width))
        .h(px(geom.height))
        .px(px(10.0))
        .gap(px(6.0))
        .items_center()
        .rounded(px(geom.radius))
        .bg(bg)
        .border_1()
        .border_color(border)
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            toggle(mon, cx);
        })
        .on_scroll(move |ev: &ScrollEvent, _, cx| {
            if cx.has_global::<IslandState>() {
                let st = cx.global_mut::<IslandState>();
                st.active_tab = if f32::from(ev.delta.pixel_delta(px(16.0)).y) < 0.0 {
                    st.active_tab.next()
                } else {
                    st.active_tab.prev()
                };
                cx.refresh_windows();
            }
        })
        .child(Icon::new(lead_icon).size(px(12.0)).text_color(accent).flex_shrink_0())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if matches!(res.form, IslandForm::Idle) { muted } else { fg })
                .child(text_line),
        )
        .when_some(frac, |h, f| {
            h.child(
                div()
                    .w(px(52.0))
                    .h(px(4.0))
                    .rounded_full()
                    .bg(Hsla { a: 0.22, ..fg })
                    .overflow_hidden()
                    .flex_shrink_0()
                    .child(div().h_full().w(px(52.0 * f.clamp(0.0, 1.0))).rounded_full().bg(accent)),
            )
        });

    if let Some(sec) = res.secondary {
        let sec_icon = match sec {
            IslandTab::Timer => L::Clock,
            IslandTab::Media => L::Music,
            IslandTab::Usage => L::Sparkles,
            IslandTab::Alerts => L::Bell,
        };
        h_flex()
            .gap(px(geom.split_gap))
            .items_center()
            .child(primary_pill)
            .child(
                div()
                    .id("easyisland-split-bubble")
                    .w(px(geom.bubble_size))
                    .h(px(geom.bubble_size))
                    .rounded_full()
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                        open_tab(mon, sec, cx);
                    })
                    .child(Icon::new(sec_icon).size(px(11.5)).text_color(accent)),
            )
            .into_any_element()
    } else {
        primary_pill.into_any_element()
    }
}

pub fn toggle(mon: MonId, cx: &mut App) {
    ensure_init(cx);
    if is_open(cx) {
        dismiss(cx);
    } else {
        let tab = cx.global::<IslandState>().active_tab;
        open_tab(mon, tab, cx);
    }
}

pub fn open_tab(mon: MonId, tab: IslandTab, cx: &mut App) {
    ensure_init(cx);
    cx.global_mut::<IslandState>().active_tab = tab;
    if is_open(cx) {
        cx.refresh_windows();
        return;
    }
    if matches!(tab, IslandTab::Usage) {
        refresh_token_usage(cx);
    }
    let Some((scale, work)) = host::work_on(mon, cx) else {
        return;
    };
    let (pw, ph, _) = IslandForm::expanded_panel_geom();
    let w_px = (pw * scale).round() as i32;
    let h_px = (ph * scale).round() as i32;
    let x_px = work.left + (work.width() - w_px) / 2;
    let y_px = work.top + (10.0 * scale).round() as i32;
    let rect = Rect::from_xywh(x_px, y_px, w_px.max(1), h_px.max(1));
    let dark = host::is_dark(cx);

    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(x_px as f32 / scale), px(y_px as f32 / scale)),
            size(px(pw), px(ph)),
        ))),
        display_id: cx.primary_display().map(|d| d.id()),
        titlebar: None,
        focus: true,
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
        cx.new(|cx| IslandPanelView::new(hwnd, dark, cx))
    }) else {
        return;
    };
    let hwnd = handle.update(cx, |v, _, _| v.hwnd).unwrap_or(0);
    cx.set_global(IslandPanelHost { handle, hwnd });
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            let _ = island::place(hwnd, rect);
            island::set_visible(hwnd, true);
        });
    }
}

pub fn dismiss(cx: &mut App) {
    if let Some(h) = cx.try_global::<IslandPanelHost>().map(|g| g.handle) {
        let _ = cx.remove_global::<IslandPanelHost>();
        let _ = h.update(cx, |_, window, _| window.remove_window());
    }
}

pub fn stop(cx: &mut App) {
    dismiss(cx);
}

struct IslandPanelView {
    hwnd: isize,
    dark: bool,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    _esc_watch: Option<Task<()>>,
}

impl IslandPanelView {
    fn new(hwnd: isize, dark: bool, cx: &mut Context<Self>) -> Self {
        let popup = (hwnd != 0).then(|| PopupGlass::start_dock_panel(hwnd, dark));
        let watch = (hwnd != 0).then(|| glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
        let esc_watch = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(Duration::from_millis(160)).await;
            let mut prev_esc = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
            loop {
                cx.background_executor().timer(Duration::from_millis(30)).await;
                let esc = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
                let edge = esc && !prev_esc;
                prev_esc = esc;
                if edge {
                    let _ = cx.update(dismiss);
                    break;
                }
            }
        }));
        Self { hwnd, dark, popup, _watch: watch, _esc_watch: esc_watch }
    }
}

impl Render for IslandPanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx
            .try_global::<crate::settings::Settings>()
            .map_or(IslandStyle::Adaptive, |s| s.dock_top_pill.island_style);
        let fallback = self.popup.as_ref().is_none_or(|g| g.fallback());
        let (bg, border, fg): (Hsla, Hsla, Hsla) = match style {
            IslandStyle::ClassicBlack => (rgb(0x000000).into(), rgba(0xFFFFFF2A).into(), rgb(0xFFFFFF).into()),
            IslandStyle::Adaptive => (
                glass_watch::dock_panel_fill(self.dark, fallback),
                if self.dark { rgba(0xFFFFFF2E).into() } else { rgba(0x0F172A24).into() },
                if self.dark { rgb(0xF8FAFC).into() } else { rgb(0x0F172A).into() },
            ),
        };
        let muted = Hsla { a: 0.70, ..fg };
        let accent: Hsla = rgb(0x0A84FF).into();
        let chip_bg: Hsla = if self.dark || style == IslandStyle::ClassicBlack {
            rgba(0xFFFFFF14).into()
        } else {
            rgba(0x0F172A0E).into()
        };
        let active_tab = cx.try_global::<IslandState>().map_or(IslandTab::Media, |s| s.active_tab);

        let body: AnyElement = match active_tab {
            IslandTab::Media => render_media_tab(fg, muted, accent, chip_bg, cx),
            IslandTab::Timer => render_timer_tab(fg, muted, accent, chip_bg, cx),
            IslandTab::Usage => render_usage_tab(fg, muted, accent, chip_bg, cx),
            IslandTab::Alerts => render_alerts_tab(fg, muted, accent, chip_bg, cx),
        };

        v_flex()
            .id("easyisland-expanded")
            .size_full()
            .p(px(16.0))
            .gap(px(12.0))
            .rounded(px(28.0))
            .overflow_hidden()
            .bg(bg)
            .border_1()
            .border_color(border)
            .text_color(fg)
            // Segmented 4-tab bar
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .p(px(3.0))
                            .gap(px(3.0))
                            .rounded_full()
                            .bg(chip_bg)
                            .children(IslandTab::ALL.into_iter().map(|tab| {
                                let selected = tab == active_tab;
                                let icon = match tab {
                                    IslandTab::Media => L::Music,
                                    IslandTab::Timer => L::Clock,
                                    IslandTab::Usage => L::Sparkles,
                                    IslandTab::Alerts => L::Bell,
                                };
                                h_flex()
                                    .id(("ei-tab", tab as usize))
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .gap(px(5.0))
                                    .items_center()
                                    .rounded_full()
                                    .bg(if selected { accent } else { transparent_black().into() })
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if selected { gpui_kit::white() } else { muted })
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                        cx.stop_propagation();
                                        if cx.has_global::<IslandState>() {
                                            cx.global_mut::<IslandState>().active_tab = tab;
                                        }
                                        if matches!(tab, IslandTab::Usage) {
                                            refresh_token_usage(cx);
                                        }
                                        cx.refresh_windows();
                                    })
                                    .child(Icon::new(icon).size(px(12.0)))
                                    .child(tab.label())
                            })),
                    )
                    .child(
                        div()
                            .id("ei-close")
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded_full()
                            .bg(chip_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                                cx.defer(dismiss);
                            })
                            .child(Icon::new(L::X).size(px(13.0)).text_color(muted)),
                    ),
            )
            .child(body)
    }
}

fn render_media_tab(fg: Hsla, muted: Hsla, accent: Hsla, chip_bg: Hsla, cx: &App) -> AnyElement {
    let media = cx
        .try_global::<super::sysstate::SysState>()
        .and_then(|s| s.media.as_ref())
        .and_then(|m| m.session.as_ref());
    let Some(s) = media.filter(|s| !s.title.trim().is_empty()) else {
        return v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .child(Icon::new(L::Music).size(px(26.0)).text_color(muted))
            .child(div().text_sm().text_color(muted).child("Nothing playing"))
            .into_any_element();
    };
    let playing = s.playing;
    let title = s.title.clone();
    let artist = if s.artist.trim().is_empty() { s.app.clone() } else { s.artist.clone() };
    v_flex()
        .flex_1()
        .justify_between()
        .p(px(12.0))
        .rounded(px(16.0))
        .bg(chip_bg)
        .child(
            v_flex()
                .gap(px(4.0))
                .child(div().text_base().font_weight(FontWeight::BOLD).text_color(fg).truncate().child(title))
                .child(div().text_xs().text_color(muted).truncate().child(artist)),
        )
        .child(
            h_flex()
                .w_full()
                .justify_center()
                .gap(px(16.0))
                .items_center()
                .child(
                    div()
                        .id("ei-media-prev")
                        .w(px(38.0))
                        .h(px(38.0))
                        .rounded_full()
                        .bg(chip_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| super::sysstate::media_transport(Transport::Previous, cx))
                        .child(Icon::new(L::SkipBack).size(px(16.0)).text_color(fg)),
                )
                .child(
                    div()
                        .id("ei-media-play")
                        .w(px(46.0))
                        .h(px(46.0))
                        .rounded_full()
                        .bg(accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| super::sysstate::media_transport(Transport::PlayPause, cx))
                        .child(Icon::new(if playing { L::Pause } else { L::Play }).size(px(19.0)).text_color(gpui_kit::white())),
                )
                .child(
                    div()
                        .id("ei-media-next")
                        .w(px(38.0))
                        .h(px(38.0))
                        .rounded_full()
                        .bg(chip_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| super::sysstate::media_transport(Transport::Next, cx))
                        .child(Icon::new(L::SkipForward).size(px(16.0)).text_color(fg)),
                ),
        )
        .into_any_element()
}

fn render_timer_tab(fg: Hsla, muted: Hsla, accent: Hsla, chip_bg: Hsla, cx: &App) -> AnyElement {
    let (focus_rem, _focus_tot, focus_run) = super::cal_view::focus_state();
    let sw_secs = cx.try_global::<IslandState>().map_or(0, |s| s.stopwatch.elapsed_secs());
    let sw_run = cx.try_global::<IslandState>().is_some_and(|s| s.stopwatch.running);
    let qt = cx.try_global::<IslandState>().map(|s| s.quick_timer.clone()).unwrap_or_default();
    let qt_rem = if qt.running {
        qt.ends_at.saturating_duration_since(Instant::now()).as_millis().div_ceil(1000) as u64
    } else {
        qt.remaining_secs
    };

    v_flex()
        .flex_1()
        .gap(px(10.0))
        // Focus / Pomodoro timer
        .child(
            h_flex()
                .p(px(12.0))
                .rounded(px(14.0))
                .bg(chip_bg)
                .items_center()
                .justify_between()
                .child(
                    v_flex()
                        .gap(px(2.0))
                        .child(div().text_xs().text_color(muted).child("Focus Timer"))
                        .child(div().text_lg().font_weight(FontWeight::BOLD).text_color(fg).child(format_duration(focus_rem))),
                )
                .child(
                    h_flex()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("ei-focus-toggle")
                                .px(px(12.0))
                                .py(px(5.0))
                                .rounded_full()
                                .bg(accent)
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(gpui_kit::white())
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    super::cal_view::focus_toggle(cx);
                                    cx.refresh_windows();
                                })
                                .child(if focus_run { "Pause" } else { "Start" }),
                        )
                        .child(
                            div()
                                .id("ei-focus-reset")
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded_full()
                                .bg(chip_bg)
                                .text_xs()
                                .text_color(muted)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    super::cal_view::focus_reset();
                                    cx.refresh_windows();
                                })
                                .child("Reset"),
                        ),
                ),
        )
        // Quick countdown presets
        .child(
            v_flex()
                .p(px(12.0))
                .rounded(px(14.0))
                .bg(chip_bg)
                .gap(px(8.0))
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(div().text_xs().text_color(muted).child("Quick Countdown"))
                        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(fg).child(format_duration(qt_rem))),
                )
                .child(
                    h_flex()
                        .gap(px(6.0))
                        .children([1u64, 5, 15, 25].into_iter().map(|m| {
                            div()
                                .id(("ei-qt", m as usize))
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded_full()
                                .bg(Hsla { a: 0.16, ..accent })
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(accent)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, cx| quick_timer_start(&format!("{m}m"), m, cx))
                                .child(format!("{m}m"))
                        }))
                        .child(
                            div()
                                .id("ei-qt-reset")
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded_full()
                                .bg(chip_bg)
                                .text_xs()
                                .text_color(muted)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| quick_timer_reset(cx))
                                .child("Stop"),
                        ),
                ),
        )
        // Stopwatch
        .child(
            h_flex()
                .p(px(12.0))
                .rounded(px(14.0))
                .bg(chip_bg)
                .items_center()
                .justify_between()
                .child(
                    v_flex()
                        .gap(px(2.0))
                        .child(div().text_xs().text_color(muted).child("Stopwatch"))
                        .child(div().text_lg().font_weight(FontWeight::BOLD).text_color(fg).child(format_duration(sw_secs))),
                )
                .child(
                    h_flex()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("ei-sw-toggle")
                                .px(px(12.0))
                                .py(px(5.0))
                                .rounded_full()
                                .bg(accent)
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(gpui_kit::white())
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| stopwatch_toggle(cx))
                                .child(if sw_run { "Pause" } else { "Start" }),
                        )
                        .child(
                            div()
                                .id("ei-sw-reset")
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded_full()
                                .bg(chip_bg)
                                .text_xs()
                                .text_color(muted)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| stopwatch_reset(cx))
                                .child("Reset"),
                        ),
                ),
        )
        .into_any_element()
}

fn render_usage_tab(fg: Hsla, muted: Hsla, accent: Hsla, chip_bg: Hsla, cx: &App) -> AnyElement {
    let sum = cx.try_global::<IslandState>().map(|s| s.usage.clone()).unwrap_or_default();
    let refreshing = cx.try_global::<IslandState>().is_some_and(|s| s.usage_refreshing);

    v_flex()
        .id("ei-usage-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .gap(px(8.0))
        .child(
            h_flex()
                .p(px(10.0))
                .rounded(px(12.0))
                .bg(chip_bg)
                .items_center()
                .justify_between()
                .child(
                    v_flex()
                        .gap(px(1.0))
                        .child(div().text_xs().text_color(muted).child("Today · 7-Day Total"))
                        .child(
                            div()
                                .text_base()
                                .font_weight(FontWeight::BOLD)
                                .text_color(fg)
                                .child(format!("{}  ·  {} tok", format_tokens(sum.today_total), format_tokens(sum.week_total))),
                        ),
                )
                .child(
                    div()
                        .id("ei-usage-refresh")
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded_full()
                        .bg(Hsla { a: 0.16, ..accent })
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| refresh_token_usage(cx))
                        .child(if refreshing { "Syncing…" } else { "Refresh" }),
                ),
        )
        .when(sum.accounts.is_empty(), |v| {
            v.child(
                div()
                    .p(px(14.0))
                    .rounded(px(12.0))
                    .bg(chip_bg)
                    .text_xs()
                    .text_color(muted)
                    .child("No AI usage accounts found yet. Local logs (Claude Code, Codex CLI) and %LOCALAPPDATA%\\EasyShell\\token_usage_hook.jsonl are auto-detected."),
            )
        })
        .children(sum.accounts.into_iter().enumerate().map(|(i, acc)| {
            let pct = acc.budget_fraction().unwrap_or(0.0).clamp(0.0, 1.0);
            let bar_color: Hsla = if pct > 0.9 { rgb(0xF87171).into() } else if pct > 0.7 { rgb(0xFBBF24).into() } else { accent };
            v_flex()
                .id(("ei-acc", i))
                .p(px(10.0))
                .gap(px(5.0))
                .rounded(px(12.0))
                .bg(chip_bg)
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child(format!("{} · {}", acc.provider.display_name(), acc.label)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("{} today", format_tokens(acc.today_tokens))),
                        ),
                )
                .when(acc.daily_budget_tokens.is_some(), |col| {
                    col.child(
                        div()
                            .w_full()
                            .h(px(4.0))
                            .rounded_full()
                            .bg(Hsla { a: 0.16, ..fg })
                            .overflow_hidden()
                            .child(div().h_full().w(relative(pct)).rounded_full().bg(bar_color)),
                    )
                })
        }))
        .into_any_element()
}

fn render_alerts_tab(fg: Hsla, muted: Hsla, accent: Hsla, chip_bg: Hsla, cx: &App) -> AnyElement {
    let alerts: Vec<IslandAlertItem> = cx
        .try_global::<IslandState>()
        .map(|s| s.recent_alerts.iter().cloned().collect())
        .unwrap_or_default();

    v_flex()
        .id("ei-alerts-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .gap(px(6.0))
        .when(!alerts.is_empty(), |v| {
            v.child(
                h_flex()
                    .justify_end()
                    .child(
                        div()
                            .id("ei-alerts-clear")
                            .px(px(10.0))
                            .py(px(3.0))
                            .rounded_full()
                            .bg(chip_bg)
                            .text_xs()
                            .text_color(muted)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                if cx.has_global::<IslandState>() {
                                    let s = cx.global_mut::<IslandState>();
                                    s.recent_alerts.clear();
                                    s.active_alert = None;
                                    cx.refresh_windows();
                                }
                            })
                            .child("Clear all"),
                    ),
            )
        })
        .when(alerts.is_empty(), |v| {
            v.child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .py(px(40.0))
                    .gap(px(6.0))
                    .child(Icon::new(L::Bell).size(px(24.0)).text_color(muted))
                    .child(div().text_xs().text_color(muted).child("No recent alerts or notifications")),
            )
        })
        .children(alerts.into_iter().map(|a| {
            h_flex()
                .id(("ei-alert", a.id as usize))
                .p(px(9.0))
                .gap(px(8.0))
                .items_center()
                .rounded(px(11.0))
                .bg(chip_bg)
                .child(Icon::new(a.icon).size(px(14.0)).text_color(accent).flex_shrink_0())
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(1.0))
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().child(a.title))
                        .when(!a.detail.is_empty(), |col| {
                            col.child(div().text_size(px(11.0)).text_color(muted).truncate().child(a.detail))
                        }),
                )
        }))
        .into_any_element()
}
