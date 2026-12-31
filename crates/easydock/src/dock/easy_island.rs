//! **EasyIsland**: EasySpace's Apple Dynamic Island-inspired unified capsule & expanded panel.
//!
//! Built with Apple HIG craft (`apple-design`):
//! - Interruptible, velocity-preserving `SpringTrack` width/height morphing (critically damped by default,
//!   honoring EasySpace's reduced-motion setting).
//! - Quiet minimal `Idle` resting pill (no cluttered self-name label).
//! - Real SMTC album artwork (`RenderImage` with proper `drop_image` cleanup) + 5-bar animated waveform.
//! - True Apple `Split` mode (attached pill + detached circular bubble with `8 px` gap).
//! - Authentic Apple `Expanded` card that dynamically sizes per tab:
//!   - **Media** (`408×214`): 52×52 album art, bold title + artist, live coral waveform, scrub bar with
//!     tabular elapsed/remaining timestamps, crisp transport buttons, and audio output switcher.
//!   - **Timer** (`408×186`): Apple's iconic dark-amber Pause/Play + dark-gray Cancel circles beside
//!     large thin tabular amber digits (`4:49`), plus compact quick countdown & stopwatch strip.
//!   - **Usage** (`408×308`): Multi-app & multi-account AI token usage with provider color badges,
//!     input/output/cache split, and daily budget bars.
//!   - **Alerts** (`408×294`): Clean stream of recent OSDs and app notifications.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::{FutureExt, StreamExt};
use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::grow;
use rf_win::dock::hit;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;
use rf_win::island_model::{
    IslandForm, IslandIdlePin, IslandSignals, IslandStyle, IslandTab, format_countdown_short, format_duration,
    format_tokens, resolve_presentation, resolve_presentation_with_pin, waveform_bars,
};
use rf_win::github_activity::{self, GitHubActivity};
use rf_win::system_osd_watch::{self, HardwareOsdState, SystemOsdEvent};
use rf_win::sysstatus::clipboard;
use rf_win::sysstatus::media::{self, Transport};
use rf_win::token_usage::{self, ProviderKind, UsageSummary};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};

use super::host::{self, MonId};
use super::split_motion::SpringTrack;
use crate::glass_watch::{self, PopupGlass};

const MAX_RECENT_ALERTS: usize = 24;
const DEFAULT_ALERT_MS: u64 = 1_850;
const NOTIF_ALERT_MS: u64 = 4_000;
const CORAL: u32 = 0xFF453A;
const AMBER: u32 = 0xFF9F0A;
const AMBER_BG: u32 = 0xFF9F0A38;
const EMERALD: u32 = 0x30D158;
const SKY: u32 = 0x0A84FF;

fn provider_accent(p: ProviderKind) -> u32 {
    match p {
        ProviderKind::ClaudeCode | ProviderKind::AnthropicApi => 0xD97757,
        ProviderKind::CodexCli | ProviderKind::OpenAiApi => 0x10A37F,
        ProviderKind::GeminiCli | ProviderKind::Antigravity | ProviderKind::GoogleApi => 0x4285F4,
        ProviderKind::Cursor => 0x7C6BF5,
        ProviderKind::Custom => 0x64748B,
    }
}

fn art_image(a: &media::Artwork) -> Option<Arc<RenderImage>> {
    let buf = image::RgbaImage::from_raw(a.size, a.size, a.bgra.clone())?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
}

fn now_ms_since(epoch: Instant) -> u64 {
    epoch.elapsed().as_millis() as u64
}

#[derive(Clone, Debug)]
pub enum AlertAction {
    CopyOtp { app_id: String, code: String },
    OpenFile(std::path::PathBuf),
    RevealFile(std::path::PathBuf),
    OpenNotifications(String),
}

impl AlertAction {
    fn notification_app(&self) -> Option<&str> {
        match self {
            Self::CopyOtp { app_id, .. } | Self::OpenNotifications(app_id) => Some(app_id),
            Self::OpenFile(_) | Self::RevealFile(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliderKind {
    Volume,
    Brightness,
}

#[derive(Clone, Debug)]
pub struct IslandAlertItem {
    pub id: u64,
    pub icon: L,
    pub title: String,
    pub detail: String,
    pub source_app: String,
    pub action: Option<AlertAction>,
    pub fraction: Option<f32>,
    pub slider_kind: Option<SliderKind>,
    pub accent_hex: u32,
    pub is_notification: bool,
    pub is_critical: bool,
    pub expires_at: Instant,
}

#[derive(Clone, Debug)]
pub struct QuickTimer {
    pub label: String,
    pub total_secs: u64,
    pub remaining: Duration,
    pub running: bool,
    pub ends_at: Instant,
}

impl Default for QuickTimer {
    fn default() -> Self {
        Self {
            label: "Timer".into(),
            total_secs: 5 * 60,
            remaining: Duration::from_secs(5 * 60),
            running: false,
            ends_at: Instant::now(),
        }
    }
}

impl QuickTimer {
    fn resume_at(&mut self, now: Instant) -> Option<Instant> {
        let deadline = now.checked_add(self.remaining)?;
        self.ends_at = deadline;
        self.running = true;
        Some(deadline)
    }

    fn pause_at(&mut self, now: Instant) {
        self.remaining = self.ends_at.saturating_duration_since(now);
        self.running = false;
    }

    fn complete(&mut self, deadline: Instant) -> bool {
        if !self.running || self.ends_at != deadline {
            return false;
        }
        self.running = false;
        self.remaining = Duration::ZERO;
        true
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
    pending_notifications: VecDeque<IslandAlertItem>,
    pub quick_timer: QuickTimer,
    pub stopwatch: StopwatchState,
    pub usage: UsageSummary,
    pub usage_refreshing: bool,
    usage_updated: Option<i64>,
    usage_stale: bool,
    upcoming_event: Option<(chrono::NaiveDateTime, String)>,
    pub github: Option<GitHubActivity>,
    pub github_error: Option<String>,
    pub github_refreshing: bool,
    pub github_req_id: u64,
    pub art: Option<(u64, Arc<RenderImage>)>,
    pub epoch: Instant,
    pub last_form: IslandForm,
    pub last_target_w: f32,
    pub last_target_h: f32,
    pub width_track: SpringTrack,
    pub height_track: SpringTrack,
    pub slider_track: SpringTrack,
    pub split_track: SpringTrack,
    next_id: u64,
    _hw_watch: Option<Task<()>>,
    _usage_task: Option<Task<()>>,
    _github_task: Option<Task<()>>,
    _alert_clear_task: Option<Task<()>>,
    quick_timer_task: Option<Task<()>>,
    bluetooth_watch: Option<Task<()>>,
    _wave_task: Option<Task<()>>,
    live_wake_tx: Option<futures::channel::mpsc::UnboundedSender<()>>,
    hw_wake_tx: Option<futures::channel::mpsc::UnboundedSender<HwEvent>>,
    hw_sys: HardwareOsdState,
    hw_sys_seeded: bool,
}

impl Global for IslandState {}

struct IslandPanelHost {
    handle: WindowHandle<IslandPanelView>,
    mon: MonId,
    hwnd: isize,
    previous_window: isize,
}
impl Global for IslandPanelHost {}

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
    let idle = IslandForm::Idle.bar_geom();
    cx.set_global(IslandState {
        active_tab: IslandTab::Media,
        active_alert: None,
        recent_alerts: VecDeque::new(),
        pending_notifications: VecDeque::new(),
        quick_timer: QuickTimer::default(),
        stopwatch: StopwatchState::default(),
        usage: UsageSummary::default(),
        usage_refreshing: false,
        usage_updated: None,
        usage_stale: false,
        upcoming_event: None,
        github: github_activity::load_cache(),
        github_error: None,
        github_refreshing: false,
        github_req_id: 0,
        art: None,
        epoch: Instant::now(),
        last_form: IslandForm::Idle,
        last_target_w: idle.width,
        last_target_h: idle.height,
        width_track: SpringTrack::settled((idle.width / 348.0).clamp(0.0, 1.0)),
        height_track: SpringTrack::settled(((idle.height - 18.0) / 10.0).clamp(0.0, 1.0)),
        slider_track: SpringTrack::settled(0.0),
        split_track: SpringTrack::settled(0.0),
        next_id: 1,
        _hw_watch: None,
        _usage_task: None,
        _github_task: None,
        _alert_clear_task: None,
        quick_timer_task: None,
        bluetooth_watch: None,
        _wave_task: None,
        live_wake_tx: None,
        hw_wake_tx: None,
        hw_sys: HardwareOsdState::default(),
        hw_sys_seeded: false,
    });
    cx.observe_global::<super::sysstate::SysState>(|cx| {
        if island_surface_enabled(cx) {
            sync_artwork(cx);
            handle_sysstate_osds(cx);
            poke_live_tick(cx);
        }
    })
    .detach();
    cx.observe_global::<crate::settings::Settings>(|cx| {
        sync_bluetooth(cx);
        poke_hw_watcher(cx);
        poke_live_tick(cx);
    })
    .detach();
    sync_bluetooth(cx);
    start_hardware_watcher(cx);
    start_live_tick(cx);
    refresh_token_usage(cx);
    refresh_github(false, cx);
    sync_bluetooth(cx);
    super::island_shortcut::sync(cx);
}

pub(super) fn sync_bluetooth(cx: &mut App) {
    let wanted = cx.try_global::<crate::settings::Settings>()
        .is_some_and(|s| s.dock_top_pill.menu_bar_mode && s.dock_top_pill.island_bluetooth);
    let Some(state) = cx.try_global::<IslandState>() else { return };
    if state.bluetooth_watch.is_some() == wanted {
        return;
    }
    if !wanted {
        cx.global_mut::<IslandState>().bluetooth_watch = None;
        return;
    }
    let task = cx.spawn(async move |cx| {
        use futures::StreamExt as _;
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let _subscription = rf_win::sysstatus::bluetooth::subscribe(move |snapshot| {
            let _ = tx.unbounded_send(snapshot.clone());
        });
        let mut previous: Option<Vec<rf_win::sysstatus::bluetooth::Device>> = None;
        while let Some(snapshot) = rx.next().await {
            let connected: Vec<_> = snapshot.devices.into_iter().filter(|d| d.audio && d.connected).collect();
            let Some(old) = previous.replace(connected.clone()) else { continue };
            if rf_win::power_lifecycle::is_suspended()
                || rf_win::power_lifecycle::in_wake_window(rf_win::power_lifecycle::Wake::Places.ms()) {
                continue;
            }
            let same_device = |a: &rf_win::sysstatus::bluetooth::Device, b: &rf_win::sysstatus::bluetooth::Device| {
                match (&a.address, &b.address) {
                    (Some(a), Some(b)) => a == b,
                    _ => a.name == b.name,
                }
            };
            cx.update(|cx| {
                if host::is_fullscreen(cx) { return }
                for device in connected.iter().filter(|d| !old.iter().any(|a| same_device(a, d))) {
                    let detail = device.battery.map_or_else(|| "Connected".to_string(), |level| format!("Connected · {level}%"));
                    push_alert_colored(L::Bluetooth, device.name.clone(), detail, None, SKY, false, false, cx);
                }
                for device in old.iter().filter(|d| !connected.iter().any(|a| same_device(a, d))) {
                    push_alert_colored(L::Bluetooth, device.name.clone(), "Disconnected".into(), None, SKY, false, false, cx);
                }
            });
        }
    });
    cx.global_mut::<IslandState>().bluetooth_watch = Some(task);
}

fn sync_artwork(cx: &mut App) {
    let incoming = cx
        .try_global::<super::sysstate::SysState>()
        .and_then(|s| s.media.as_ref())
        .and_then(|m| m.session.as_ref())
        .and_then(|s| s.artwork.as_ref())
        .cloned();
    if !cx.has_global::<IslandState>() {
        return;
    }
    let cur_id = cx.global::<IslandState>().art.as_ref().map(|(id, _)| *id);
    match incoming {
        Some(ref a) if cur_id != Some(a.id) => {
            let new = art_image(a).map(|img| (a.id, img));
            let old = std::mem::replace(&mut cx.global_mut::<IslandState>().art, new);
            super::now_playing::release_art(old, cx);
        }
        None if cur_id.is_some() => {
            let old = cx.global_mut::<IslandState>().art.take();
            super::now_playing::release_art(old, cx);
        }
        _ => {}
    }
}

fn redraw_island_surfaces(cx: &mut App) {
    cx.defer(|cx| {
        for right in host::right_islands(cx) {
            right.update(cx, |_, cx| cx.notify());
        }
        if let Some(h) = cx.try_global::<IslandPanelHost>().map(|p| p.handle) {
            let _ = h.update(cx, |_, _, cx| cx.notify());
        }
    });
}

/// Wakes EasyIsland's event-driven animation/timer tick without polling.
pub fn poke_live_tick(cx: &App) {
    if let Some(tx) = cx.try_global::<IslandState>().and_then(|s| s.live_wake_tx.as_ref()) {
        let _ = tx.unbounded_send(());
    }
}

/// Notifies only EasyIsland's own right-island bar capsules and expanded panel (never every window in GPUI),
/// and wakes the spring/timer loop if a transition or active countdown started.
fn notify_island_surfaces(cx: &mut App) {
    poke_live_tick(cx);
    redraw_island_surfaces(cx);
}

fn island_surface_enabled(cx: &App) -> bool {
    is_open(cx)
        || cx.try_global::<crate::settings::Settings>().is_some_and(|s| {
            s.dock_layout_mode == crate::settings::DockLayoutMode::EdgeAndTopPill && s.dock_top_pill.menu_bar_mode
        })
}

fn next_timer_deadline_wait(cx: &App) -> Option<u64> {
    if let Some(left_ms) = super::cal_view::focus_remaining_ms() {
        let rem = left_ms % 1000;
        let step = if rem == 0 { 1000 } else { rem };
        return Some(step.clamp(25, 1000));
    }
    let st = cx.try_global::<IslandState>()?;
    if st.quick_timer.running {
        let left_ms = st.quick_timer.ends_at.saturating_duration_since(Instant::now()).as_millis() as u64;
        if left_ms > 0 {
            let rem = left_ms % 1000;
            let step = if rem == 0 { 1000 } else { rem };
            return Some(step.clamp(25, 1000));
        }
    }
    if st.stopwatch.running {
        let extra = st.stopwatch.started_at.map_or(0, |t| t.elapsed().as_millis() as u64);
        let total = st.stopwatch.elapsed_before_ms + extra;
        let step = 1000 - (total % 1000);
        return Some(step.clamp(25, 1000));
    }
    None
}

fn live_tick_deadline_ms(
    island_enabled: bool,
    saver: bool,
    morphing: bool,
    active_wave: bool,
    next_timer_ms: Option<u64>,
    next_minute_ms: Option<u64>,
) -> Option<u64> {
    if !island_enabled {
        return None;
    }
    if morphing || active_wave {
        return Some(if saver { 1000 } else { 16 });
    }
    match (next_timer_ms, next_minute_ms) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Keeps the animated waveform, live timer countdown, and spring morph smooth only when active.
/// Sleeps indefinitely (zero timer wakeups, zero CPU) when settled or disabled; runs at 60 FPS only during
/// active springs or playing media waveform, or schedules the exact next countdown second for active timers.
fn island_animations() -> bool {
    crate::settings::animations() && rf_win::sysparams::client_area_animation()
}

fn next_calendar_event() -> Option<(chrono::NaiveDateTime, String)> {
    use chrono::Datelike as _;
    let now = chrono::Local::now().naive_local();
    let day = |date: chrono::NaiveDate| rf_win::dock::calendar::Date {
        year: date.year(), month: date.month() as _, day: date.day() as _,
    };
    super::cal_feed::events(day(now.date()), day(now.date() + chrono::Days::new(7)))
        .into_iter()
        .filter_map(|event| Some((event.day.and_time(event.time?), event.summary)))
        .filter(|(start, _)| *start >= now)
        .min_by_key(|(start, _)| *start)
}

fn start_live_tick(cx: &mut App) {
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
    if cx.has_global::<IslandState>() {
        cx.global_mut::<IslandState>().live_wake_tx = Some(tx);
    }
    let task = cx.spawn(async move |cx| {
        let mut last_timer = None;
        let mut calendar_minute = None;
        loop {
            if rf_win::power_lifecycle::is_suspended() {
                calendar_minute = None;
                rf_win::power_lifecycle::resumed().await;
                continue;
            }
            if let Some(wait) = rf_win::power_lifecycle::post_wake_remaining(rf_win::power_lifecycle::Wake::Bar.ms()) {
                cx.background_executor().timer(wait).await;
                continue;
            }
            while rx.try_recv().is_ok() {}
            let (enabled, calendar_on) = cx.update(|cx| {
                let on = island_surface_enabled(cx);
                let cal = on && cx.try_global::<crate::settings::Settings>()
                    .is_some_and(|s| s.dock_top_pill.island_up_next);
                (on, cal)
            });
            if !enabled {
                calendar_minute = None;
                if rx.next().await.is_none() {
                    break;
                }
                continue;
            }
            let now_unix = rf_win::toasts::now_unix().max(0) as u64;
            let minute = now_unix / 60;
            if !calendar_on {
                calendar_minute = None;
            } else if calendar_minute != Some(minute) {
                calendar_minute = Some(minute);
                let next = cx.background_executor().spawn(async { next_calendar_event() }).await;
                cx.update(|cx| {
                    if cx.has_global::<IslandState>() && cx.global::<IslandState>().upcoming_event != next {
                        cx.global_mut::<IslandState>().upcoming_event = next;
                        redraw_island_surfaces(cx);
                    }
                });
            }
            let saver = rf_win::power_lifecycle::is_energy_saver();
            let (needs_redraw, deadline_ms) = cx.update(|cx| {
                if !cx.has_global::<IslandState>() {
                    return (false, None);
                }
                let anim_on = island_animations();
                let idle_pin = cx
                    .try_global::<crate::settings::Settings>()
                    .map_or(IslandIdlePin::Auto, |s| s.dock_top_pill.island_idle_pin);
                let sig = current_signals(cx);
                let upcoming = calendar_on && cx.global::<IslandState>().upcoming_event.is_some();
                let show_title = cx.try_global::<crate::settings::Settings>()
                    .is_some_and(|s| s.dock_top_pill.island_up_next_title_in_pill);
                let res = resolve_presentation_with_pin(&sig, idle_pin);
                let target_form = res.form;
                let slider_active = target_form == IslandForm::Transient
                    && cx.global::<IslandState>().active_alert.as_ref().is_some_and(|a| a.slider_kind.is_some());
                let now_ms = now_ms_since(cx.global::<IslandState>().epoch);
                let mut morphing = false;
                {
                    let st = cx.global_mut::<IslandState>();
                    let (target_w, target_h) = if upcoming && target_form == IslandForm::Idle {
                        (if show_title { 190.0 } else { 92.0 }, 20.0)
                    } else if slider_active {
                        (336.0, 25.0)
                    } else {
                        let g = target_form.bar_geom();
                        (g.width, g.height)
                    };
                    let geom_changed = (target_w - st.last_target_w).abs() > 0.5 || (target_h - st.last_target_h).abs() > 0.5;
                    if st.last_form != target_form || geom_changed {
                        let (resp, bounce) = target_form.spring_params();
                        st.width_track.retarget((target_w / 348.0).clamp(0.0, 1.0), resp, bounce, anim_on, now_ms);
                        st.height_track.retarget(((target_h - 18.0) / 10.0).clamp(0.0, 1.0), resp, bounce, anim_on, now_ms);
                        st.split_track.retarget(if res.secondary.is_some() { 1.0 } else { 0.0 }, 300.0, 0.06, anim_on, now_ms);
                        st.last_form = target_form;
                        st.last_target_w = target_w;
                        st.last_target_h = target_h;
                        if anim_on {
                            morphing = true;
                        }
                    }
                    let (_, _, ws) = st.width_track.sample(now_ms);
                    let (_, _, hs) = st.height_track.sample(now_ms);
                    let (_, _, ss) = st.slider_track.sample(now_ms);
                    let (_, _, bs) = st.split_track.sample(now_ms);
                    if !ws || !hs || !ss || !bs {
                        morphing = true;
                    }
                }
                let active_wave = anim_on && !saver && sig.media_playing && !host::is_fullscreen(cx);
                let timer = active_timer_snapshot(cx).map(|(_, seconds, _, _)| seconds);
                let timer_changed = std::mem::replace(&mut last_timer, timer) != timer;
                let next_timer_ms = next_timer_deadline_wait(cx);
                let next_minute_ms = calendar_on.then(|| (60 - (now_unix % 60)).saturating_mul(1000).max(500));
                let wait_ms = live_tick_deadline_ms(
                    true,
                    saver,
                    morphing,
                    active_wave,
                    next_timer_ms,
                    next_minute_ms,
                );
                (morphing || active_wave || timer_changed, wait_ms)
            });
            if needs_redraw {
                let _ = cx.update(redraw_island_surfaces);
            }
            match deadline_ms {
                None => {
                    if rx.next().await.is_none() {
                        break;
                    }
                }
                Some(ms) => {
                    let timer_fut = cx.background_executor().timer(Duration::from_millis(ms)).fuse();
                    futures::pin_mut!(timer_fut);
                    futures::select! {
                        ev = rx.next().fuse() => {
                            if ev.is_none() {
                                break;
                            }
                        }
                        _ = timer_fut => {}
                    }
                }
            }
        }
    });
    if cx.has_global::<IslandState>() {
        cx.global_mut::<IslandState>()._wave_task = Some(task);
    }
}

fn screenshots_dir() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from)?;
    let p = home.join("Pictures").join("Screenshots");
    p.is_dir().then_some(p)
}

enum HwEvent {
    Wake,
    DownloadChanges(rf_win::watch::Changes),
    ScreenshotChanges(rf_win::watch::Changes),
    RecheckDownload(String),
    RecheckScreenshot(String),
    ClipboardImage(clipboard::ImageAlertMeta),
}

fn poke_hw_watcher(cx: &App) {
    if let Some(tx) = cx.try_global::<IslandState>().and_then(|s| s.hw_wake_tx.as_ref()) {
        let _ = tx.unbounded_send(HwEvent::Wake);
    }
}

fn hw_gates(cx: &App, side_by_side: bool) -> (bool, bool, bool) {
    if side_by_side || host::is_fullscreen(cx) {
        return (false, false, false);
    }
    let Some(st) = cx.try_global::<crate::settings::Settings>() else {
        return (false, false, false);
    };
    if st.dock_layout_mode != crate::settings::DockLayoutMode::EdgeAndTopPill || !st.dock_top_pill.menu_bar_mode {
        return (false, false, false);
    }
    let osd_on = st.dock_top_pill.island_system_osds;
    let status_on = st.dock_top_pill.island_status_alerts;
    let notifs_on = st.dock_top_pill.island_notifications && !st.dock_dnd && !super::right::is_dnd();
    (osd_on, status_on, notifs_on)
}

fn emit_osd_events(events: Vec<SystemOsdEvent>, cx: &mut App) {
    for ev in events {
        match ev {
            SystemOsdEvent::LockKey(name, on) => push_alert_colored(
                L::Lock,
                format!("{name} {}", if on { "ON" } else { "OFF" }),
                String::new(),
                None,
                if on { AMBER } else { 0x94A3B8 },
                false,
                false,
                cx,
            ),
            SystemOsdEvent::Charger(plugged) => push_alert_colored(
                if plugged { L::Zap } else { L::Battery },
                if plugged { "Charging".into() } else { "On Battery".into() },
                String::new(),
                None,
                if plugged { EMERALD } else { AMBER },
                false,
                false,
                cx,
            ),
            SystemOsdEvent::Volume(pct, muted) => push_slider_alert(
                if muted || pct == 0 { L::VolumeX } else if pct < 50 { L::Volume1 } else { L::Volume2 },
                "Volume".into(),
                if muted { "MUTED".into() } else { format!("{pct}%") },
                if muted { 0.0 } else { pct as f32 / 100.0 },
                SliderKind::Volume,
                if muted { CORAL } else { SKY },
                cx,
            ),
            SystemOsdEvent::Brightness(pct) => push_slider_alert(
                L::Sun,
                "Brightness".into(),
                if pct >= 100 { "MAX".into() } else { format!("{pct}%") },
                pct as f32 / 100.0,
                SliderKind::Brightness,
                AMBER,
                cx,
            ),
        }
    }
}

fn handle_sysstate_osds(cx: &mut App) {
    let side_by_side = std::env::args().any(|arg| arg == "--try");
    let (osd_on, status_on, _) = hw_gates(cx, side_by_side);
    if !osd_on && !status_on {
        if let Some(st) = cx.try_global::<IslandState>()
            && st.hw_sys_seeded
        {
            cx.global_mut::<IslandState>().hw_sys_seeded = false;
        }
        return;
    }
    if rf_win::power_lifecycle::is_suspended()
        || rf_win::power_lifecycle::in_wake_window(rf_win::power_lifecycle::Wake::Volume.ms())
    {
        return;
    }
    let live_audio = osd_on
        .then(|| super::sysstate::audio(cx))
        .flatten()
        .filter(|a| a.available)
        .map(|a| (rf_win::sysstatus::audio::percent(a.volume), a.muted));
    let battery = status_on
        .then(|| cx.try_global::<super::sysstate::SysState>().map(|s| s.battery))
        .flatten()
        .filter(|b| b.present)
        .map(|b| b.on_ac);
    if !cx.has_global::<IslandState>() {
        return;
    }
    let events = {
        let st = cx.global_mut::<IslandState>();
        let suppress = !st.hw_sys_seeded;
        st.hw_sys_seeded = true;
        let mut evs = Vec::new();
        if let Some((pct, muted)) = live_audio {
            evs.extend(st.hw_sys.observe_volume(pct, muted));
        }
        if let Some(on_ac) = battery {
            evs.extend(st.hw_sys.observe_charger(on_ac));
        }
        if suppress { Vec::new() } else { evs }
    };
    if !events.is_empty() {
        emit_osd_events(events, cx);
    }
}

fn emit_completed_downloads(new_dls: Vec<rf_win::downloads_watch::CompletedDownload>, cx: &mut App) {
    for dl in new_dls {
        let kb = dl.size_bytes.div_ceil(1024);
        let action = if dl.is_executable {
            AlertAction::RevealFile(dl.path)
        } else {
            AlertAction::OpenFile(dl.path)
        };
        let detail = if dl.is_executable {
            format!("{kb} KB · click to reveal in folder")
        } else {
            format!("{kb} KB · click to open")
        };
        push_alert_full(
            L::Download,
            dl.file_name,
            detail,
            "Downloads".into(),
            Some(action),
            None,
            EMERALD,
            true,
            false,
            cx,
        );
    }
}

fn emit_saved_screenshots(new_shots: Vec<rf_win::downloads_watch::CompletedDownload>, cx: &mut App) {
    for shot in new_shots {
        let ext = shot.path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp") {
            continue;
        }
        push_alert_full(
            L::Camera,
            "Screenshot saved".into(),
            shot.file_name,
            "Screenshots".into(),
            Some(AlertAction::OpenFile(shot.path)),
            None,
            SKY,
            true,
            false,
            cx,
        );
    }
}

/// Wakes on real events (DirWatch on Downloads/Screenshots, clipboard image listener, SysState audio/power,
/// Settings/visibility changes). When disabled, suspended, or settled without laptop brightness/lock-key watches,
/// awaits indefinitely with zero periodic timer wakeups or filesystem scans.
fn start_hardware_watcher(cx: &mut App) {
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<HwEvent>();
    if cx.has_global::<IslandState>() {
        cx.global_mut::<IslandState>().hw_wake_tx = Some(tx.clone());
    }
    let task = cx.spawn(async move |cx| {
        let side_by_side = std::env::args().any(|arg| arg == "--try");
        let mut hw = HardwareOsdState::default();
        let mut lock_seeded = false;
        let mut brightness_seeded = false;
        let mut lcd_supported: Option<bool> = None;

        let dl_dir = rf_win::downloads_watch::downloads_dir();
        let mut seen_downloads = std::collections::HashSet::new();
        let mut dl_watch: Option<rf_win::watch::DirWatch> = None;

        let shot_dir = screenshots_dir();
        let mut seen_shots = std::collections::HashSet::new();
        let mut shot_watch: Option<rf_win::watch::DirWatch> = None;

        let mut clip_watch: Option<clipboard::ImageWatch> = None;
        let mut last_osd_hide_on: Option<bool> = None;
        let mut first_ev: Option<HwEvent> = None;

        loop {
            if rf_win::power_lifecycle::is_suspended() {
                dl_watch = None;
                shot_watch = None;
                clip_watch = None;
                first_ev = None;
                rf_win::power_lifecycle::resumed().await;
                continue;
            }
            if let Some(wait) = rf_win::power_lifecycle::post_wake_remaining(rf_win::power_lifecycle::Wake::Volume.ms()) {
                cx.background_executor().timer(wait).await;
                continue;
            }

            let (enabled, status_alerts, notifs_on) = cx.update(|cx| hw_gates(cx, side_by_side));
            if last_osd_hide_on != Some(enabled) {
                last_osd_hide_on = Some(enabled);
                rf_win::native_osd_hide::set_enabled(enabled);
            }

            if notifs_on {
                if dl_watch.is_none() && let Some(ref d) = dl_dir {
                    if seen_downloads.is_empty() {
                        let d_seed = d.clone();
                        seen_downloads = cx
                            .background_executor()
                            .spawn(async move {
                                let mut s = std::collections::HashSet::new();
                                let _ = rf_win::downloads_watch::detect_new_downloads(&d_seed, &mut s, Duration::from_secs(0));
                                s
                            })
                            .await;
                    }
                    let tx_dl = tx.clone();
                    match rf_win::watch::watch_dir_changes(d, Duration::from_millis(250), move |changes| {
                        let _ = tx_dl.unbounded_send(HwEvent::DownloadChanges(changes));
                    }) {
                        Ok(w) => dl_watch = Some(w),
                        Err(e) => log::warn!("easy_island: downloads watch failed: {e}"),
                    }
                }
                if shot_watch.is_none() && let Some(ref d) = shot_dir {
                    if seen_shots.is_empty() {
                        let d_seed = d.clone();
                        seen_shots = cx
                            .background_executor()
                            .spawn(async move {
                                let mut s = std::collections::HashSet::new();
                                let _ = rf_win::downloads_watch::detect_new_downloads(&d_seed, &mut s, Duration::from_secs(0));
                                s
                            })
                            .await;
                    }
                    let tx_sh = tx.clone();
                    match rf_win::watch::watch_dir_changes(d, Duration::from_millis(250), move |changes| {
                        let _ = tx_sh.unbounded_send(HwEvent::ScreenshotChanges(changes));
                    }) {
                        Ok(w) => shot_watch = Some(w),
                        Err(e) => log::warn!("easy_island: screenshots watch failed: {e}"),
                    }
                }
                if clip_watch.is_none() {
                    let tx_cl = tx.clone();
                    clip_watch = Some(clipboard::subscribe_images(move |meta| {
                        let _ = tx_cl.unbounded_send(HwEvent::ClipboardImage(meta));
                    }));
                }
            } else {
                dl_watch = None;
                shot_watch = None;
                clip_watch = None;
            }

            if enabled && lcd_supported.is_none() {
                let pct = cx
                    .background_executor()
                    .spawn(async { rf_win::sysstatus::brightness::read_laptop_brightness_percent() })
                    .await;
                lcd_supported = Some(pct.is_some());
                if let Some(v) = pct {
                    let _ = hw.observe_brightness(v);
                    brightness_seeded = true;
                }
            }

            let mut pending_dl_names = Vec::<String>::new();
            let mut rescan_dl = false;
            let mut pending_shot_names = Vec::<String>::new();
            let mut rescan_shots = false;
            let mut pending_clip = Vec::<clipboard::ImageAlertMeta>::new();

            for ev in first_ev.take().into_iter().chain(std::iter::from_fn(|| rx.try_recv().ok())) {
                match ev {
                    HwEvent::Wake => {}
                    HwEvent::DownloadChanges(c) => {
                        if c.rescan { rescan_dl = true; }
                        pending_dl_names.extend(c.names);
                    }
                    HwEvent::ScreenshotChanges(c) => {
                        if c.rescan { rescan_shots = true; }
                        pending_shot_names.extend(c.names);
                    }
                    HwEvent::RecheckDownload(name) => pending_dl_names.push(name),
                    HwEvent::RecheckScreenshot(name) => pending_shot_names.push(name),
                    HwEvent::ClipboardImage(meta) => pending_clip.push(meta),
                }
            }

            if notifs_on && (!pending_dl_names.is_empty() || rescan_dl) && let Some(ref d) = dl_dir {
                let d_cl = d.clone();
                let mut seen_cl = std::mem::take(&mut seen_downloads);
                let (new_dls, recheck, seen_back) = cx
                    .background_executor()
                    .spawn(async move {
                        let (mut found, rc) = if rescan_dl {
                            (rf_win::downloads_watch::detect_new_downloads(&d_cl, &mut seen_cl, Duration::from_secs(120)), Vec::new())
                        } else {
                            rf_win::downloads_watch::detect_changed_downloads(&d_cl, &pending_dl_names, &mut seen_cl, Duration::from_secs(120))
                        };
                        if rescan_dl && found.is_empty() && !pending_dl_names.is_empty() {
                            let (extra, rc2) = rf_win::downloads_watch::detect_changed_downloads(&d_cl, &pending_dl_names, &mut seen_cl, Duration::from_secs(120));
                            found.extend(extra);
                            return (found, rc2, seen_cl);
                        }
                        (found, rc, seen_cl)
                    })
                    .await;
                seen_downloads = seen_back;
                for name in recheck {
                    let tx_rc = tx.clone();
                    cx.spawn(async move |cx| {
                        cx.background_executor().timer(Duration::from_millis(700)).await;
                        let _ = tx_rc.unbounded_send(HwEvent::RecheckDownload(name));
                    })
                    .detach();
                }
                if !new_dls.is_empty() {
                    let _ = cx.update(|cx| emit_completed_downloads(new_dls, cx));
                }
            }

            if notifs_on && !pending_clip.is_empty() {
                let _ = cx.update(|cx| {
                    for meta in pending_clip {
                        let dims = format!("{}×{} · Saved to EasyClip", meta.width, meta.height);
                        let action = meta.preview_path.map(std::path::PathBuf::from).map(AlertAction::OpenFile);
                        push_alert_full(
                            L::Camera,
                            "Screenshot captured".into(),
                            dims,
                            "Snipping Tool".into(),
                            action,
                            None,
                            SKY,
                            true,
                            false,
                            cx,
                        );
                    }
                });
            }

            if notifs_on && (!pending_shot_names.is_empty() || rescan_shots) && let Some(ref d) = shot_dir {
                let d_cl = d.clone();
                let mut seen_cl = std::mem::take(&mut seen_shots);
                let (new_shots, recheck, seen_back) = cx
                    .background_executor()
                    .spawn(async move {
                        let (found, rc) = if rescan_shots {
                            (rf_win::downloads_watch::detect_new_downloads(&d_cl, &mut seen_cl, Duration::from_secs(30)), Vec::new())
                        } else {
                            rf_win::downloads_watch::detect_changed_downloads(&d_cl, &pending_shot_names, &mut seen_cl, Duration::from_secs(30))
                        };
                        (found, rc, seen_cl)
                    })
                    .await;
                seen_shots = seen_back;
                for name in recheck {
                    let tx_rc = tx.clone();
                    cx.spawn(async move |cx| {
                        cx.background_executor().timer(Duration::from_millis(700)).await;
                        let _ = tx_rc.unbounded_send(HwEvent::RecheckScreenshot(name));
                    })
                    .detach();
                }
                if !new_shots.is_empty() {
                    let _ = cx.update(|cx| emit_saved_screenshots(new_shots, cx));
                }
            }

            let mut events = Vec::new();
            if status_alerts {
                let (c, n, s) = system_osd_watch::read_lock_keys();
                let evs = hw.observe_locks(c, n, s);
                if lock_seeded {
                    events.extend(evs);
                } else {
                    lock_seeded = true;
                }
            } else {
                lock_seeded = false;
            }

            if enabled && lcd_supported == Some(true) {
                if let Some(pct) = rf_win::sysstatus::brightness::read_laptop_brightness_percent() {
                    let evs = hw.observe_brightness(pct);
                    if brightness_seeded {
                        events.extend(evs);
                    } else {
                        brightness_seeded = true;
                    }
                }
            } else {
                brightness_seeded = false;
            }

            if !events.is_empty() {
                let _ = cx.update(|cx| emit_osd_events(events, cx));
            }

            let need_key_or_lcd_poll = status_alerts || (enabled && lcd_supported == Some(true));
            if !need_key_or_lcd_poll {
                // Zero-wakeup sleep until Settings / visibility / DirWatch / ClipboardImage fires.
                let Some(ev) = rx.next().await else { break };
                first_ev = Some(ev);
                continue;
            }

            let poll_ms = if rf_win::power_lifecycle::is_energy_saver() { 900 } else { 320 };
            let timer_fut = cx.background_executor().timer(Duration::from_millis(poll_ms)).fuse();
            futures::pin_mut!(timer_fut);
            futures::select! {
                ev = rx.next().fuse() => {
                    let Some(ev) = ev else { break };
                    first_ev = Some(ev);
                }
                _ = timer_fut => {}
            }
        }
    });
    if cx.has_global::<IslandState>() {
        cx.global_mut::<IslandState>()._hw_watch = Some(task);
    }
}

/// Refreshes local AI token usage strictly off the UI thread (deferred past wake settle window).
pub fn refresh_token_usage(cx: &mut App) {
    if !cx.has_global::<IslandState>() {
        return;
    }
    let panel_usage_open = is_open(cx) && cx.global::<IslandState>().active_tab == IslandTab::Usage;
    let enabled = panel_usage_open
        || (island_surface_enabled(cx)
            && cx.try_global::<crate::settings::Settings>()
                .is_some_and(|s| s.dock_top_pill.island_token_usage));
    let state = cx.global_mut::<IslandState>();
    if !enabled {
        state._usage_task = None;
        state.usage_refreshing = false;
        return;
    }
    if state.usage_refreshing {
        return;
    }
    state.usage_refreshing = true;
    let task = cx.spawn(async move |cx| {
        if let Some(wait) = rf_win::power_lifecycle::post_wake_remaining(rf_win::power_lifecycle::Wake::Tray.ms()) {
            cx.background_executor().timer(wait).await;
        }
        let summary = cx
            .background_executor()
            .spawn(async move {
                if rf_win::power_lifecycle::is_suspended() {
                    return None;
                }
                Some(token_usage::load_and_summarize())
            })
            .await;
        let _ = cx.update(|cx| {
            if cx.has_global::<IslandState>() {
                let st = cx.global_mut::<IslandState>();
                st.usage_stale = summary.is_none();
                if let Some(summary) = summary {
                    st.usage = summary;
                    st.usage_updated = Some(rf_win::toasts::now_unix());
                }
                st.usage_refreshing = false;
                notify_island_surfaces(cx);
            }
        });
    });
    cx.global_mut::<IslandState>()._usage_task = Some(task);
}

/// Refreshes GitHub contribution activity strictly off the UI thread (deferred past wake).
pub fn refresh_github(force: bool, cx: &mut App) {
    if !cx.has_global::<IslandState>() {
        return;
    }
    let user = cx
        .try_global::<crate::settings::Settings>()
        .and_then(|s| s.island_github_username.clone())
        .map(|s| s.trim().trim_start_matches('@').to_string())
        .filter(|s| !s.is_empty());
    let panel_github_open = is_open(cx) && cx.global::<IslandState>().active_tab == IslandTab::GitHub;
    let pinned_gh = cx
        .try_global::<crate::settings::Settings>()
        .is_some_and(|s| s.dock_top_pill.island_idle_pin == IslandIdlePin::GitHub);
    if !force && !panel_github_open && !(island_surface_enabled(cx) && (user.is_some() || pinned_gh)) {
        return;
    }
    let req_id = {
        let st = cx.global_mut::<IslandState>();
        if let Some(user) = &user && st.github.as_ref().is_some_and(|cached| !cached.username.eq_ignore_ascii_case(user)) {
            st.github = None;
        }
        st.github_req_id = st.github_req_id.wrapping_add(1);
        st.github_refreshing = true;
        st.github_error = None;
        st.github_req_id
    };
    notify_island_surfaces(cx);
    let task = cx.spawn(async move |cx| {
        if !force
            && let Some(wait) = rf_win::power_lifecycle::post_wake_remaining(rf_win::power_lifecycle::Wake::Tray.ms())
        {
            cx.background_executor().timer(wait).await;
        }
        let res = cx
            .background_executor()
            .spawn(async move {
                if rf_win::power_lifecycle::is_suspended() {
                    return Err(String::new());
                }
                github_activity::fetch_activity(user.as_deref(), force)
            })
            .await;
        let _ = cx.update(|cx| {
            if cx.has_global::<IslandState>() {
                let st = cx.global_mut::<IslandState>();
                if st.github_req_id != req_id {
                    return;
                }
                st.github_refreshing = false;
                match res {
                    Ok(act) => {
                        st.github = Some(act);
                        st.github_error = None;
                    }
                    Err(err) if !err.is_empty() => {
                        st.github_error = Some(err);
                    }
                    Err(_) => {}
                }
                notify_island_surfaces(cx);
            }
        });
    });
    cx.global_mut::<IslandState>()._github_task = Some(task);
}

#[allow(clippy::too_many_arguments)]
pub fn push_alert_colored(
    icon: L,
    title: String,
    detail: String,
    fraction: Option<f32>,
    accent_hex: u32,
    is_notification: bool,
    is_critical: bool,
    cx: &mut App,
) {
    push_alert_full(icon, title, detail, String::new(), None, fraction, accent_hex, is_notification, is_critical, cx);
}

#[allow(clippy::too_many_arguments)]
pub fn push_slider_alert(
    icon: L,
    title: String,
    readout: String,
    fraction: f32,
    slider_kind: SliderKind,
    accent_hex: u32,
    cx: &mut App,
) {
    push_alert_internal(
        icon,
        title,
        readout,
        String::new(),
        None,
        Some(fraction.clamp(0.0, 1.0)),
        Some(slider_kind),
        accent_hex,
        false,
        false,
        cx,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn push_alert_full(
    icon: L,
    title: String,
    detail: String,
    source_app: String,
    action: Option<AlertAction>,
    fraction: Option<f32>,
    accent_hex: u32,
    is_notification: bool,
    is_critical: bool,
    cx: &mut App,
) {
    push_alert_internal(
        icon,
        title,
        detail,
        source_app,
        action,
        fraction,
        None,
        accent_hex,
        is_notification,
        is_critical,
        cx,
    );
}

#[allow(clippy::too_many_arguments)]
fn push_alert_internal(
    icon: L,
    title: String,
    detail: String,
    source_app: String,
    action: Option<AlertAction>,
    fraction: Option<f32>,
    slider_kind: Option<SliderKind>,
    accent_hex: u32,
    is_notification: bool,
    is_critical: bool,
    cx: &mut App,
) {
    if !cx.has_global::<IslandState>() {
        ensure_init(cx);
    }
    let dnd = cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_dnd);
    let quiet = is_notification && (dnd || super::right::is_dnd());
    let is_app_alert = action.as_ref().and_then(AlertAction::notification_app).is_some();
    let hold_ms = if is_notification { NOTIF_ALERT_MS } else if slider_kind.is_some() { 2_200 } else { DEFAULT_ALERT_MS };
    let anim_on = island_animations();
    let st = cx.global_mut::<IslandState>();
    let now = Instant::now();
    let id = st.next_id;
    st.next_id += 1;
    let now_ms = now_ms_since(st.epoch);
    if let Some(f) = fraction {
        // Critically damped 180 ms slider spring preserves velocity when keys are tapped or held.
        st.slider_track.retarget(f.clamp(0.0, 1.0), 180.0, 0.0, anim_on, now_ms);
    }
    let item = IslandAlertItem {
        id,
        icon,
        title,
        detail,
        source_app,
        action,
        fraction,
        slider_kind,
        accent_hex,
        is_notification,
        is_critical,
        expires_at: now + Duration::from_millis(hold_ms),
    };
    if slider_kind.is_none() && !is_app_alert {
        st.recent_alerts.push_front(item.clone());
        st.recent_alerts.truncate(MAX_RECENT_ALERTS);
    }
    if quiet {
        notify_island_surfaces(cx);
        return;
    }
    let lower_priority = st.active_alert.as_ref().is_some_and(|active| {
        active.expires_at > now
            && ((active.is_critical && !is_critical)
                || (slider_kind.is_some() && active.slider_kind.is_none() && active.action.is_some()))
    });
    if is_notification && !is_critical && (lower_priority || st.active_alert.as_ref().is_some_and(|a| {
        a.expires_at > now && a.is_notification
    })) {
        let mut pending = item;
        pending.expires_at = now + Duration::from_secs(20);
        st.pending_notifications.push_back(pending);
        if st.pending_notifications.len() > 5 {
            st.pending_notifications.pop_front();
        }
        notify_island_surfaces(cx);
        return;
    }
    if lower_priority {
        notify_island_surfaces(cx);
        return;
    }
    show_alert(item, cx);
}

fn show_alert(item: IslandAlertItem, cx: &mut App) {
    let id = item.id;
    let hold = item.expires_at.saturating_duration_since(Instant::now());
    let st = cx.global_mut::<IslandState>();
    st.active_alert = Some(item);
    let clear_task = cx.spawn(async move |cx| {
        cx.background_executor().timer(hold + Duration::from_millis(30)).await;
        let _ = cx.update(|cx| {
            if cx.has_global::<IslandState>()
                && cx.global::<IslandState>().active_alert.as_ref().is_some_and(|a| a.id == id)
            {
                let settings = cx.try_global::<crate::settings::Settings>();
                let dnd = super::right::is_dnd() || settings.is_some_and(|s| s.dock_dnd);
                let now = Instant::now();
                let usable: VecDeque<_> = cx.global::<IslandState>().pending_notifications.iter()
                    .filter(|alert| alert.expires_at > now && notification_enabled(alert, settings))
                    .cloned().collect();
                let st = cx.global_mut::<IslandState>();
                st.active_alert = None;
                st.pending_notifications = if dnd { VecDeque::new() } else { usable };
                if let Some(mut next) = st.pending_notifications.pop_front() {
                    next.expires_at = now + Duration::from_millis(NOTIF_ALERT_MS);
                    show_alert(next, cx);
                    return;
                }
                notify_island_surfaces(cx);
            }
        });
    });
    cx.global_mut::<IslandState>()._alert_clear_task = Some(clear_task);
    notify_island_surfaces(cx);
}

/// Pushes an alert or transient notification banner into EasyIsland (semantic accent chosen automatically).
pub fn push_alert(
    icon: L,
    title: String,
    detail: String,
    fraction: Option<f32>,
    is_notification: bool,
    is_critical: bool,
    cx: &mut App,
) {
    let lower = title.to_ascii_lowercase();
    let hex = if is_critical || lower.contains("fail") || lower.contains("muted") {
        CORAL
    } else if lower.contains("brightness") || lower.contains("lock") || lower.contains("performance") {
        AMBER
    } else if lower.contains("copied") || lower.contains("done") || lower.contains("efficiency") || lower.contains("charg") {
        EMERALD
    } else {
        SKY
    };
    push_alert_colored(icon, title, detail, fraction, hex, is_notification, is_critical, cx);
}

pub fn push_notification(toast: &rf_win::toasts::Toast, count: usize, cx: &mut App) {
    let (app, title, body) = (toast.app.as_str(), toast.title.as_str(), toast.body.as_str());
    // Auto-detect on-device 2FA/OTP codes without ever persisting them to disk or silently
    // overwriting the user's active clipboard.
    if let Some(code) = rf_win::otp_codes::extract_otp_code(title, body) {
        let heading = format!("Code: {code}");
        let detail = if app.trim().is_empty() {
            "Verification code · click to copy".to_string()
        } else {
            format!("{app} · click to copy")
        };
        let action = AlertAction::CopyOtp { app_id: toast.app_id.clone(), code };
        push_alert_full(L::Lock, heading, detail, app.to_string(), Some(action), None, EMERALD, true, true, cx);
        return;
    }
    let heading = if title.trim().is_empty() { app.to_string() } else { title.to_string() };
    let detail = if count > 1 {
        format!("{app} · {count} new notifications")
    } else if body.trim().is_empty() {
        app.to_string()
    } else if !app.trim().is_empty() && !title.trim().is_empty() {
        format!("{app} · {body}")
    } else {
        body.to_string()
    };
    push_alert_full(L::Bell, heading, detail, app.to_string(), Some(AlertAction::OpenNotifications(toast.app_id.clone())), None, SKY, true, false, cx);
}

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
        remaining: Duration::from_secs(secs),
        ..QuickTimer::default()
    };
    resume_quick_timer(cx);
}

fn resume_quick_timer(cx: &mut App) {
    let timer = &mut cx.global_mut::<IslandState>().quick_timer;
    let Some(end_at) = timer.resume_at(Instant::now()) else { return };
    let task = cx.spawn(async move |cx| {
        cx.background_executor().timer(end_at.saturating_duration_since(Instant::now())).await;
        let _ = cx.update(|cx| {
            if !cx.has_global::<IslandState>() { return }
            let timer = &mut cx.global_mut::<IslandState>().quick_timer;
            if !timer.complete(end_at) { return }
            let label = timer.label.clone();
            push_alert_colored(L::Clock, format!("{label} done"), String::new(), None, AMBER, false, true, cx);
            rf_win::sound::notify();
        });
    });
    cx.global_mut::<IslandState>().quick_timer_task = Some(task);
    notify_island_surfaces(cx);
}

pub fn quick_timer_toggle(cx: &mut App) {
    ensure_init(cx);
    let st = cx.global_mut::<IslandState>();
    if st.quick_timer.running {
        st.quick_timer.pause_at(Instant::now());
        st.quick_timer_task = None;
    } else if !st.quick_timer.remaining.is_zero() {
        resume_quick_timer(cx);
        return;
    }
    notify_island_surfaces(cx);
}

pub fn quick_timer_reset(cx: &mut App) {
    if cx.has_global::<IslandState>() {
        let s = cx.global_mut::<IslandState>();
        s.quick_timer.running = false;
        s.quick_timer.remaining = Duration::from_secs(s.quick_timer.total_secs);
        s.quick_timer_task = None;
        notify_island_surfaces(cx);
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
    notify_island_surfaces(cx);
}

pub fn stopwatch_reset(cx: &mut App) {
    if cx.has_global::<IslandState>() {
        cx.global_mut::<IslandState>().stopwatch = StopwatchState::default();
        notify_island_surfaces(cx);
    }
}

fn notification_enabled(alert: &IslandAlertItem, settings: Option<&crate::settings::Settings>) -> bool {
    let app = alert.action.as_ref().and_then(AlertAction::notification_app);
    app.is_none_or(|app| settings.is_some_and(|s| {
        s.dock_top_pill.island_notifications
            && s.island_notification_apps.contains_key(app)
            && !s.island_muted_notification_apps.contains(app)
    }))
}

pub fn current_signals(cx: &App) -> IslandSignals {
    let media = cx
        .try_global::<super::sysstate::SysState>()
        .and_then(|s| s.media.as_ref())
        .and_then(|m| m.session.as_ref());
    let has_media = media.is_some_and(|s| !s.title.trim().is_empty());
    let media_playing = media.is_some_and(|s| s.playing);
    let has_active_timer = active_timer_snapshot(cx).is_some();
    let dnd_on = cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_dnd);
    let st = cx.try_global::<IslandState>();
    let has_token_usage = cx
        .try_global::<crate::settings::Settings>()
        .is_none_or(|s| s.dock_top_pill.island_token_usage)
        && st.is_some_and(|s| s.usage.today_total > 0);
    let dnd = dnd_on || super::right::is_dnd();
    let alert = st.and_then(|s| s.active_alert.as_ref()).filter(|a| {
        Instant::now() < a.expires_at && (!a.is_notification || !dnd)
            && notification_enabled(a, cx.try_global::<crate::settings::Settings>())
    });
    IslandSignals {
        has_media,
        media_playing,
        has_active_timer,
        has_token_usage,
        transient_is_critical: alert.is_some_and(|a| a.is_critical),
        transient_is_osd: alert.is_some_and(|a| !a.is_notification),
        transient_is_notification: alert.is_some_and(|a| a.is_notification),
        dnd_on: dnd,
        expanded: is_open(cx),
    }
}

pub fn capsule_colors(dark: bool, style: IslandStyle) -> (Hsla, Hsla, Hsla) {
    match style {
        IslandStyle::ClassicBlack => (rgb(0x000000).into(), rgba(0xFFFFFF22).into(), rgb(0xFFFFFF).into()),
        IslandStyle::Adaptive => (
            if dark { rgba(0x101319D8).into() } else { rgba(0xF8FAFCDE).into() },
            if dark { rgba(0xFFFFFF26).into() } else { rgba(0x0F172A1E).into() },
            if dark { rgb(0xF8FAFC).into() } else { rgb(0x0F172A).into() },
        ),
    }
}

fn render_waveform(bars: [f32; 5], color: Hsla, max_h: f32, bar_w: f32) -> impl IntoElement {
    h_flex()
        .gap(px(2.0))
        .h(px(max_h))
        .items_center()
        .flex_shrink_0()
        .children(bars.into_iter().map(move |frac| {
            div()
                .w(px(bar_w))
                .h(px((max_h * frac).max(3.0)))
                .rounded_full()
                .bg(color)
        }))
}

/// Renders the morphing EasyIsland capsule inside EasyBar (`Idle`, `Compact`, `Split`, `Transient`).
pub fn render_bar_capsule(mon: MonId, dark: bool, _accent: Hsla, cx: &App) -> AnyElement {
    let style = cx
        .try_global::<crate::settings::Settings>()
        .map_or(IslandStyle::Adaptive, |s| s.dock_top_pill.island_style);
    let (idle_pin, pinned_acc_id) = cx
        .try_global::<crate::settings::Settings>()
        .map_or((IslandIdlePin::Auto, None), |s| (s.dock_top_pill.island_idle_pin, s.island_idle_account_id.clone()));
    let sig = current_signals(cx);
    let res = resolve_presentation_with_pin(&sig, idle_pin);
    let target_geom = res.form.bar_geom();
    let (bg, base_border, fg) = capsule_colors(dark, style);
    let st = cx.try_global::<IslandState>();
    let active_slider = if res.form == IslandForm::Transient {
        st.and_then(|s| s.active_alert.as_ref()).and_then(|a| a.slider_kind)
    } else {
        None
    };

    // Sample interruptible velocity-preserving springs for liquid width/height morphing.
    let (cur_w, cur_h) = if let Some(s) = st {
        let now_ms = now_ms_since(s.epoch);
        let (wn, _, _) = s.width_track.sample(now_ms);
        let (hn, _, _) = s.height_track.sample(now_ms);
        let w = (wn * 348.0).clamp(64.0, 348.0);
        let h = (18.0 + hn * 10.0).clamp(20.0, 26.0);
        if active_slider.is_some() {
            (w.max(324.0), h.clamp(24.0, 26.0))
        } else {
            (w, h)
        }
    } else if active_slider.is_some() {
        (336.0, 25.0)
    } else {
        (target_geom.width, target_geom.height)
    };
    let cur_radius = cur_h * 0.5;
    let phase = st.map_or(0.0, |s| s.epoch.elapsed().as_secs_f32());
    let art_img = st.and_then(|s| s.art.as_ref()).map(|(_, img)| img.clone());

    let (semantic_hex, border_col): (u32, Hsla) = match res.form {
        IslandForm::Transient => {
            let hex = st.and_then(|s| s.active_alert.as_ref()).map_or(SKY, |a| a.accent_hex);
            let tint: Hsla = rgb(hex).into();
            (hex, Hsla { a: 0.42, ..tint })
        }
        _ => match res.primary {
            IslandTab::Timer => (AMBER, if style == IslandStyle::ClassicBlack { Hsla { a: 0.30, ..rgb(AMBER).into() } } else { base_border }),
            IslandTab::Media if sig.media_playing => (CORAL, base_border),
            IslandTab::Usage => (0x10A37F, base_border),
            IslandTab::GitHub => (0x39D353, base_border),
            _ => (SKY, base_border),
        },
    };
    let sem: Hsla = rgb(semantic_hex).into();
    let calendar_settings = cx.try_global::<crate::settings::Settings>().map(|s| &s.dock_top_pill);
    let up_next = st.and_then(|s| s.upcoming_event.as_ref())
        .filter(|_| calendar_settings.is_some_and(|s| s.island_up_next));
    let idle_event = res.form == IslandForm::Idle && up_next.is_some();

    let pill_content: AnyElement = match res.form {
        IslandForm::Idle if let Some((start, title)) = up_next => {
            let format = if start.date() == chrono::Local::now().date_naive() { "%H:%M" } else { "%a %H:%M" };
            let mut label = start.format(format).to_string();
            if calendar_settings.is_some_and(|s| s.island_up_next_title_in_pill) {
                label.push(' ');
                label.push_str(title);
            }
            h_flex().size_full().items_center().justify_center().gap(px(5.0)).px(px(7.0))
                .child(Icon::new(L::Calendar).size(px(11.0)).flex_shrink_0())
                .child(div().truncate().text_size(px(11.0)).text_color(fg).child(label))
                .into_any_element()
        }
        IslandForm::Idle => h_flex()
            .size_full()
            .justify_center()
            .items_center()
            .gap(px(5.0))
            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(rgba(0xFFFFFF38)))
            .child(div().w(px(22.0)).h(px(3.5)).rounded_full().bg(rgba(0xFFFFFF20)))
            .into_any_element(),

        IslandForm::Transient => {
            let (alert_id, icon, title, detail, frac, slider_kind) = if let Some(a) = st.and_then(|s| s.active_alert.as_ref()) {
                (a.id, a.icon, a.title.clone(), a.detail.clone(), a.fraction, a.slider_kind)
            } else {
                (0, L::Bell, "Alert".into(), String::new(), None, None)
            };
            let anim_on = island_animations();
            if let (Some(_kind), Some(f)) = (slider_kind, frac) {
                let pct = st.map_or_else(|| f.clamp(0.0, 1.0), |s| {
                    let (sv, _, settled) = s.slider_track.sample(now_ms_since(s.epoch));
                    if settled { f.clamp(0.0, 1.0) } else { sv.clamp(0.0, 1.0) }
                });
                let track_w: f32 = 148.0;
                let track_h: f32 = 8.0;
                let fill_w = (track_w * pct).max(if pct > 0.0 { 6.0 } else { 0.0 });
                let thumb_d: f32 = 10.0;
                let thumb_left = (fill_w - thumb_d * 0.5).clamp(0.0, track_w - thumb_d);
                let fill_end: Hsla = match _kind {
                    SliderKind::Brightness => rgb(0xFFD60A).into(),
                    SliderKind::Volume if semantic_hex == CORAL => rgb(CORAL).into(),
                    SliderKind::Volume => rgb(0x5AC8FA).into(),
                };
                h_flex()
                    .size_full()
                    .px(px(7.0))
                    .gap(px(8.0))
                    .items_center()
                    .child(
                        div()
                            .w(px(21.0))
                            .h(px(21.0))
                            .rounded_full()
                            .bg(Hsla { a: 0.22, ..sem })
                            .border_1()
                            .border_color(Hsla { a: 0.42, ..sem })
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(Icon::new(icon).size(px(12.0)).text_color(sem)),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .flex_shrink_0()
                            .child(title),
                    )
                    // Precision multi-tick slider track
                    .child(
                        div()
                            .relative()
                            .w(px(track_w))
                            .h(px(14.0))
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .relative()
                                    .w(px(track_w))
                                    .h(px(track_h))
                                    .rounded_full()
                                    .bg(Hsla { a: 0.16, ..fg })
                                    .overflow_hidden()
                                    // Gradient active fill bar
                                    .child(
                                        div()
                                            .h_full()
                                            .w(px(fill_w))
                                            .rounded_full()
                                            .bg(linear_gradient(
                                                90.0,
                                                linear_color_stop(sem, 0.0),
                                                linear_color_stop(fill_end, 1.0),
                                            )),
                                    )
                                    // Fine ruler ticks at 10% intervals (stronger at 25/50/75%)
                                    .children([10u32, 20, 25, 30, 40, 50, 60, 70, 75, 80, 90].into_iter().map(move |t| {
                                        let major = matches!(t, 25 | 50 | 75);
                                        let x = track_w * (t as f32 / 100.0);
                                        div()
                                            .absolute()
                                            .left(px(x))
                                            .top(px(if major { 0.0 } else { 2.0 }))
                                            .w(px(if major { 1.0 } else { 0.75 }))
                                            .h(px(if major { track_h } else { track_h - 4.0 }))
                                            .bg(if major { rgba(0x00000048) } else { rgba(0xFFFFFF24) })
                                    })),
                            )
                            // Crisp circular thumb knob
                            .when(pct > 0.0, |wrap| {
                                wrap.child(
                                    div()
                                        .absolute()
                                        .left(px(thumb_left))
                                        .top(px((14.0 - thumb_d) * 0.5))
                                        .w(px(thumb_d))
                                        .h(px(thumb_d))
                                        .rounded_full()
                                        .bg(rgb(0xFFFFFF))
                                        .border_1()
                                        .border_color(Hsla { a: 0.55, ..sem }),
                                )
                            }),
                    )
                    // Tabular percentage readout
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(34.0))
                            .flex()
                            .justify_end()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(sem)
                            .child(detail),
                    )
                    .into_any_element()
            } else {
                let row = h_flex()
                    .size_full()
                    .px(px(9.0))
                    .gap(px(7.0))
                    .items_center()
                    .child(Icon::new(icon).size(px(13.0)).text_color(sem).flex_shrink_0())
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(5.0))
                            .items_center()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(title),
                            )
                            .when(!detail.is_empty() && frac.is_none(), |h| {
                                h.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(10.5))
                                        .text_color(Hsla { a: 0.68, ..fg })
                                        .child(detail),
                                )
                            }),
                    )
                    .when_some(frac, |h, f| {
                        h.child(
                            div()
                                .w(px(58.0))
                                .h(px(4.5))
                                .rounded_full()
                                .bg(Hsla { a: 0.22, ..fg })
                                .overflow_hidden()
                                .flex_shrink_0()
                                .child(div().h_full().w(px(58.0 * f.clamp(0.0, 1.0))).rounded_full().bg(sem)),
                        )
                    });
                if anim_on {
                    row.with_animation(
                        ("ei-alert-pop", alert_id as usize),
                        Animation::new(Duration::from_millis(165)).with_easing(ease_out_quint()),
                        |d, t| d.relative().top(px((1.0 - t) * -4.0)).opacity(0.25 + 0.75 * t),
                    )
                    .into_any_element()
                } else {
                    row.into_any_element()
                }
            }
        }

        _ => match res.primary {
            IslandTab::Timer => {
                let (rem, tot) = active_timer_snapshot(cx).map_or((0, 1), |(_, r, t, _)| (r, t.max(1)));
                let pct = (rem as f32 / tot as f32).clamp(0.0, 1.0);
                h_flex()
                    .size_full()
                    .px(px(8.0))
                    .gap(px(7.0))
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .w(px(14.0))
                            .h(px(14.0))
                            .rounded_full()
                            .border_2()
                            .border_color(Hsla { a: 0.28, ..sem })
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .w(px((6.0 * pct).max(3.0)))
                                    .h(px((6.0 * pct).max(3.0)))
                                    .rounded_full()
                                    .bg(sem),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(sem)
                            .child(format_countdown_short(rem)),
                    )
                    .into_any_element()
            }
            IslandTab::Usage => {
                let pinned = pinned_acc_id
                    .as_deref()
                    .and_then(|pid| st.and_then(|s| s.usage.accounts.iter().find(|a| a.account_id == pid)));
                let (dot_hex, label_txt, right_txt) = if let Some(acc) = pinned {
                    let rt = if acc.today_tokens == 0
                        && let Some(cnt) = acc.session_count
                    {
                        format!("{cnt} sess")
                    } else {
                        format_tokens(acc.today_tokens)
                    };
                    (provider_accent(acc.provider), acc.provider.short_label(), rt)
                } else {
                    let total = st.map_or(0, |s| s.usage.today_total);
                    let top = st.and_then(|s| s.usage.top_provider).map_or("AI", |p| p.short_label());
                    (0x10A37F, top, format_tokens(total))
                };
                let dot_c: Hsla = rgb(dot_hex).into();
                h_flex()
                    .size_full()
                    .px(px(9.0))
                    .gap(px(6.0))
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap(px(5.0))
                            .items_center()
                            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(dot_c))
                            .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(label_txt)),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(dot_c)
                            .child(right_txt),
                    )
                    .into_any_element()
            }
            IslandTab::GitHub => {
                let gh_txt = st
                    .and_then(|s| s.github.as_ref())
                    .map(|g| format!("{} commits", g.month_commits))
                    .unwrap_or_else(|| "GitHub".into());
                let green: Hsla = rgb(0x39D353).into();
                h_flex()
                    .size_full()
                    .px(px(10.0))
                    .gap(px(6.0))
                    .items_center()
                    .justify_center()
                    .child(div().w(px(6.5)).h(px(6.5)).rounded(px(2.0)).bg(green))
                    .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(gh_txt))
                    .into_any_element()
            }
            IslandTab::Alerts if idle_pin == IslandIdlePin::Clock => {
                let now = rf_win::dock::clock::local_time();
                let clock_txt = format!("{:02}:{:02}", now.hour, now.minute);
                h_flex()
                    .size_full()
                    .px(px(10.0))
                    .gap(px(6.0))
                    .items_center()
                    .justify_center()
                    .child(Icon::new(L::Clock).size(px(11.5)).text_color(sem))
                    .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(clock_txt))
                    .into_any_element()
            }
            IslandTab::Alerts if idle_pin == IslandIdlePin::Weather => {
                let temp_txt = cx
                    .try_global::<super::weather_state::WeatherState>()
                    .and_then(|w| w.observation.as_ref())
                    .map(|n| format!("{}°", n.temp_c.round() as i32))
                    .unwrap_or_else(|| "--°".into());
                h_flex()
                    .size_full()
                    .px(px(10.0))
                    .gap(px(6.0))
                    .items_center()
                    .justify_center()
                    .child(Icon::new(L::CloudSun).size(px(12.0)).text_color(rgb(AMBER)))
                    .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(temp_txt))
                    .into_any_element()
            }
            _ => {
                let media_s = cx
                    .try_global::<super::sysstate::SysState>()
                    .and_then(|s| s.media.as_ref())
                    .and_then(|m| m.session.as_ref());
                let playing = media_s.is_some_and(|s| s.playing);
                let label = media_s
                    .map(|m| m.title.clone())
                    .unwrap_or_default();
                let bars = waveform_bars(phase, playing);
                h_flex()
                    .size_full()
                    .px(px(6.0))
                    .gap(px(7.0))
                    .items_center()
                    .justify_between()
                    .child(if let Some(im) = art_img {
                        img(im)
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded(px(4.5))
                            .object_fit(ObjectFit::Cover)
                            .flex_shrink_0()
                            .into_any_element()
                    } else {
                        div()
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded(px(4.5))
                            .bg(Hsla { a: 0.25, ..sem })
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(Icon::new(L::Music).size(px(10.0)).text_color(sem))
                            .into_any_element()
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child(label),
                    )
                    .child(render_waveform(bars, sem, 12.0, 2.0))
                    .into_any_element()
            }
        },
    };

    let banner_action = cx.try_global::<IslandState>().and_then(|st| st.active_alert.as_ref())
        .filter(|alert| res.form == IslandForm::Transient && alert.expires_at > Instant::now())
        .and_then(|alert| alert.action.clone());
    let primary_pill = div()
        .id("easyisland-capsule")
        .relative()
        .overflow_hidden()
        .w(px(cur_w))
        .h(px(cur_h))
        .rounded(px(cur_radius))
        .bg(bg)
        .border_1()
        .border_color(border_col)
        .cursor_pointer()
        .hover(|s| s.opacity(0.95))
        .active(|s| s.opacity(super::motion::PRESS_OPACITY))
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            if let Some(ref action) = banner_action {
                run_alert_action(action, mon, cx);
            } else if idle_event {
                open_tab(mon, IslandTab::Timer, cx);
            } else {
                toggle(mon, cx);
            }
        })
        .on_scroll(move |ev: &ScrollEvent, _, cx| {
            let dy = f32::from(ev.delta.pixel_delta(px(16.0)).y);
            if let Some(kind) = active_slider {
                let step = if dy > 0.0 { 4 } else { -4 };
                match kind {
                    SliderKind::Volume => {
                        if let Some(a) = super::sysstate::audio(cx) {
                            let cur = rf_win::sysstatus::audio::percent(a.volume) as i32;
                            let next = (cur + step).clamp(0, 100) as u8;
                            rf_win::sysstatus::audio::set_volume(next as f32 / 100.0);
                        }
                    }
                    SliderKind::Brightness => {
                        if let Some(cur) = rf_win::sysstatus::brightness::read_laptop_brightness_percent() {
                            let next = (cur as i32 + step).clamp(0, 100) as u8;
                            let _ = rf_win::sysstatus::brightness::set_laptop_brightness_percent(next);
                        }
                    }
                }
                return;
            }
            if cx.has_global::<IslandState>() {
                let st = cx.global_mut::<IslandState>();
                st.active_tab = if dy < 0.0 {
                    st.active_tab.next()
                } else {
                    st.active_tab.prev()
                };
                cx.refresh_windows();
            }
        })
        .child(pill_content);

    if let Some(sec) = res.secondary {
        let (sec_icon, sec_hex) = match sec {
            IslandTab::Timer => (L::Clock, AMBER),
            IslandTab::Media => (L::Music, CORAL),
            IslandTab::Usage => (L::Sparkles, 0x10A37F),
            IslandTab::GitHub => (L::GitCommitHorizontal, 0x39D353),
            IslandTab::Alerts => (L::Bell, SKY),
        };
        let split_k = st.map_or(1.0, |s| s.split_track.sample(now_ms_since(s.epoch)).0.clamp(0.0, 1.0));
        let bub_sz = (target_geom.bubble_size * (0.55 + 0.45 * split_k)).max(12.0);
        h_flex()
            .gap(px(target_geom.split_gap * split_k))
            .items_center()
            .child(primary_pill)
            .child(
                div()
                    .id("easyisland-split-bubble")
                    .w(px(bub_sz))
                    .h(px(bub_sz))
                    .opacity(0.2 + 0.8 * split_k)
                    .rounded_full()
                    .bg(bg)
                    .border_1()
                    .border_color(Hsla { a: 0.34, ..rgb(sec_hex).into() })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                        open_tab(mon, sec, cx);
                    })
                    .child(Icon::new(sec_icon).size(px(11.5)).text_color(rgb(sec_hex))),
            )
            .into_any_element()
    } else {
        primary_pill.into_any_element()
    }
}

const PANEL_MARGIN: f32 = 4.0;

fn panel_rect_for(mon: MonId, tab: IslandTab, cx: &App) -> Option<(Rect, f32, f32, f32, i32)> {
    let (scale, work) = host::work_on(mon, cx)?;
    let (pw, ph, _) = IslandForm::expanded_panel_geom_for(tab);
    let m_px = (PANEL_MARGIN * scale).round().max(1.0) as i32;
    let gap = (6.0 * scale).round() as i32;
    let inset = gap + m_px;
    let w_px = ((pw * scale).round() as i32).min(work.width() - inset * 2).max(1);
    let h_px = ((ph * scale).round() as i32).min(work.height() - inset * 2).max(1);
    // Anchor strictly below the top bar / EasyBar so expanding never overlaps or clips into the bar
    // (even in `--try` preview mode or Top Pill mode where `work.top` equals `monitor.top`).
    let bar_rect = host::island_window_on(mon, super::host::Kind::Right, cx)
        .and_then(|(_, hwnd)| (hwnd != 0).then(|| island::rect(hwnd)).flatten())
        .filter(|r| r.top <= work.top + (24.0 * scale).round() as i32 && r.height() <= (72.0 * scale).round() as i32);
    let (anchor_x, anchor_top) = match bar_rect {
        Some(br) => (br.left + (br.width() - w_px) / 2, br.bottom.max(work.top)),
        None => (work.left + (work.width() - w_px) / 2, work.top),
    };
    let left = work.left + inset;
    let top = work.top + inset;
    let x_px = anchor_x.clamp(left, (work.right - w_px - inset).max(left));
    let y_px = (anchor_top + gap).clamp(top, (work.bottom - h_px - inset).max(top));
    // Expand the transparent outer window by `m_px` on every side so `hit::set_region` keeps
    // `EDGE_SLACK` outside the glass outline and never slices HyperGlass's glossy corner glow.
    Some((
        Rect::from_xywh(x_px - m_px, y_px - m_px, (w_px + m_px * 2).max(1), (h_px + m_px * 2).max(1)),
        scale,
        w_px as f32 / scale,
        h_px as f32 / scale,
        m_px,
    ))
}

fn resize_panel_for_tab(tab: IslandTab, cx: &mut App) {
    let Some((mon, hwnd)) = cx.try_global::<IslandPanelHost>().map(|h| (h.mon, h.hwnd)) else {
        return;
    };
    if hwnd == 0 {
        return;
    }
    if let Some((rect, scale, pw, ph, m_px)) = panel_rect_for(mon, tab, cx) {
        let (_, _, radius) = IslandForm::expanded_panel_geom_for(tab);
        let dark = host::is_dark(cx);
        let m_f = m_px as f32;
        let w_f = (pw * scale).round().max(1.0);
        let h_f = (ph * scale).round().max(1.0);
        let shape = [m_f, m_f, w_f, h_f];
        let opts = rf_win::glass::GlassOptions {
            dark,
            radius_px: Some(radius * scale),
            cut_corners: true,
            shape: Some(shape),
            shadow: None,
        };
        let parts = hit::parts(shape, radius * scale, &[], rect.width(), rect.height());
        host::on_message_loop(cx, move || {
            let _ = island::place(hwnd, rect);
            hit::set_region(hwnd, &parts);
            rf_win::glass::set_options(hwnd, opts);
        });
    }
}

pub fn toggle(mon: MonId, cx: &mut App) {
    ensure_init(cx);
    if cx.try_global::<IslandPanelHost>().is_some_and(|panel| panel.mon == mon) {
        dismiss(cx);
    } else {
        let sig = current_signals(cx);
        let tab = resolve_presentation(&IslandSignals { expanded: true, ..sig }).primary;
        open_tab(mon, tab, cx);
    }
}

pub fn open_tab(mon: MonId, tab: IslandTab, cx: &mut App) {
    ensure_init(cx);
    if cx.try_global::<IslandPanelHost>().is_some_and(|panel| panel.mon != mon) {
        dismiss(cx);
    }
    cx.global_mut::<IslandState>().active_tab = tab;
    if matches!(tab, IslandTab::Usage) {
        refresh_token_usage(cx);
    } else if matches!(tab, IslandTab::GitHub) {
        refresh_github(false, cx);
    }
    if is_open(cx) {
        resize_panel_for_tab(tab, cx);
        cx.refresh_windows();
        return;
    }
    let Some((rect, scale, pw, ph, m_px)) = panel_rect_for(mon, tab, cx) else {
        return;
    };
    let dark = host::is_dark(cx);
    let win_w = pw + PANEL_MARGIN * 2.0;
    let win_h = ph + PANEL_MARGIN * 2.0;
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(rect.left as f32 / scale), px(rect.top as f32 / scale)),
            size(px(win_w), px(win_h)),
        ))),
        display_id: host::dock_monitors(cx).into_iter().find(|(id, _)| *id == mon)
            .map(|(_, monitor)| DisplayId::new(monitor.handle as u64)),
        titlebar: None,
        focus: true,
        show: false,
        window_min_size: Some(size(px(1.0), px(1.0))),
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    let previous_window = rf_win::window::foreground();
    let Ok(handle) = cx.open_window(opts, move |window, cx| {
        let hwnd = crate::look::window::hwnd_of(window);
        let view = cx.new(|cx| IslandPanelView::new(hwnd, dark, tab, scale, pw, ph, m_px, cx));
        view.update(cx, |view, cx| window.focus(&view.focus, cx));
        view
    }) else {
        return;
    };
    let hwnd = handle.update(cx, |v, _, _| v.hwnd).unwrap_or(0);
    cx.set_global(IslandPanelHost { handle, mon, hwnd, previous_window });
    if hwnd != 0 {
        let (_, _, radius) = IslandForm::expanded_panel_geom_for(tab);
        let m_f = m_px as f32;
        let w_f = (pw * scale).round().max(1.0);
        let h_f = (ph * scale).round().max(1.0);
        let parts = hit::parts([m_f, m_f, w_f, h_f], radius * scale, &[], rect.width(), rect.height());
        host::on_message_loop(cx, move || {
            let _ = island::make_frameless_popup(hwnd);
            let _ = island::place(hwnd, rect);
            hit::set_region(hwnd, &parts);
            island::set_visible(hwnd, true);
        });
        let _ = handle.update(cx, |_, window, _| window.activate_window());
    }
}

pub fn dismiss(cx: &mut App) {
    if !cx.has_global::<IslandPanelHost>() { return }
    let host = cx.remove_global::<IslandPanelHost>();
    let restore_focus = host.previous_window != 0 && rf_win::window::is_foreground(host.hwnd);
    let _ = host.handle.update(cx, |_, window, _| window.remove_window());
    if restore_focus {
        rf_win::window::bring_to_front_quietly(host.previous_window);
    }
    poke_live_tick(cx);
}

pub(super) fn layout_changed(cx: &mut App) {
    let Some(panel) = cx.try_global::<IslandPanelHost>() else { return };
    if host::work_on(panel.mon, cx).is_none() || host::is_fullscreen(cx) {
        dismiss(cx);
    } else {
        let tab = cx.global::<IslandState>().active_tab;
        resize_panel_for_tab(tab, cx);
        poke_live_tick(cx);
    }
}

pub fn stop(cx: &mut App) {
    rf_win::native_osd_hide::stop();
    super::island_shortcut::stop(cx);
    dismiss(cx);
}

struct IslandPanelView {
    hwnd: isize,
    dark: bool,
    popup: Option<PopupGlass>,
    focus: FocusHandle,
    _watch: Option<Task<()>>,
    _esc_watch: Option<Task<()>>,
}

impl IslandPanelView {
    fn new(hwnd: isize, dark: bool, tab: IslandTab, scale: f32, pw: f32, ph: f32, m_px: i32, cx: &mut Context<Self>) -> Self {
        let popup = if hwnd != 0 {
            let (_, _, radius) = IslandForm::expanded_panel_geom_for(tab);
            grow::set_frameless(hwnd, true);
            let m_f = m_px as f32;
            let shape = [m_f, m_f, (pw * scale).round().max(1.0), (ph * scale).round().max(1.0)];
            Some(PopupGlass::start_dock_panel_shaped(hwnd, dark, shape, radius * scale))
        } else {
            None
        };
        let watch = (hwnd != 0).then(|| glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
        let esc_watch = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(Duration::from_millis(160)).await;
            let mut prev_esc = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
            let mut prev_l = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
            let mut prev_r = unsafe { (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0 };
            loop {
                cx.background_executor().timer(Duration::from_millis(30)).await;
                let esc = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
                let esc_edge = esc && !prev_esc;
                prev_esc = esc;
                if esc_edge {
                    let _ = cx.update(dismiss);
                    break;
                }
                let l = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                let r = unsafe { (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                let click_edge = (l && !prev_l) || (r && !prev_r);
                prev_l = l;
                prev_r = r;
                if click_edge
                    && hwnd != 0
                    && let Some((cx_px, cy_px)) = rf_win::dock::panel::cursor()
                    && let Some(rect) = island::rect(hwnd)
                {
                    let inside = cx_px >= rect.left && cx_px <= rect.right && cy_px >= rect.top && cy_px <= rect.bottom;
                    if !inside {
                        let _ = cx.update(dismiss);
                        break;
                    }
                }
            }
        }));
        Self { hwnd, dark, popup, focus: cx.focus_handle(), _watch: watch, _esc_watch: esc_watch }
    }
}

impl Render for IslandPanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx
            .try_global::<crate::settings::Settings>()
            .map_or(IslandStyle::Adaptive, |s| s.dock_top_pill.island_style);
        let fallback = self.popup.as_ref().is_none_or(|g| g.fallback());
        let pure_black = style == IslandStyle::ClassicBlack;
        let (bg, border, fg): (Hsla, Hsla, Hsla) = if pure_black {
            (rgb(0x000000).into(), rgba(0xFFFFFF22).into(), rgb(0xFFFFFF).into())
        } else {
            (
                glass_watch::dock_panel_fill(self.dark, fallback),
                if self.dark { rgba(0xFFFFFF28).into() } else { rgba(0x0F172A20).into() },
                if self.dark { rgb(0xF8FAFC).into() } else { rgb(0x0F172A).into() },
            )
        };
        let muted = Hsla { a: 0.62, ..fg };
        let chip_bg: Hsla = if self.dark || pure_black { rgba(0xFFFFFF16).into() } else { rgba(0x0F172A0E).into() };
        let active_tab = cx.try_global::<IslandState>().map_or(IslandTab::Media, |s| s.active_tab);
        let (_, _, radius) = IslandForm::expanded_panel_geom_for(active_tab);
        let anim_on = island_animations();
        let mon = cx.try_global::<IslandPanelHost>().map_or(MonId::HOME, |h| h.mon);
        let tab_accent: Hsla = match active_tab {
            IslandTab::Media => rgb(CORAL).into(),
            IslandTab::Timer => rgb(AMBER).into(),
            IslandTab::Usage => rgb(0x10A37F).into(),
            IslandTab::GitHub => rgb(0x39D353).into(),
            IslandTab::Alerts => rgb(SKY).into(),
        };

        let body: AnyElement = match active_tab {
            IslandTab::Media => render_media_tab(fg, muted, chip_bg, cx),
            IslandTab::Timer => render_timer_tab(fg, muted, chip_bg, cx),
            IslandTab::Usage => render_usage_tab(fg, muted, chip_bg, cx),
            IslandTab::GitHub => render_github_tab(fg, muted, chip_bg, self.dark || pure_black, cx),
            IslandTab::Alerts => render_alerts_tab(fg, muted, chip_bg, cx),
        };

        let body = if anim_on {
            super::motion::enter_tab_flex(body, ("ei-body", active_tab as usize), 5.0).into_any_element()
        } else {
            body
        };

        let shell = v_flex()
            .id("easyisland-expanded")
            .track_focus(&self.focus)
            .tab_group()
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                match key.key.as_str() {
                    "escape" => cx.defer(dismiss),
                    "tab" if key.modifiers.control => {
                        open_tab(mon, if key.modifiers.shift { active_tab.prev() } else { active_tab.next() }, cx);
                    }
                    "tab" => {
                        if key.modifiers.shift { window.focus_prev(cx); } else { window.focus_next(cx); }
                    }
                    "left" => open_tab(mon, active_tab.prev(), cx),
                    "right" => open_tab(mon, active_tab.next(), cx),
                    _ => return,
                }
                cx.stop_propagation();
            })
            .size_full()
            .p(px(16.0))
            .gap(px(12.0))
            .rounded(px(radius))
            .overflow_hidden()
            .bg(bg)
            .when(pure_black || fallback, |d| {
                d.border_1().border_color(if pure_black { Hsla { a: 0.24, ..tab_accent } } else { border })
            })
            .text_color(fg)
            // Compact concentric segmented tab strip
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .p(px(2.5))
                            .gap(px(2.5))
                            .rounded_full()
                            .bg(chip_bg)
                            .children(IslandTab::ALL.into_iter().map(|tab| {
                                let selected = tab == active_tab;
                                let icon = match tab {
                                    IslandTab::Media => L::Music,
                                    IslandTab::Timer => L::Clock,
                                    IslandTab::Usage => L::Sparkles,
                                    IslandTab::GitHub => L::GitCommitHorizontal,
                                    IslandTab::Alerts => L::Bell,
                                };
                                let sel_bg: Hsla = match tab {
                                    IslandTab::Media => rgb(CORAL).into(),
                                    IslandTab::Timer => rgb(AMBER).into(),
                                    IslandTab::Usage => rgb(0x10A37F).into(),
                                    IslandTab::GitHub => rgb(0x2EA043).into(),
                                    IslandTab::Alerts => rgb(SKY).into(),
                                };
                                h_flex()
                                    .id(("ei-tab", tab as usize))
                                    .tab_index(0)
                                    .focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                                    .px(px(8.5))
                                    .py(px(4.5))
                                    .gap(px(4.0))
                                    .items_center()
                                    .rounded_full()
                                    .bg(if selected { sel_bg } else { transparent_black().into() })
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if selected { gpui_kit::white() } else { muted })
                                    .cursor_pointer()
                                    .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        if cx.has_global::<IslandState>() {
                                            cx.global_mut::<IslandState>().active_tab = tab;
                                        }
                                        if matches!(tab, IslandTab::Usage) {
                                            refresh_token_usage(cx);
                                        } else if matches!(tab, IslandTab::GitHub) {
                                            refresh_github(false, cx);
                                        }
                                        resize_panel_for_tab(tab, cx);
                                        cx.refresh_windows();
                                    })
                                    .child(Icon::new(icon).size(px(11.5)))
                                    .child(tab.label())
                            })),
                    )
                    .child(
                        div()
                            .id("ei-close")
                            .tab_index(0)
                            .focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                            .w(px(26.0))
                            .h(px(26.0))
                            .rounded_full()
                            .bg(chip_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.85))
                            .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                            .on_click(|_, _, cx| {
                                cx.stop_propagation();
                                cx.defer(dismiss);
                            })
                            .child(Icon::new(L::X).size(px(12.5)).text_color(muted)),
                    ),
            )
            .child(div().id("ei-panel-body").flex_1().min_h_0().overflow_y_scroll().child(body));

        let card = if anim_on {
            shell
                .with_animation(
                    "ei-panel-open",
                    Animation::new(Duration::from_millis(super::motion::PANEL_MS)).with_easing(ease_out_quint()),
                    |d, t| d.opacity(0.35 + 0.65 * t),
                )
                .into_any_element()
        } else {
            shell.into_any_element()
        };
        div().size_full().p(px(PANEL_MARGIN)).child(card).into_any_element()
    }
}

fn render_media_tab(fg: Hsla, muted: Hsla, chip_bg: Hsla, cx: &App) -> AnyElement {
    let media_snap = cx.try_global::<super::sysstate::SysState>().and_then(|s| s.media.as_ref());
    let players = media_snap.filter(|m| m.players.len() > 1);
    let Some(s) = media_snap.and_then(|m| m.session.as_ref()) else {
        return v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .child(Icon::new(L::Music).size(px(26.0)).text_color(muted))
            .child(div().text_xs().text_color(muted).child("Nothing playing"))
            .when_some(players, |d, players| d.child(render_media_sources(players, fg, muted, chip_bg)))
            .into_any_element();
    };
    let playing = s.playing;
    let title = if s.title.trim().is_empty() { s.app.clone() } else { s.title.clone() };
    let artist = if s.artist.trim().is_empty() { s.app.clone() } else { s.artist.clone() };
    let art = cx.try_global::<IslandState>().and_then(|st| st.art.as_ref()).map(|(_, im)| im.clone());
    let phase = cx.try_global::<IslandState>().map_or(0.0, |st| st.epoch.elapsed().as_secs_f32());
    let coral: Hsla = rgb(CORAL).into();
    let bars = waveform_bars(phase, playing);
    let timeline = media_snap.and_then(|m| m.timeline);
    let (frac, elapsed_lbl, remain_lbl) = if let Some(tl) = timeline {
        let now = Instant::now();
        let f = tl.fraction_at(now, playing).clamp(0.0, 1.0);
        let dur_s = tl.duration_ms / 1000;
        let pos_s = ((f * tl.duration_ms as f32) as u64) / 1000;
        let rem_s = dur_s.saturating_sub(pos_s);
        (f, format_countdown_short(pos_s), format!("-{}", format_countdown_short(rem_s)))
    } else {
        (0.0, "0:00".into(), "--:--".into())
    };
    let mon = cx.try_global::<IslandPanelHost>().map_or(MonId::HOME, |h| h.mon);

    v_flex()
        .flex_1()
        .justify_between()
        .gap(px(8.0))
        .when_some(players, |d, players| d.child(render_media_sources(players, fg, muted, chip_bg)))
        // Top row: 52×52 album art + bold title / muted artist + animated coral waveform
        .child(
            h_flex()
                .w_full()
                .gap(px(12.0))
                .items_center()
                .child(if let Some(im) = art {
                    img(im)
                        .w(px(52.0))
                        .h(px(52.0))
                        .rounded(px(12.0))
                        .object_fit(ObjectFit::Cover)
                        .flex_shrink_0()
                        .into_any_element()
                } else {
                    div()
                        .w(px(52.0))
                        .h(px(52.0))
                        .rounded(px(12.0))
                        .bg(Hsla { a: 0.22, ..coral })
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(Icon::new(L::Music).size(px(22.0)).text_color(coral))
                        .into_any_element()
                })
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.0))
                        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(fg).truncate().child(title))
                        .child(div().text_xs().text_color(muted).truncate().child(artist)),
                )
                .child(render_waveform(bars, coral, 20.0, 2.8)),
        )
        // Middle row: interactive horizontal scrub bar + tabular elapsed/remaining timestamps
        .child({
            let dur_ms = timeline.map_or(0, |t| t.duration_ms);
            let can_seek = s.can_seek && dur_ms > 0;
            h_flex()
                .w_full()
                .gap(px(8.0))
                .items_center()
                .child(div().text_size(px(10.5)).font_weight(FontWeight::MEDIUM).text_color(muted).child(elapsed_lbl))
                .child(
                    div()
                        .id("ei-media-scrub")
                        .flex_1()
                        .h(px(12.0))
                        .flex()
                        .items_center()
                        .when(can_seek, |d| d.cursor_pointer())
                        .when(can_seek, |d| d.tab_index(0)
                            .focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                            .on_key_down(move |event: &KeyDownEvent, _, cx| {
                                let position = (frac * dur_ms as f32) as u64;
                                let target = match event.keystroke.key.as_str() {
                                    "left" => position.saturating_sub(5_000),
                                    "right" => position.saturating_add(5_000).min(dur_ms),
                                    _ => return,
                                };
                                cx.stop_propagation();
                                super::sysstate::media_seek(target, cx);
                            }))
                        .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                            if can_seek {
                                cx.stop_propagation();
                                let bar_w = (f32::from(window.viewport_size().width) - 120.0).max(80.0);
                                let rel_x = (f32::from(ev.position.x) - 60.0).clamp(0.0, bar_w);
                                let target_ms = ((rel_x / bar_w) as f64 * dur_ms as f64) as u64;
                                super::sysstate::media_seek(target_ms, cx);
                            }
                        })
                        .child(
                            div()
                                .w_full()
                                .h(px(5.0))
                                .rounded_full()
                                .bg(chip_bg)
                                .overflow_hidden()
                                .child(div().h_full().w(relative(frac)).rounded_full().bg(Hsla { a: 0.85, ..fg })),
                        ),
                )
                .child(div().text_size(px(10.5)).font_weight(FontWeight::MEDIUM).text_color(muted).child(remain_lbl))
        })
        // Bottom row: centered crisp transport buttons + audio output icon anchored right
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(div().w(px(30.0)))
                .child(
                    h_flex()
                        .gap(px(24.0))
                        .items_center()
                        .child(
                            div()
                                .id("ei-media-prev").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                                .w(px(34.0))
                                .h(px(34.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(s.can_previous, |d| d.cursor_pointer().active(|s| s.opacity(0.60))
                                    .on_click(|_, _, cx| super::sysstate::media_transport(Transport::Previous, cx)))
                                .when(!s.can_previous, |d| d.opacity(0.35))
                                .child(Icon::new(L::SkipBack).size(px(20.0)).text_color(fg)),
                        )
                        .child(
                            div()
                                .id("ei-media-play").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                                .w(px(40.0))
                                .h(px(40.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(s.can_toggle, |d| d.cursor_pointer().active(|s| s.opacity(0.60))
                                    .on_click(|_, _, cx| super::sysstate::media_transport(Transport::PlayPause, cx)))
                                .when(!s.can_toggle, |d| d.opacity(0.35))
                                .child(Icon::new(if playing { L::Pause } else { L::Play }).size(px(24.0)).text_color(fg)),
                        )
                        .child(
                            div()
                                .id("ei-media-next").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                                .w(px(34.0))
                                .h(px(34.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(s.can_next, |d| d.cursor_pointer().active(|s| s.opacity(0.60))
                                    .on_click(|_, _, cx| super::sysstate::media_transport(Transport::Next, cx)))
                                .when(!s.can_next, |d| d.opacity(0.35))
                                .child(Icon::new(L::SkipForward).size(px(20.0)).text_color(fg)),
                        ),
                )
                .child(
                    div()
                        .id("ei-media-output").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                        .w(px(30.0))
                        .h(px(30.0))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(chip_bg))
                        .active(|s| s.opacity(0.65))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            super::audio_panel::toggle(mon, cx);
                        })
                        .child(Icon::new(L::Volume2).size(px(15.0)).text_color(muted)),
                ),
        )
        .into_any_element()
}

fn render_media_sources(snapshot: &media::MediaSnapshot, fg: Hsla, muted: Hsla, chip_bg: Hsla) -> AnyElement {
    h_flex().gap(px(6.0)).flex_wrap().children(snapshot.players.iter().enumerate().map(|(index, (id, name))| {
        let selected = id == &snapshot.source_id;
        let id = id.clone();
        div().id(("ei-media-source", index)).tab_index(0)
            .focus_visible(|s| s.border_1().border_color(rgb(SKY)))
            .px(px(8.0)).py(px(3.0)).rounded_full().text_xs()
            .text_color(if selected { fg } else { muted })
            .when(selected, |d| d.bg(chip_bg))
            .cursor_pointer().child(name.clone())
            .on_click(move |_, _, cx| super::sysstate::media_pick_source(&id, cx))
    })).into_any_element()
}

fn render_timer_tab(fg: Hsla, muted: Hsla, chip_bg: Hsla, cx: &App) -> AnyElement {
    let (focus_rem, _focus_tot, focus_run) = super::cal_view::focus_state();
    let qt = cx.try_global::<IslandState>().map(|s| s.quick_timer.clone()).unwrap_or_default();
    let qt_rem = if qt.running {
        qt.ends_at.saturating_duration_since(Instant::now()).as_millis().div_ceil(1000) as u64
    } else {
        qt.remaining.as_millis().div_ceil(1000) as u64
    };
    let sw_secs = cx.try_global::<IslandState>().map_or(0, |s| s.stopwatch.elapsed_secs());
    let sw_run = cx.try_global::<IslandState>().is_some_and(|s| s.stopwatch.running);
    let amber: Hsla = rgb(AMBER).into();
    let amber_circle: Hsla = rgba(AMBER_BG).into();
    let mon = cx.try_global::<IslandPanelHost>().map_or(MonId::HOME, |panel| panel.mon);
    let upcoming = cx.try_global::<IslandState>().and_then(|s| s.upcoming_event.as_ref())
        .filter(|_| cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_top_pill.island_up_next));

    // Primary hero readout prioritizes whichever timer is live.
    let (hero_label, hero_secs, hero_running, is_qt): (String, u64, bool, bool) = if qt.running
        || (!focus_run && !sw_run && qt_rem != qt.total_secs) {
        (qt.label.clone(), qt_rem, qt.running, true)
    } else if focus_run {
        ("Focus".into(), focus_rem, true, false)
    } else if sw_run {
        ("Stopwatch".into(), sw_secs, true, false)
    } else {
        ("Timer".into(), focus_rem, false, false)
    };

    v_flex()
        .flex_1()
        .justify_between()
        .gap(px(10.0))
        .when_some(upcoming, |view, (start, title)| view.child(
            h_flex().id("ei-up-next").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY))).items_center().gap(px(8.0)).px(px(8.0)).py(px(5.0))
                .rounded(px(8.0)).bg(chip_bg).cursor_pointer().text_xs()
                .child(Icon::new(L::Calendar).size(px(14.0)))
                .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                .child(div().text_color(muted).child(start.format("%a %H:%M").to_string()))
                .on_click(move |_, _, cx| {
                    dismiss(cx);
                    super::panel::toggle_calendar_on(mon, cx);
                })
        ))
        // Authentic Apple Expanded Timer row: circular Pause/Play + Cancel left, label + large amber digits right
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .gap(px(10.0))
                        .items_center()
                        .child(
                            div()
                                .id("ei-timer-hero-toggle").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                                .w(px(48.0))
                                .h(px(48.0))
                                .rounded_full()
                                .bg(amber_circle)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .active(|s| s.opacity(0.72))
                                .on_click(move |_, _, cx| {
                                    if is_qt {
                                        quick_timer_toggle(cx);
                                    } else if sw_run {
                                        stopwatch_toggle(cx);
                                    } else {
                                        super::cal_view::focus_toggle(cx);
                                        notify_island_surfaces(cx);
                                    }
                                })
                                .child(Icon::new(if hero_running { L::Pause } else { L::Play }).size(px(20.0)).text_color(amber)),
                        )
                        .child(
                            div()
                                .id("ei-timer-hero-reset").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                                .w(px(48.0))
                                .h(px(48.0))
                                .rounded_full()
                                .bg(chip_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .active(|s| s.opacity(0.72))
                                .on_click(move |_, _, cx| {
                                    if is_qt {
                                        quick_timer_reset(cx);
                                    } else if sw_run {
                                        stopwatch_reset(cx);
                                    } else {
                                        super::cal_view::focus_reset();
                                        notify_island_surfaces(cx);
                                    }
                                })
                                .child(Icon::new(L::X).size(px(20.0)).text_color(fg)),
                        ),
                )
                .child(
                    h_flex()
                        .gap(px(8.0))
                        .items_end()
                        .child(div().pb(px(5.0)).text_xs().font_weight(FontWeight::MEDIUM).text_color(amber).child(hero_label))
                        .child(
                            div()
                                .text_size(px(36.0))
                                .line_height(px(38.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(amber)
                                .child(format_countdown_short(hero_secs)),
                        ),
                ),
        )
        // Compact quick countdown presets + stopwatch strip
        .child(
            h_flex()
                .w_full()
                .gap(px(6.0))
                .items_center()
                .justify_between()
                .children([1u64, 5, 15, 25].into_iter().map(|m| {
                    div()
                        .id(("ei-qt", m as usize)).tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                        .px(px(11.0))
                        .py(px(5.0))
                        .rounded_full()
                        .bg(chip_bg)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .cursor_pointer()
                        .active(|s| s.opacity(0.72))
                        .on_click(move |_, _, cx| quick_timer_start(&format!("{m}m"), m, cx))
                        .child(format!("{m}m"))
                }))
                .child(
                    h_flex()
                        .id("ei-sw-pill").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                        .px(px(10.0))
                        .py(px(5.0))
                        .gap(px(5.0))
                        .items_center()
                        .rounded_full()
                        .bg(if sw_run { amber_circle } else { chip_bg })
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if sw_run { amber } else { muted })
                        .cursor_pointer()
                        .active(|s| s.opacity(0.72))
                        .on_click(|_, _, cx| stopwatch_toggle(cx))
                        .child(Icon::new(L::Clock).size(px(11.0)))
                        .child(format_duration(sw_secs)),
                ),
        )
        .into_any_element()
}

fn format_reset_eta(reset_unix: Option<u64>) -> Option<String> {
    let ts = reset_unix?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let rem = ts.saturating_sub(now);
    if rem == 0 {
        return None;
    }
    if rem >= 86_400 {
        Some(format!("{}d {}h", rem / 86_400, (rem % 86_400) / 3_600))
    } else if rem >= 3_600 {
        Some(format!("{}h {}m", rem / 3_600, (rem % 3_600) / 60))
    } else {
        Some(format!("{}m", (rem / 60).max(1)))
    }
}

fn render_window_bar(label: &str, pct: f32, eta: Option<String>, fg: Hsla, muted: Hsla, emerald: Hsla) -> AnyElement {
    let clamped = (pct / 100.0).clamp(0.0, 1.0);
    let col: Hsla = if pct > 85.0 { rgb(CORAL).into() } else if pct > 65.0 { rgb(AMBER).into() } else { emerald };
    v_flex()
        .flex_1()
        .min_w_0()
        .gap(px(3.0))
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(div().text_size(px(10.0)).text_color(muted).child(label.to_string()))
                .child(
                    div()
                        .text_size(px(10.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(col)
                        .child(match eta {
                            Some(e) => format!("{pct:.0}% · {e}"),
                            None => format!("{pct:.0}% used"),
                        }),
                ),
        )
        .child(
            div()
                .w_full()
                .h(px(4.5))
                .rounded_full()
                .bg(Hsla { a: 0.16, ..fg })
                .overflow_hidden()
                .child(div().h_full().w(relative(clamped)).rounded_full().bg(col)),
        )
        .into_any_element()
}

fn render_usage_tab(fg: Hsla, muted: Hsla, chip_bg: Hsla, cx: &App) -> AnyElement {
    if cx.try_global::<crate::settings::Settings>().is_some_and(|s| !s.dock_top_pill.island_token_usage) {
        return div().text_xs().text_color(muted).child("AI usage tracking is off").into_any_element();
    }
    let sum = cx.try_global::<IslandState>().map(|s| s.usage.clone()).unwrap_or_default();
    let refreshing = cx.try_global::<IslandState>().is_some_and(|s| s.usage_refreshing);
    let pinned_acc_id = cx.try_global::<crate::settings::Settings>().and_then(|s| s.island_idle_account_id.clone());
    let emerald: Hsla = rgb(0x10A37F).into();
    let app_word = if sum.active_app_count == 1 { "app" } else { "apps" };
    let status = cx.try_global::<IslandState>().map_or_else(String::new, |s| {
        let updated = s.usage_updated.and_then(chrono::DateTime::from_timestamp_secs)
            .map(|time| time.with_timezone(&chrono::Local).format("%b %e, %H:%M").to_string());
        match (s.usage_stale, updated) {
            (true, Some(time)) => format!("Refresh interrupted · last read {time}"),
            (true, None) => "Refresh interrupted".into(),
            (false, Some(time)) if sum.accounts.is_empty() => format!("No local usage data · checked {time}"),
            (false, Some(time)) => format!("Updated {time}"),
            (false, None) => "Waiting for local usage data".into(),
        }
    });

    v_flex()
        .id("ei-usage-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .gap(px(8.0))
        .child(div().text_xs().text_color(muted).child(status))
        .child(
            v_flex()
                .p(px(12.0))
                .gap(px(8.0))
                .rounded(px(16.0))
                .bg(chip_bg)
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .child(
                            v_flex()
                                .gap(px(2.0))
                                .child(div().text_size(px(10.5)).text_color(muted).child(format!("Rolling usage · {} active {app_word}", sum.active_app_count)))
                                .child(
                                    h_flex()
                                        .gap(px(8.0))
                                        .items_end()
                                        .child(div().text_lg().font_weight(FontWeight::BOLD).text_color(fg).child(format!("{} tok", format_tokens(sum.today_total))))
                                        .child(div().pb(px(2.0)).text_size(px(10.5)).text_color(muted).child("last 24h")),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap(px(6.0))
                                .items_center()
                                .child(
                                    div()
                                        .id("ei-usage-add").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                                        .px(px(9.0))
                                        .py(px(4.0))
                                        .rounded_full()
                                        .bg(chip_bg)
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .cursor_pointer()
                                        .active(|s| s.opacity(0.72))
                                        .on_click(|_, _, cx| {
                                            cx.stop_propagation();
                                            let _ = token_usage::add_account_to_store(ProviderKind::ClaudeCode, "Work", Some(100_000));
                                            refresh_token_usage(cx);
                                        })
                                        .child("+ Account"),
                                )
                                .child(
                                    div()
                                        .id("ei-usage-refresh").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                                        .px(px(10.0))
                                        .py(px(4.0))
                                        .rounded_full()
                                        .bg(Hsla { a: 0.18, ..emerald })
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(emerald)
                                        .cursor_pointer()
                                        .active(|s| s.opacity(0.72))
                                        .on_click(|_, _, cx| refresh_token_usage(cx))
                                        .child(if refreshing { "Syncing…" } else { "Refresh" }),
                                ),
                        ),
                )
                // 5h · 24h · 7d · 30d rolling window pills
                .child(
                    h_flex()
                        .gap(px(6.0))
                        .children([
                            ("5h", format_tokens(sum.window_5h_total)),
                            ("24h", format_tokens(sum.today_total)),
                            ("7d", format_tokens(sum.week_total)),
                            ("30d", format_tokens(sum.month_total)),
                        ].into_iter().map(|(win, val)| {
                            h_flex()
                                .flex_1()
                                .px(px(8.0))
                                .py(px(4.0))
                                .rounded(px(9.0))
                                .bg(Hsla { a: 0.08, ..fg })
                                .items_center()
                                .justify_between()
                                .child(div().text_size(px(9.5)).text_color(muted).child(win))
                                .child(div().text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(val))
                        })),
                )
                // Live provider rate-limit bars (5-hour primary & 7-day secondary windows)
                .when(sum.codex_rate_limit_percent.is_some() || sum.codex_rate_limit_7d_percent.is_some(), |col| {
                    col.child(
                        h_flex()
                            .gap(px(12.0))
                            .when_some(sum.codex_rate_limit_percent, |h, rl| {
                                h.child(render_window_bar("5h window", rl, format_reset_eta(sum.codex_reset_5h_unix), fg, muted, emerald))
                            })
                            .when_some(sum.codex_rate_limit_7d_percent, |h, rl| {
                                h.child(render_window_bar("7d window", rl, format_reset_eta(sum.codex_reset_7d_unix), fg, muted, emerald))
                            }),
                    )
                }),
        )
        .when(sum.accounts.is_empty(), |v| {
            v.child(
                div()
                    .p(px(14.0))
                    .rounded(px(14.0))
                    .bg(chip_bg)
                    .text_xs()
                    .text_color(muted)
                    .child("Auto-detects Claude Code, Codex CLI, Gemini CLI, Antigravity (~/.gemini/antigravity), and %LOCALAPPDATA%\\EasyShell\\token_usage_hook.jsonl."),
            )
        })
        .children(sum.accounts.into_iter().enumerate().map(|(i, acc)| {
            let dot_hex = provider_accent(acc.provider);
            let dot: Hsla = rgb(dot_hex).into();
            let pct = acc.budget_fraction().unwrap_or(0.0).clamp(0.0, 1.0);
            let bar_col: Hsla = if pct > 0.9 { rgb(CORAL).into() } else if pct > 0.7 { rgb(AMBER).into() } else { dot };
            v_flex()
                .id(("ei-acc", i))
                .p(px(10.0))
                .gap(px(5.0))
                .rounded(px(14.0))
                .bg(chip_bg)
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(
                            h_flex()
                                .gap(px(7.0))
                                .items_center()
                                .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(dot))
                                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(acc.provider.display_name()))
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded_full()
                                        .bg(Hsla { a: 0.16, ..dot })
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(dot)
                                        .child(acc.label),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap(px(5.0))
                                .items_center()
                                .child({
                                    let value_lbl = if acc.today_tokens == 0
                                        && let Some(cnt) = acc.session_count
                                    {
                                        format!("{cnt} sessions")
                                    } else {
                                        format_tokens(acc.today_tokens)
                                    };
                                    div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(value_lbl)
                                })
                                .child({
                                    let pin_id = acc.account_id.clone();
                                    let is_pinned = pinned_acc_id.as_deref() == Some(acc.account_id.as_str());
                                    div()
                                        .id(("ei-acc-pin", i)).tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                                        .w(px(18.0))
                                        .h(px(18.0))
                                        .rounded_full()
                                        .bg(if is_pinned { Hsla { a: 0.22, ..dot } } else { transparent_black().into() })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(chip_bg))
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            let next_pin = if is_pinned { None } else { Some(pin_id.clone()) };
                                            crate::settings::update(cx, |st| {
                                                st.island_idle_account_id = next_pin.clone();
                                                st.dock_top_pill.island_idle_pin = if next_pin.is_some() {
                                                    IslandIdlePin::Usage
                                                } else {
                                                    IslandIdlePin::Auto
                                                };
                                            });
                                            notify_island_surfaces(cx);
                                        })
                                        .child(Icon::new(L::Pin).size(px(10.0)).text_color(if is_pinned { dot } else { muted }))
                                })
                                .child({
                                    let rm_id = acc.account_id.clone();
                                    div()
                                        .id(("ei-acc-rm", i)).tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                                        .w(px(18.0))
                                        .h(px(18.0))
                                        .rounded_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(chip_bg))
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            let _ = token_usage::remove_account_from_store(&rm_id);
                                            refresh_token_usage(cx);
                                        })
                                        .child(Icon::new(L::X).size(px(10.0)).text_color(muted))
                                }),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(muted)
                        .child(if acc.today_tokens == 0 && acc.session_count.is_some() {
                            "Local workspace detected · drop JSONL hook lines for token counts".to_string()
                        } else {
                            format!(
                                "5h {}  ·  7d {}  ·  In {}  ·  Out {}",
                                format_tokens(acc.window_5h_tokens),
                                format_tokens(acc.week_tokens),
                                format_tokens(acc.input_tokens),
                                format_tokens(acc.output_tokens),
                            )
                        }),
                )
                .when(acc.rate_limit_percent.is_some() || acc.rate_limit_7d_percent.is_some(), |col| {
                    col.child(
                        h_flex()
                            .gap(px(10.0))
                            .when_some(acc.rate_limit_percent, |h, rl| {
                                h.child(render_window_bar("5h", rl, format_reset_eta(acc.reset_5h_unix), fg, muted, dot))
                            })
                            .when_some(acc.rate_limit_7d_percent, |h, rl| {
                                h.child(render_window_bar("7d", rl, format_reset_eta(acc.reset_7d_unix), fg, muted, dot))
                            }),
                    )
                })
                .when(acc.daily_budget_tokens.is_some(), |col| {
                    col.child(
                        div()
                            .w_full()
                            .h(px(4.0))
                            .rounded_full()
                            .bg(Hsla { a: 0.16, ..fg })
                            .overflow_hidden()
                            .child(div().h_full().w(relative(pct)).rounded_full().bg(bar_col)),
                    )
                })
        }))
        .into_any_element()
}

fn gh_level_color(level: u8, dark: bool) -> Hsla {
    if dark {
        match level {
            1 => rgb(0x0E4429).into(),
            2 => rgb(0x006D32).into(),
            3 => rgb(0x26A641).into(),
            4 => rgb(0x39D353).into(),
            _ => rgba(0xFFFFFF12).into(),
        }
    } else {
        match level {
            1 => rgb(0x9BE9A8).into(),
            2 => rgb(0x40C463).into(),
            3 => rgb(0x30A14E).into(),
            4 => rgb(0x216E39).into(),
            _ => rgba(0x0F172A12).into(),
        }
    }
}

fn render_github_tab(fg: Hsla, muted: Hsla, chip_bg: Hsla, dark: bool, cx: &App) -> AnyElement {
    let st = cx.try_global::<IslandState>();
    let act = st.and_then(|s| s.github.clone());
    let err = st.and_then(|s| s.github_error.clone());
    let refreshing = st.is_some_and(|s| s.github_refreshing);
    let pinned_gh = cx
        .try_global::<crate::settings::Settings>()
        .is_some_and(|s| s.dock_top_pill.island_idle_pin == IslandIdlePin::GitHub);
    let green: Hsla = if dark { rgb(0x39D353).into() } else { rgb(0x216E39).into() };

    let Some(gh) = act else {
        return v_flex()
            .flex_1()
            .justify_center()
            .items_center()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(16.0))
            .bg(chip_bg)
            .child(Icon::new(L::GitCommitHorizontal).size(px(24.0)).text_color(green))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(if refreshing { "Syncing GitHub contributions…" } else { "Connect GitHub Activity" }),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(muted)
                    .child(err.unwrap_or_else(|| "Set your GitHub username in EasySpace Hub → Bar & Dock (no CLI needed).".into())),
            )
            .child(
                h_flex()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("ei-gh-open-settings").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                            .px(px(12.0))
                            .py(px(5.0))
                            .rounded_full()
                            .bg(chip_bg)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .cursor_pointer()
                            .active(|s| s.opacity(0.72))
                            .on_click(|_, _, cx| {
                                cx.stop_propagation();
                                cx.defer(super::actions::open_dock_settings_app);
                            })
                            .child("Set Username"),
                    )
                    .child(
                        div()
                            .id("ei-gh-sync-empty").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                            .px(px(12.0))
                            .py(px(5.0))
                            .rounded_full()
                            .bg(Hsla { a: 0.20, ..green })
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(green)
                            .cursor_pointer()
                            .active(|s| s.opacity(0.72))
                            .on_click(|_, _, cx| {
                                cx.stop_propagation();
                                refresh_github(true, cx);
                            })
                            .child(if refreshing { "Syncing…" } else { "Sync GitHub" }),
                    ),
            )
            .into_any_element();
    };
    let updated = i64::try_from(gh.updated_unix).ok().and_then(chrono::DateTime::from_timestamp_secs)
        .map(|time| time.with_timezone(&chrono::Local).format("%b %e, %H:%M").to_string());
    let stale = !gh.is_fresh(rf_win::toasts::now_unix().max(0) as u64);
    let status = match (err.as_deref(), updated) {
        (Some(_), Some(time)) => format!("Sync failed · last updated {time}"),
        (Some(_), None) => "Sync failed".into(),
        (None, Some(time)) if stale => format!("Cached · updated {time}"),
        (None, Some(time)) => format!("Updated {time}"),
        (None, None) => "Update time unavailable".into(),
    };

    // Pack chronological days into 12 columns × 7 rows for GitHub's iconic green grid.
    let cols = 12usize;
    let rows = 7usize;
    let pad = (cols * rows).saturating_sub(gh.days.len());
    let mut padded: Vec<(u8, u32)> = vec![(0, 0); pad];
    for d in &gh.days {
        padded.push((d.level, d.count));
    }

    v_flex()
        .flex_1()
        .child(div().text_xs().text_color(muted).child(status))
        .justify_between()
        .gap(px(10.0))
        // Header card: username, month commits, streak badge, Pin & Refresh
        .child(
            h_flex()
                .p(px(12.0))
                .rounded(px(16.0))
                .bg(chip_bg)
                .items_center()
                .justify_between()
                .child(
                    v_flex()
                        .gap(px(2.0))
                        .child(
                            h_flex()
                                .gap(px(6.0))
                                .items_center()
                                .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(green))
                                .child(div().text_size(px(11.0)).text_color(muted).child(format!("@{} · {}", gh.username, gh.month_label))),
                        )
                        .child(
                            h_flex()
                                .gap(px(8.0))
                                .items_end()
                                .child(div().text_lg().font_weight(FontWeight::BOLD).text_color(fg).child(format!("{} commits", gh.month_commits)))
                                .child(div().pb(px(2.0)).text_size(px(10.5)).text_color(green).child(format!("{}d streak", gh.streak_days))),
                        ),
                )
                .child(
                    h_flex()
                        .gap(px(5.0))
                        .items_center()
                        .child(
                            div()
                                .id("ei-gh-pin").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                                .w(px(24.0))
                                .h(px(24.0))
                                .rounded_full()
                                .bg(if pinned_gh { Hsla { a: 0.22, ..green } } else { chip_bg })
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .active(|s| s.opacity(0.72))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    crate::settings::update(cx, |st| {
                                        st.dock_top_pill.island_idle_pin = if pinned_gh {
                                            IslandIdlePin::Auto
                                        } else {
                                            IslandIdlePin::GitHub
                                        };
                                    });
                                    notify_island_surfaces(cx);
                                })
                                .child(Icon::new(L::Pin).size(px(11.5)).text_color(if pinned_gh { green } else { muted })),
                        )
                        .child(
                            div()
                                .id("ei-gh-refresh").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                                .px(px(10.0))
                                .py(px(4.5))
                                .rounded_full()
                                .bg(Hsla { a: 0.18, ..green })
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(green)
                                .cursor_pointer()
                                .active(|s| s.opacity(0.72))
                                .on_click(|_, _, cx| {
                                    cx.stop_propagation();
                                    refresh_github(true, cx);
                                })
                                .child(if refreshing { "Syncing…" } else { "Refresh" }),
                        ),
                ),
        )
        // Green 12×7 contribution heatmap box
        .child(
            v_flex()
                .p(px(12.0))
                .gap(px(8.0))
                .rounded(px(16.0))
                .bg(chip_bg)
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .children((0..cols).map(|c| {
                            v_flex()
                                .gap(px(4.0))
                                .children((0..rows).map(|r| {
                                    let idx = c * rows + r;
                                    let (lvl, _) = padded.get(idx).copied().unwrap_or((0, 0));
                                    div()
                                        .w(px(26.0))
                                        .h(px(13.0))
                                        .rounded(px(3.5))
                                        .bg(gh_level_color(lvl, dark))
                                }))
                        })),
                )
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(div().text_size(px(10.5)).text_color(muted).child(format!("Last 12 weeks · {} total this year", gh.total_year_commits)))
                        .child(
                            h_flex()
                                .gap(px(3.0))
                                .items_center()
                                .child(div().text_size(px(9.5)).text_color(muted).child("Less"))
                                .children([0u8, 1, 2, 3, 4].into_iter().map(|lvl| {
                                    div().w(px(8.0)).h(px(8.0)).rounded(px(2.0)).bg(gh_level_color(lvl, dark))
                                }))
                                .child(div().text_size(px(9.5)).text_color(muted).child("More")),
                        ),
                ),
        )
        .into_any_element()
}

fn run_alert_action(action: &AlertAction, mon: MonId, cx: &mut App) {
    match action {
        AlertAction::CopyOtp { code, .. } => {
            let _ = rf_win::sysstatus::clipboard::copy_text_to_clipboard(code);
            if let Some(alert) = cx.global_mut::<IslandState>().active_alert.as_mut() {
                alert.expires_at = Instant::now();
            }
            notify_island_surfaces(cx);
        }
        AlertAction::OpenFile(path) => {
            let path = path.clone();
            std::thread::spawn(move || {
                let _ = rf_win::sta::call(Duration::from_secs(10), move || rf_win::shell::open(&path));
            });
        }
        AlertAction::RevealFile(path) => {
            let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
        }
        AlertAction::OpenNotifications(app_id) => {
            dismiss(cx);
            super::notif_state::show_app(app_id.clone(), cx);
            super::panel::toggle_notifications_on(mon, cx);
        }
    }
}

fn render_alerts_tab(fg: Hsla, muted: Hsla, chip_bg: Hsla, cx: &App) -> AnyElement {
    let alerts: Vec<IslandAlertItem> = cx
        .try_global::<IslandState>()
        .map(|s| s.recent_alerts.iter().cloned().collect())
        .unwrap_or_default();

    let mon = cx.try_global::<IslandPanelHost>().map_or(MonId::HOME, |host| host.mon);
    v_flex()
        .id("ei-alerts-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .gap(px(6.0))
        .child(div().id("ei-notification-history").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY))).text_xs().cursor_pointer()
            .on_click(move |_, _, cx| {
                dismiss(cx);
                super::panel::toggle_notifications_on(mon, cx);
            }).child("Open notifications"))
        .when(!alerts.is_empty(), |v| {
            v.child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_size(px(11.0)).text_color(muted).child(format!("{} recent", alerts.len())))
                    .child(
                        div()
                            .id("ei-alerts-clear").tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                            .px(px(10.0))
                            .py(px(3.0))
                            .rounded_full()
                            .bg(chip_bg)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted)
                            .cursor_pointer()
                            .active(|s| s.opacity(0.72))
                            .on_click(|_, _, cx| {
                                if cx.has_global::<IslandState>() {
                                    let s = cx.global_mut::<IslandState>();
                                    s.recent_alerts.clear();
                                    s.active_alert = None;
                                    s.pending_notifications.clear();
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
                    .py(px(36.0))
                    .gap(px(6.0))
                    .child(Icon::new(L::Bell).size(px(24.0)).text_color(muted))
                    .child(div().text_xs().text_color(muted).child("No recent alerts or notifications")),
            )
        })
        .children(alerts.into_iter().map(|a| {
            let can_stage = matches!(a.source_app.as_str(), "Downloads" | "Screenshots");
            let detail = if a.detail.is_empty() { a.source_app } else { a.detail };
            let tint: Hsla = rgb(a.accent_hex).into();
            let action = a.action.clone();
            let has_action = action.is_some();
            let file = match &a.action {
                Some(AlertAction::OpenFile(path) | AlertAction::RevealFile(path)) if can_stage => Some(path.clone()),
                _ => None,
            };
            h_flex()
                .id(("ei-alert", a.id as usize))
                .p(px(9.0))
                .gap(px(9.0))
                .items_center()
                .rounded(px(13.0))
                .bg(chip_bg)
                .when(has_action, |d| d.cursor_pointer().tab_index(0)
                    .focus_visible(|s| s.border_1().border_color(rgb(SKY)))
                    .active(|s| s.opacity(0.76)))
                .on_click(move |_, _, cx| {
                    if let Some(ref act) = action { run_alert_action(act, mon, cx); }
                })
                .child(
                    div()
                        .w(px(28.0))
                        .h(px(28.0))
                        .rounded_full()
                        .bg(Hsla { a: 0.18, ..tint })
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(Icon::new(a.icon).size(px(13.5)).text_color(tint)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(1.0))
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().child(a.title))
                        .when(!detail.is_empty(), |col| {
                            col.child(div().text_size(px(11.0)).text_color(muted).truncate().child(detail))
                        }),
                )
                .when_some(file, |row, path| {
                    row.child(div().id(("ei-stage", a.id as usize)).tab_index(0).focus_visible(|s| s.border_1().border_color(rgb(SKY))).text_xs().cursor_pointer().child("Stage in EasyPocket")
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            let _ = super::drop_pocket::stage(std::slice::from_ref(&path), cx);
                            dismiss(cx);
                            if !super::drop_pocket::is_open_on(mon, cx) {
                                super::drop_pocket::toggle(mon, cx);
                            }
                        }))
                })
        }))
        .into_any_element()
}

#[cfg(test)]
mod timer_tests {
    use super::{Duration, Instant, QuickTimer, live_tick_deadline_ms};

    #[test]
    fn live_tick_sleeps_indefinitely_when_settled_or_disabled() {
        // Completely settled desktop with Island visible -> no timer scheduled (0 Hz idle).
        assert_eq!(live_tick_deadline_ms(true, false, false, false, None, None), None);
        // Disabled -> no timer even if internal flags set.
        assert_eq!(live_tick_deadline_ms(false, false, true, true, Some(500), Some(10_000)), None);
        // Spring morph or waveform active -> 60 FPS normal, 1 Hz Energy Saver.
        assert_eq!(live_tick_deadline_ms(true, false, true, false, Some(500), Some(10_000)), Some(16));
        assert_eq!(live_tick_deadline_ms(true, false, false, true, None, None), Some(16));
        assert_eq!(live_tick_deadline_ms(true, true, true, true, Some(500), None), Some(1000));
        // Running countdown schedules exact next second boundary, winning over minute calendar check.
        assert_eq!(live_tick_deadline_ms(true, false, false, false, Some(420), Some(30_000)), Some(420));
        // Calendar Up Next without active timers schedules next minute rollover only.
        assert_eq!(live_tick_deadline_ms(true, false, false, false, None, Some(42_000)), Some(42_000));
    }

    #[test]
    fn resume_preserves_duration_and_rejects_an_obsolete_completion() {
        let start = Instant::now();
        let mut timer = QuickTimer {
            total_secs: 60,
            remaining: Duration::from_secs(60),
            ..QuickTimer::default()
        };
        let first = timer.resume_at(start).unwrap();
        timer.pause_at(start + Duration::from_millis(37_250));
        assert_eq!(timer.remaining, Duration::from_millis(22_750));
        assert!(!timer.complete(first));

        let resumed_at = start + Duration::from_secs(90);
        let second = timer.resume_at(resumed_at).unwrap();
        assert_eq!(second - resumed_at, Duration::from_millis(22_750));
        assert_eq!(timer.total_secs, 60);
        assert!(!timer.complete(first));
        assert!(timer.complete(second));
        assert!(!timer.complete(second));
        assert!(timer.remaining.is_zero());
    }
}
