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

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;
use rf_win::island_model::{
    IslandForm, IslandSignals, IslandStyle, IslandTab, format_countdown_short, format_duration, format_tokens,
    resolve_presentation, waveform_bars,
};
use rf_win::system_osd_watch::{self, HardwareOsdState, SystemOsdEvent};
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
    CopyOtp(String),
    OpenFile(std::path::PathBuf),
    RevealFile(std::path::PathBuf),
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
    pub accent_hex: u32,
    pub is_notification: bool,
    pub is_critical: bool,
    pub expires_at: Instant,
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
    pub art: Option<(u64, Arc<RenderImage>)>,
    pub epoch: Instant,
    pub last_form: IslandForm,
    pub width_track: SpringTrack,
    pub height_track: SpringTrack,
    next_id: u64,
    _hw_watch: Option<Task<()>>,
    _usage_task: Option<Task<()>>,
    _alert_clear_task: Option<Task<()>>,
    _wave_task: Option<Task<()>>,
}

impl Global for IslandState {}

struct IslandPanelHost {
    handle: WindowHandle<IslandPanelView>,
    mon: MonId,
    hwnd: isize,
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
        quick_timer: QuickTimer::default(),
        stopwatch: StopwatchState::default(),
        usage: UsageSummary::default(),
        usage_refreshing: false,
        art: None,
        epoch: Instant::now(),
        last_form: IslandForm::Idle,
        width_track: SpringTrack::settled((idle.width / 320.0).clamp(0.0, 1.0)),
        height_track: SpringTrack::settled(((idle.height - 18.0) / 12.0).clamp(0.0, 1.0)),
        next_id: 1,
        _hw_watch: None,
        _usage_task: None,
        _alert_clear_task: None,
        _wave_task: None,
    });
    start_hardware_watcher(cx);
    start_live_tick(cx);
    refresh_token_usage(cx);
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

/// Notifies only EasyIsland's own right-island bar capsules and expanded panel (never every window in GPUI).
fn notify_island_surfaces(cx: &mut App) {
    for right in host::right_islands(cx) {
        right.update(cx, |_, cx| cx.notify());
    }
    if let Some(h) = cx.try_global::<IslandPanelHost>().map(|p| p.handle) {
        let _ = h.update(cx, |_, _, cx| cx.notify());
    }
}

/// Keeps the animated waveform, live timer countdown, and spring morph smooth only when active.
/// Sleeps completely via `power_lifecycle::resumed().await` while suspended (zero wakeups asleep)
/// and honors post-wake settle + Energy Saver throttling.
fn start_live_tick(cx: &mut App) {
    let task = cx.spawn(async move |cx| {
        loop {
            if rf_win::power_lifecycle::is_suspended() {
                rf_win::power_lifecycle::resumed().await;
                continue;
            }
            if let Some(wait) = rf_win::power_lifecycle::post_wake_remaining(rf_win::power_lifecycle::Wake::Bar.ms()) {
                cx.background_executor().timer(wait).await;
                continue;
            }
            let saver = rf_win::power_lifecycle::is_energy_saver();
            let tick_ms = if saver { 1000 } else { 85 };
            cx.background_executor().timer(Duration::from_millis(tick_ms)).await;
            if rf_win::power_lifecycle::is_suspended() {
                continue;
            }
            let needs_redraw = cx.update(|cx| {
                if !cx.has_global::<IslandState>() {
                    return false;
                }
                sync_artwork(cx);
                let anim_on = crate::settings::animations();
                let sig = current_signals(cx);
                let target_form = resolve_presentation(&sig).form;
                let now_ms = now_ms_since(cx.global::<IslandState>().epoch);
                let mut morphing = false;
                {
                    let st = cx.global_mut::<IslandState>();
                    if st.last_form != target_form {
                        let g = target_form.bar_geom();
                        let (resp, bounce) = target_form.spring_params();
                        st.width_track.retarget((g.width / 320.0).clamp(0.0, 1.0), resp, bounce, anim_on, now_ms);
                        st.height_track.retarget(((g.height - 18.0) / 12.0).clamp(0.0, 1.0), resp, bounce, anim_on, now_ms);
                        st.last_form = target_form;
                        morphing = true;
                    }
                    let (_, _, ws) = st.width_track.sample(now_ms);
                    let (_, _, hs) = st.height_track.sample(now_ms);
                    if !ws || !hs {
                        morphing = true;
                    }
                }
                let active_wave = anim_on && !saver && sig.media_playing;
                let active_timer = sig.has_active_timer;
                morphing || active_wave || active_timer
            });
            if needs_redraw {
                let _ = cx.update(notify_island_surfaces);
            }
        }
    });
    if cx.has_global::<IslandState>() {
        cx.global_mut::<IslandState>()._wave_task = Some(task);
    }
}

fn start_hardware_watcher(cx: &mut App) {
    let task = cx.spawn(async move |cx| {
        let mut hw = HardwareOsdState::default();
        let (c, n, s) = system_osd_watch::read_lock_keys();
        let _ = hw.observe_locks(c, n, s);
        if let Some(plugged) = system_osd_watch::read_charger_plugged() {
            let _ = hw.observe_charger(plugged);
        }
        let mut tick = 0u64;
        let dl_dir = rf_win::downloads_watch::downloads_dir();
        let mut seen_downloads = std::collections::HashSet::new();
        if let Some(ref d) = dl_dir {
            // Seed existing downloads on startup so old files do not trigger alerts.
            let _ = rf_win::downloads_watch::detect_new_downloads(d, &mut seen_downloads, Duration::from_secs(0));
        }
        loop {
            if rf_win::power_lifecycle::is_suspended() {
                rf_win::power_lifecycle::resumed().await;
                continue;
            }
            if let Some(wait) = rf_win::power_lifecycle::post_wake_remaining(rf_win::power_lifecycle::Wake::Volume.ms()) {
                cx.background_executor().timer(wait).await;
                continue;
            }
            let poll_ms = if rf_win::power_lifecycle::is_energy_saver() { 900 } else { 250 };
            cx.background_executor().timer(Duration::from_millis(poll_ms)).await;
            if rf_win::power_lifecycle::is_suspended() {
                continue;
            }
            tick = tick.wrapping_add(1);
            // Poll completed downloads off the UI thread, deferred well past wake (8s+, matching Smooth).
            if tick.is_multiple_of(12)
                && !rf_win::power_lifecycle::in_wake_window(rf_win::power_lifecycle::Wake::Tray.ms())
                && let Some(ref d) = dl_dir
            {
                let new_dls = rf_win::downloads_watch::detect_new_downloads(d, &mut seen_downloads, Duration::from_secs(120));
                if !new_dls.is_empty() {
                    let _ = cx.update(|cx| {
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
                    });
                }
            }
            let enabled = cx.update(|cx| {
                cx.try_global::<crate::settings::Settings>()
                    .is_none_or(|st| st.dock_top_pill.island_system_osds)
            });
            if !enabled {
                continue;
            }
            let (c, n, s) = system_osd_watch::read_lock_keys();
            let mut events = hw.observe_locks(c, n, s);
            let live_audio = cx.update(|cx| super::sysstate::audio(cx));
            if let Some(a) = live_audio
                && a.available
                && let Some(ev) = hw.observe_volume(rf_win::sysstatus::audio::percent(a.volume), a.muted)
            {
                events.push(ev);
            }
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
                            SystemOsdEvent::Volume(pct, muted) => push_alert_colored(
                                if muted { L::VolumeX } else { L::Volume2 },
                                if muted { "Muted".into() } else { format!("Volume {pct}%") },
                                String::new(),
                                Some(if muted { 0.0 } else { pct as f32 / 100.0 }),
                                if muted { CORAL } else { SKY },
                                false,
                                false,
                                cx,
                            ),
                            SystemOsdEvent::Brightness(pct) => push_alert_colored(
                                L::Sun,
                                format!("Brightness {pct}%"),
                                String::new(),
                                Some(pct as f32 / 100.0),
                                AMBER,
                                false,
                                false,
                                cx,
                            ),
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

/// Refreshes local AI token usage strictly off the UI thread (deferred past wake settle window).
pub fn refresh_token_usage(cx: &mut App) {
    if !cx.has_global::<IslandState>() {
        return;
    }
    cx.global_mut::<IslandState>().usage_refreshing = true;
    let task = cx.spawn(async move |cx| {
        if let Some(wait) = rf_win::power_lifecycle::post_wake_remaining(rf_win::power_lifecycle::Wake::Tray.ms()) {
            cx.background_executor().timer(wait).await;
        }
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
                notify_island_surfaces(cx);
            }
        });
    });
    cx.global_mut::<IslandState>()._usage_task = Some(task);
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
    if !cx.has_global::<IslandState>() {
        ensure_init(cx);
    }
    let dnd = cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_dnd);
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
        source_app,
        action,
        fraction,
        accent_hex,
        is_notification,
        is_critical,
        expires_at: Instant::now() + Duration::from_millis(hold_ms),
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

pub fn push_notification(app: &str, title: &str, body: &str, cx: &mut App) {
    if is_app_hushed(app) {
        return;
    }
    // Auto-detect on-device 2FA/OTP codes without ever persisting them to disk or silently
    // overwriting the user's active clipboard.
    if let Some(code) = rf_win::otp_codes::extract_otp_code(title, body) {
        let heading = format!("Code: {code}");
        let detail = if app.trim().is_empty() {
            "Verification code · click to copy".to_string()
        } else {
            format!("{app} · click to copy")
        };
        push_alert_full(L::Lock, heading, detail, app.to_string(), Some(AlertAction::CopyOtp(code)), None, EMERALD, true, true, cx);
        return;
    }
    let heading = if title.trim().is_empty() { app.to_string() } else { title.to_string() };
    let detail = if body.trim().is_empty() {
        app.to_string()
    } else if !app.trim().is_empty() && !title.trim().is_empty() {
        format!("{app} · {body}")
    } else {
        body.to_string()
    };
    push_alert_full(L::Bell, heading, detail, app.to_string(), None, None, SKY, true, false, cx);
}

fn hushed_apps() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static HUSHED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    HUSHED.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

#[allow(dead_code)]
pub fn hush_app(app: &str) {
    let key = app.trim().to_ascii_lowercase();
    if !key.is_empty() {
        hushed_apps().lock().unwrap_or_else(|e| e.into_inner()).insert(key);
    }
}

#[allow(dead_code)]
pub fn un_hush_app(app: &str) {
    let key = app.trim().to_ascii_lowercase();
    hushed_apps().lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
}

pub fn is_app_hushed(app: &str) -> bool {
    let key = app.trim().to_ascii_lowercase();
    !key.is_empty() && hushed_apps().lock().unwrap_or_else(|e| e.into_inner()).contains(&key)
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
            let _ = cx.update(notify_island_surfaces);
        }
        let _ = cx.update(|cx| {
            if cx.has_global::<IslandState>() {
                let s = cx.global_mut::<IslandState>();
                if s.quick_timer.running && s.quick_timer.ends_at == end_at {
                    s.quick_timer.running = false;
                    s.quick_timer.remaining_secs = 0;
                }
            }
            push_alert_colored(L::Clock, format!("{lbl} done"), String::new(), None, AMBER, true, true, cx);
            rf_win::sound::notify();
        });
    })
    .detach();
    notify_island_surfaces(cx);
}

pub fn quick_timer_toggle(cx: &mut App) {
    ensure_init(cx);
    let st = cx.global_mut::<IslandState>();
    if st.quick_timer.running {
        st.quick_timer.remaining_secs = st
            .quick_timer
            .ends_at
            .saturating_duration_since(Instant::now())
            .as_millis()
            .div_ceil(1000) as u64;
        st.quick_timer.running = false;
    } else if st.quick_timer.remaining_secs > 0 {
        let rem = st.quick_timer.remaining_secs;
        let lbl = st.quick_timer.label.clone();
        quick_timer_start(&lbl, rem.div_ceil(60).max(1), cx);
        return;
    }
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
    let sig = current_signals(cx);
    let res = resolve_presentation(&sig);
    let target_geom = res.form.bar_geom();
    let (bg, base_border, fg) = capsule_colors(dark, style);
    let st = cx.try_global::<IslandState>();

    // Sample interruptible velocity-preserving springs for liquid width/height morphing.
    let (cur_w, cur_h) = if let Some(s) = st {
        let now_ms = now_ms_since(s.epoch);
        let (wn, _, _) = s.width_track.sample(now_ms);
        let (hn, _, _) = s.height_track.sample(now_ms);
        ((wn * 320.0).clamp(64.0, 320.0), (18.0 + hn * 12.0).clamp(20.0, 28.0))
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
            _ => (SKY, base_border),
        },
    };
    let sem: Hsla = rgb(semantic_hex).into();

    let pill_content: AnyElement = match res.form {
        IslandForm::Idle => h_flex()
            .size_full()
            .justify_center()
            .items_center()
            .gap(px(5.0))
            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(rgba(0xFFFFFF38)))
            .child(div().w(px(22.0)).h(px(3.5)).rounded_full().bg(rgba(0xFFFFFF20)))
            .into_any_element(),

        IslandForm::Transient => {
            let (icon, title, detail, frac) = if let Some(a) = st.and_then(|s| s.active_alert.as_ref()) {
                (a.icon, a.title.clone(), a.detail.clone(), a.fraction)
            } else {
                (L::Bell, "Alert".into(), String::new(), None)
            };
            h_flex()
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
                })
                .into_any_element()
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
                let total = st.map_or(0, |s| s.usage.today_total);
                let top = st.and_then(|s| s.usage.top_provider).map_or("AI", |p| p.short_label());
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
                            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(sem))
                            .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(top)),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(sem)
                            .child(format_tokens(total)),
                    )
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
        .active(|s| s.opacity(0.78))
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
        .child(pill_content);

    if let Some(sec) = res.secondary {
        let (sec_icon, sec_hex) = match sec {
            IslandTab::Timer => (L::Clock, AMBER),
            IslandTab::Media => (L::Music, CORAL),
            IslandTab::Usage => (L::Sparkles, 0x10A37F),
            IslandTab::Alerts => (L::Bell, SKY),
        };
        h_flex()
            .gap(px(target_geom.split_gap))
            .items_center()
            .child(primary_pill)
            .child(
                div()
                    .id("easyisland-split-bubble")
                    .w(px(target_geom.bubble_size))
                    .h(px(target_geom.bubble_size))
                    .rounded_full()
                    .bg(bg)
                    .border_1()
                    .border_color(Hsla { a: 0.34, ..rgb(sec_hex).into() })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .active(|s| s.opacity(0.72))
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

fn panel_rect_for(mon: MonId, tab: IslandTab, cx: &App) -> Option<(Rect, f32, f32, f32)> {
    let (scale, work) = host::work_on(mon, cx)?;
    let (pw, ph, _) = IslandForm::expanded_panel_geom_for(tab);
    let w_px = (pw * scale).round() as i32;
    let h_px = (ph * scale).round() as i32;
    let x_px = work.left + (work.width() - w_px) / 2;
    let y_px = work.top + (8.0 * scale).round() as i32;
    Some((Rect::from_xywh(x_px, y_px, w_px.max(1), h_px.max(1)), scale, pw, ph))
}

fn resize_panel_for_tab(tab: IslandTab, cx: &mut App) {
    let Some((mon, hwnd)) = cx.try_global::<IslandPanelHost>().map(|h| (h.mon, h.hwnd)) else {
        return;
    };
    if hwnd == 0 {
        return;
    }
    if let Some((rect, _, _, _)) = panel_rect_for(mon, tab, cx) {
        host::on_message_loop(cx, move || {
            let _ = island::place(hwnd, rect);
        });
    }
}

pub fn toggle(mon: MonId, cx: &mut App) {
    ensure_init(cx);
    if is_open(cx) {
        dismiss(cx);
    } else {
        let sig = current_signals(cx);
        let tab = resolve_presentation(&IslandSignals { expanded: true, ..sig }).primary;
        open_tab(mon, tab, cx);
    }
}

pub fn open_tab(mon: MonId, tab: IslandTab, cx: &mut App) {
    ensure_init(cx);
    cx.global_mut::<IslandState>().active_tab = tab;
    if matches!(tab, IslandTab::Usage) {
        refresh_token_usage(cx);
    }
    if is_open(cx) {
        resize_panel_for_tab(tab, cx);
        cx.refresh_windows();
        return;
    }
    let Some((rect, scale, pw, ph)) = panel_rect_for(mon, tab, cx) else {
        return;
    };
    let dark = host::is_dark(cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(rect.left as f32 / scale), px(rect.top as f32 / scale)),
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
    cx.set_global(IslandPanelHost { handle, mon, hwnd });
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
        Self { hwnd, dark, popup, _watch: watch, _esc_watch: esc_watch }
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
        let anim_on = crate::settings::animations();
        let tab_accent: Hsla = match active_tab {
            IslandTab::Media => rgb(CORAL).into(),
            IslandTab::Timer => rgb(AMBER).into(),
            IslandTab::Usage => rgb(0x10A37F).into(),
            IslandTab::Alerts => rgb(SKY).into(),
        };

        let body: AnyElement = match active_tab {
            IslandTab::Media => render_media_tab(fg, muted, chip_bg, cx),
            IslandTab::Timer => render_timer_tab(fg, muted, chip_bg, cx),
            IslandTab::Usage => render_usage_tab(fg, muted, chip_bg, cx),
            IslandTab::Alerts => render_alerts_tab(fg, muted, chip_bg, cx),
        };

        let content = v_flex()
            .flex_1()
            .min_h_0()
            .child(body);
        let animated_body = if anim_on {
            content
                .with_animation(
                    ("ei-body", active_tab as usize),
                    Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
                    |el, t| el.relative().top(px((1.0 - t) * 5.0)).opacity(0.25 + 0.75 * t),
                )
                .into_any_element()
        } else {
            content.into_any_element()
        };

        v_flex()
            .id("easyisland-expanded")
            .size_full()
            .p(px(16.0))
            .gap(px(12.0))
            .rounded(px(radius))
            .overflow_hidden()
            .bg(bg)
            .border_1()
            .border_color(if pure_black { Hsla { a: 0.24, ..tab_accent } } else { border })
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
                                    IslandTab::Alerts => L::Bell,
                                };
                                let sel_bg: Hsla = match tab {
                                    IslandTab::Media => rgb(CORAL).into(),
                                    IslandTab::Timer => rgb(AMBER).into(),
                                    IslandTab::Usage => rgb(0x10A37F).into(),
                                    IslandTab::Alerts => rgb(SKY).into(),
                                };
                                h_flex()
                                    .id(("ei-tab", tab as usize))
                                    .px(px(10.0))
                                    .py(px(4.5))
                                    .gap(px(4.5))
                                    .items_center()
                                    .rounded_full()
                                    .bg(if selected { sel_bg } else { transparent_black().into() })
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if selected { gpui_kit::white() } else { muted })
                                    .cursor_pointer()
                                    .active(|s| s.opacity(0.75))
                                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                        cx.stop_propagation();
                                        if cx.has_global::<IslandState>() {
                                            cx.global_mut::<IslandState>().active_tab = tab;
                                        }
                                        if matches!(tab, IslandTab::Usage) {
                                            refresh_token_usage(cx);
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
                            .w(px(26.0))
                            .h(px(26.0))
                            .rounded_full()
                            .bg(chip_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.85))
                            .active(|s| s.opacity(0.65))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                                cx.defer(dismiss);
                            })
                            .child(Icon::new(L::X).size(px(12.5)).text_color(muted)),
                    ),
            )
            .child(animated_body)
    }
}

fn render_media_tab(fg: Hsla, muted: Hsla, chip_bg: Hsla, cx: &App) -> AnyElement {
    let media_snap = cx.try_global::<super::sysstate::SysState>().and_then(|s| s.media.as_ref());
    let Some(s) = media_snap.and_then(|m| m.session.as_ref()).filter(|s| !s.title.trim().is_empty()) else {
        return v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .child(Icon::new(L::Music).size(px(26.0)).text_color(muted))
            .child(div().text_xs().text_color(muted).child("Nothing playing"))
            .into_any_element();
    };
    let playing = s.playing;
    let title = s.title.clone();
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
        .gap(px(12.0))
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
                                .id("ei-media-prev")
                                .w(px(34.0))
                                .h(px(34.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .active(|s| s.opacity(0.60))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| super::sysstate::media_transport(Transport::Previous, cx))
                                .child(Icon::new(L::SkipBack).size(px(20.0)).text_color(fg)),
                        )
                        .child(
                            div()
                                .id("ei-media-play")
                                .w(px(40.0))
                                .h(px(40.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .active(|s| s.opacity(0.60))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| super::sysstate::media_transport(Transport::PlayPause, cx))
                                .child(Icon::new(if playing { L::Pause } else { L::Play }).size(px(24.0)).text_color(fg)),
                        )
                        .child(
                            div()
                                .id("ei-media-next")
                                .w(px(34.0))
                                .h(px(34.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .active(|s| s.opacity(0.60))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| super::sysstate::media_transport(Transport::Next, cx))
                                .child(Icon::new(L::SkipForward).size(px(20.0)).text_color(fg)),
                        ),
                )
                .child(
                    div()
                        .id("ei-media-output")
                        .w(px(30.0))
                        .h(px(30.0))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(chip_bg))
                        .active(|s| s.opacity(0.65))
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            super::audio_panel::toggle(mon, cx);
                        })
                        .child(Icon::new(L::Volume2).size(px(15.0)).text_color(muted)),
                ),
        )
        .into_any_element()
}

fn render_timer_tab(fg: Hsla, muted: Hsla, chip_bg: Hsla, cx: &App) -> AnyElement {
    let (focus_rem, _focus_tot, focus_run) = super::cal_view::focus_state();
    let qt = cx.try_global::<IslandState>().map(|s| s.quick_timer.clone()).unwrap_or_default();
    let qt_rem = if qt.running {
        qt.ends_at.saturating_duration_since(Instant::now()).as_millis().div_ceil(1000) as u64
    } else {
        qt.remaining_secs
    };
    let sw_secs = cx.try_global::<IslandState>().map_or(0, |s| s.stopwatch.elapsed_secs());
    let sw_run = cx.try_global::<IslandState>().is_some_and(|s| s.stopwatch.running);
    let amber: Hsla = rgb(AMBER).into();
    let amber_circle: Hsla = rgba(AMBER_BG).into();

    // Primary hero readout prioritizes whichever timer is live.
    let (hero_label, hero_secs, hero_running, is_qt): (String, u64, bool, bool) = if qt.running {
        (qt.label.clone(), qt_rem, true, true)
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
                                .id("ei-timer-hero-toggle")
                                .w(px(48.0))
                                .h(px(48.0))
                                .rounded_full()
                                .bg(amber_circle)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .active(|s| s.opacity(0.72))
                                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                    if is_qt {
                                        quick_timer_toggle(cx);
                                    } else if sw_run {
                                        stopwatch_toggle(cx);
                                    } else {
                                        super::cal_view::focus_toggle(cx);
                                        cx.refresh_windows();
                                    }
                                })
                                .child(Icon::new(if hero_running { L::Pause } else { L::Play }).size(px(20.0)).text_color(amber)),
                        )
                        .child(
                            div()
                                .id("ei-timer-hero-reset")
                                .w(px(48.0))
                                .h(px(48.0))
                                .rounded_full()
                                .bg(chip_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .active(|s| s.opacity(0.72))
                                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                    if is_qt {
                                        quick_timer_reset(cx);
                                    } else if sw_run {
                                        stopwatch_reset(cx);
                                    } else {
                                        super::cal_view::focus_reset();
                                        cx.refresh_windows();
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
                        .id(("ei-qt", m as usize))
                        .px(px(11.0))
                        .py(px(5.0))
                        .rounded_full()
                        .bg(chip_bg)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .cursor_pointer()
                        .active(|s| s.opacity(0.72))
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| quick_timer_start(&format!("{m}m"), m, cx))
                        .child(format!("{m}m"))
                }))
                .child(
                    h_flex()
                        .id("ei-sw-pill")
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
                        .on_mouse_down(MouseButton::Left, |_, _, cx| stopwatch_toggle(cx))
                        .child(Icon::new(L::Clock).size(px(11.0)))
                        .child(format_duration(sw_secs)),
                ),
        )
        .into_any_element()
}

fn render_usage_tab(fg: Hsla, muted: Hsla, chip_bg: Hsla, cx: &App) -> AnyElement {
    let sum = cx.try_global::<IslandState>().map(|s| s.usage.clone()).unwrap_or_default();
    let refreshing = cx.try_global::<IslandState>().is_some_and(|s| s.usage_refreshing);
    let emerald: Hsla = rgb(0x10A37F).into();

    v_flex()
        .id("ei-usage-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .gap(px(8.0))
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
                        .child(div().text_size(px(11.0)).text_color(muted).child(format!("Today · {} active apps", sum.active_app_count)))
                        .child(
                            h_flex()
                                .gap(px(8.0))
                                .items_end()
                                .child(div().text_lg().font_weight(FontWeight::BOLD).text_color(fg).child(format!("{} tok", format_tokens(sum.today_total))))
                                .child(div().pb(px(2.0)).text_xs().text_color(muted).child(format!("{} / 7d", format_tokens(sum.week_total)))),
                        ),
                )
                .child(
                    h_flex()
                        .gap(px(6.0))
                        .items_center()
                        .when_some(sum.codex_rate_limit_percent, |h, rl| {
                            let rl_col: Hsla = if rl > 85.0 { rgb(CORAL).into() } else if rl > 65.0 { rgb(AMBER).into() } else { emerald };
                            h.child(
                                div()
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded_full()
                                    .bg(Hsla { a: 0.16, ..rl_col })
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rl_col)
                                    .child(format!("{rl:.0}% limit")),
                            )
                        })
                        .child(
                            div()
                                .id("ei-usage-add")
                                .px(px(9.0))
                                .py(px(4.0))
                                .rounded_full()
                                .bg(chip_bg)
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .cursor_pointer()
                                .active(|s| s.opacity(0.72))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                    let _ = token_usage::add_account_to_store(ProviderKind::ClaudeCode, "Work", Some(100_000));
                                    refresh_token_usage(cx);
                                })
                                .child("+ Account"),
                        )
                        .child(
                            div()
                                .id("ei-usage-refresh")
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded_full()
                                .bg(Hsla { a: 0.18, ..emerald })
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(emerald)
                                .cursor_pointer()
                                .active(|s| s.opacity(0.72))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| refresh_token_usage(cx))
                                .child(if refreshing { "Syncing…" } else { "Refresh" }),
                        ),
                ),
        )
        .when(sum.accounts.is_empty(), |v| {
            v.child(
                div()
                    .p(px(14.0))
                    .rounded(px(14.0))
                    .bg(chip_bg)
                    .text_xs()
                    .text_color(muted)
                    .child("Auto-detects Claude Code, Codex CLI, Gemini CLI logs and %LOCALAPPDATA%\\EasySpace\\token_usage_hook.jsonl for multi-account tracking."),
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
                                .gap(px(6.0))
                                .items_center()
                                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format_tokens(acc.today_tokens)))
                                .child({
                                    let rm_id = acc.account_id.clone();
                                    div()
                                        .id(("ei-acc-rm", i))
                                        .w(px(18.0))
                                        .h(px(18.0))
                                        .rounded_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(chip_bg))
                                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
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
                        .child(format!(
                            "In {}  ·  Out {}  ·  Cache {}",
                            format_tokens(acc.input_tokens),
                            format_tokens(acc.output_tokens),
                            format_tokens(acc.cache_tokens),
                        )),
                )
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

fn render_alerts_tab(fg: Hsla, muted: Hsla, chip_bg: Hsla, cx: &App) -> AnyElement {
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
                    .justify_between()
                    .items_center()
                    .child(div().text_size(px(11.0)).text_color(muted).child(format!("{} recent", alerts.len())))
                    .child(
                        div()
                            .id("ei-alerts-clear")
                            .px(px(10.0))
                            .py(px(3.0))
                            .rounded_full()
                            .bg(chip_bg)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted)
                            .cursor_pointer()
                            .active(|s| s.opacity(0.72))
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
                    .py(px(36.0))
                    .gap(px(6.0))
                    .child(Icon::new(L::Bell).size(px(24.0)).text_color(muted))
                    .child(div().text_xs().text_color(muted).child("No recent alerts or notifications")),
            )
        })
        .children(alerts.into_iter().map(|a| {
            let tint: Hsla = rgb(a.accent_hex).into();
            let action = a.action.clone();
            let app_for_hush = a.source_app.clone();
            let has_action = action.is_some();
            let is_otp = matches!(a.action, Some(AlertAction::CopyOtp(_)));
            h_flex()
                .id(("ei-alert", a.id as usize))
                .p(px(9.0))
                .gap(px(9.0))
                .items_center()
                .rounded(px(13.0))
                .bg(chip_bg)
                .when(has_action, |d| d.cursor_pointer().active(|s| s.opacity(0.76)))
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    if let Some(ref act) = action {
                        match act {
                            AlertAction::CopyOtp(code) => {
                                let _ = rf_win::sysstatus::clipboard::copy_text_to_clipboard(code);
                            }
                            AlertAction::OpenFile(path) => {
                                let p = path.clone();
                                std::thread::spawn(move || {
                                    let _ = rf_win::sta::call(Duration::from_secs(10), move || rf_win::shell::open(&p));
                                });
                            }
                            AlertAction::RevealFile(path) => {
                                let p = path.clone();
                                std::thread::spawn(move || {
                                    let _ = std::process::Command::new("explorer")
                                        .arg(format!("/select,{}", p.display()))
                                        .spawn();
                                });
                            }
                        }
                    }
                })
                .when(!app_for_hush.is_empty(), |d| {
                    let hush_name = app_for_hush.clone();
                    d.on_mouse_down(MouseButton::Right, move |_, _, cx| {
                        cx.stop_propagation();
                        hush_app(&hush_name);
                        if cx.has_global::<IslandState>() {
                            let s = cx.global_mut::<IslandState>();
                            s.recent_alerts.retain(|x| !x.source_app.eq_ignore_ascii_case(&hush_name));
                            cx.refresh_windows();
                        }
                    })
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
                        .when(!a.detail.is_empty(), |col| {
                            col.child(div().text_size(px(11.0)).text_color(muted).truncate().child(a.detail))
                        }),
                )
                .when(is_otp, |h| {
                    h.child(
                        div()
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded_full()
                            .bg(Hsla { a: 0.22, ..tint })
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tint)
                            .flex_shrink_0()
                            .child("Copy"),
                    )
                })
        }))
        .into_any_element()
}
