//! The two things of the system the right island shows ALL the time, so they run for as long as the dock does: the sound (volume
//! level and mute) and the network (Ethernet, Wi-Fi bars, not connected). Both come from `rf_win::sysstatus`, which calls back from
//! its own threads when Windows says something changed; here that is handed to the app's thread through a channel and kept in a
//! global that the island's symbols and the control centre read. Nothing is polled.
//!
//! Everything else the control centre shows (media, Bluetooth, battery, brightness) runs only while the panel is open and lives in
//! its view.

use futures::{FutureExt, StreamExt};
use gpui_kit::assets::IconName as L;
use gpui_kit::*;
use rf_win::sysstatus::Subscription;
use rf_win::sysstatus::audio::{self, AudioSnapshot};
use rf_win::sysstatus::inuse::InUse;
use rf_win::sysstatus::media::{self, MediaSnapshot};
use rf_win::sysstatus::network::{self, NetworkSnapshot};

use super::cc_model;
use super::right::RightIsland;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BarStatsSummary {
    pub cpu_pct: u8,
    pub ram_pct: u8,
    pub gpu_pct: u8,
    pub disk_pct: u8,
    pub net_up_bps: u64,
    pub net_down_bps: u64,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub fps: Option<u32>,
    pub temp_c: Option<f32>,
    pub power_w: Option<f32>,
    pub uptime_secs: u64,
}

impl BarStatsSummary {
    /// What the bar draws of these numbers, as coarse as it draws them: two readings with the same value look the same.
    fn shown(self) -> impl PartialEq {
        let bar = |bps: u64, full: f32| (((bps as f32) / full).sqrt().clamp(0.08, 1.0) * 32.0).round() as u8;
        (
            (self.cpu_pct, self.ram_pct, self.gpu_pct, self.disk_pct, self.fps),
            (bar(self.net_up_bps, 512.0 * 1024.0), bar(self.net_down_bps, 2.0 * 1024.0 * 1024.0)),
            self.disk_read_bps + self.disk_write_bps > 2 * 1024 * 1024,
            (self.temp_c.map(|t| t.round() as i32), self.power_w.map(|w| w.abs().round() as i32)),
            self.uptime_secs / 60,
        )
    }
}

pub struct SysState {
    pub audio: Option<AudioSnapshot>,
    pub network: Option<NetworkSnapshot>,
    /// The battery as last read (issue 149: the dock had no battery symbol, and Windows' own is not shown while it runs).
    pub battery: rf_win::sysstatus::power::BatterySnapshot,
    pub power_mode: Option<rf_win::sysstatus::toggles::PowerMode>,
    pub energy_saver: bool,
    pub media: Option<MediaSnapshot>,
    pub stats: Option<BarStatsSummary>,
    pub inuse: InUse,
    _media: Option<media::Media>,
    _subs: Vec<Subscription>,
}

impl Global for SysState {}

enum Event {
    Audio(AudioSnapshot),
    Network(NetworkSnapshot),
    Power(rf_win::sysstatus::power::BatterySnapshot),
    Media(Option<MediaSnapshot>),
    InUse(InUse),
}

/// Starts following the sound, network, and battery. Called once, when the dock's islands exist.
pub fn start(right: Entity<RightIsland>, cx: &mut App) {
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<Event>();
    let to_audio = tx.clone();
    let a = audio::subscribe(move |s| {
        let _ = to_audio.unbounded_send(Event::Audio(s.clone()));
    });
    let to_net = tx.clone();
    let n = network::subscribe(move |s| {
        let _ = to_net.unbounded_send(Event::Network(s.clone()));
    });
    let to_media = tx.clone();
    let m = media::subscribe(move |s| {
        let _ = to_media.unbounded_send(Event::Media(Some(s.clone())));
    });
    let to_inuse = tx.clone();
    let iu_watch = rf_win::sysstatus::inuse::subscribe(move |iu| {
        let _ = to_inuse.unbounded_send(Event::InUse(iu));
    });
    let battery = rf_win::sysstatus::power::read();
    let pwr = rf_win::sysstatus::toggles::power_status();
    let laptop = battery.present;
    let mut subs = vec![a, n];
    if laptop {
        let to_power = tx.clone();
        subs.push(rf_win::sysstatus::power::subscribe(move |b| {
            let _ = to_power.unbounded_send(Event::Power(b));
        }));
    }
    cx.set_global(SysState {
        audio: audio::snapshot(),
        network: network::snapshot(),
        battery,
        power_mode: pwr.mode,
        energy_saver: pwr.energy_saver,
        media: None,
        stats: None,
        inuse: InUse::default(),
        _media: Some(m),
        _subs: subs,
    });
    // Keep the ConsentStore registry watcher alive for the life of SysState without any polling.
    std::mem::forget(iu_watch);
    // Wake the telemetry loop whenever Settings changes (so disabling stats puts it cleanly asleep).
    let (stats_tx, mut stats_rx) = futures::channel::mpsc::unbounded::<()>();
    cx.observe_global::<crate::settings::Settings>(move |_| {
        let _ = stats_tx.unbounded_send(());
    })
    .detach();
    // Battery/tier-aware EasyBar telemetry + power mode sampler (no process/FPS/inuse polling on idle).
    cx.spawn(async move |cx| {
        let mut sampler: Option<rf_win::dock::sysmon::Sampler> = None;
        loop {
            while stats_rx.try_recv().is_ok() {}
            if rf_win::power_lifecycle::is_suspended() || rf_win::power_lifecycle::in_wake_window(rf_win::power_lifecycle::Wake::Status.ms()) {
                rf_win::power_lifecycle::resumed().await;
                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                continue;
            }
            let (mask_opt, want_power) = cx.update(|cx| {
                let s = cx.try_global::<crate::settings::Settings>();
                let bar = s.is_some_and(|st| st.dock_layout_mode == crate::settings::DockLayoutMode::EdgeAndTopPill && st.dock_top_pill.menu_bar_mode);
                let mask = if bar {
                    s.and_then(|st| {
                        let tp = st.dock_top_pill;
                        let ws = tp.bar_show_stats_cpu
                            || tp.bar_show_stats_mem
                            || tp.bar_show_stats_sensors
                            || tp.bar_show_stats_battery
                            || tp.bar_show_stats_numbers
                            || tp.bar_show_clock_details;
                        ws.then(|| rf_win::dock::sysmon::SampleMask {
                            want_dgpu: crate::dock::sysmon_panel::is_shown(cx),
                            procs: false,
                            net_disk_pdh: tp.bar_show_stats_mem || tp.bar_show_stats_cpu,
                            gpu_vram: tp.bar_show_stats_cpu,
                            disk_space: tp.bar_show_stats_mem,
                            thermals: tp.bar_show_stats_sensors,
                            battery_detail: tp.bar_show_stats_battery,
                            nvme_temp: false,
                            ext_sensors: tp.bar_show_stats_sensors,
                            fps: false,
                        })
                    })
                } else {
                    None
                };
                let wp = bar && s.is_some_and(|st| st.dock_top_pill.bar_show_power_cycler);
                (mask, wp)
            });
            if mask_opt.is_some() || want_power {
                let mut smp_in = sampler.take();
                let (next_stats, next_pwr, smp_out) = cx
                    .background_executor()
                    .spawn(async move {
                        let st = if let Some(mask) = mask_opt {
                            let smp = smp_in.get_or_insert_with(rf_win::dock::sysmon::Sampler::new);
                            let snap = smp.sample_masked(mask);
                            Some(BarStatsSummary {
                                cpu_pct: snap.cpu_pct,
                                ram_pct: snap.ram_pct,
                                gpu_pct: snap.gpu_util_pct.unwrap_or_default(),
                                disk_pct: snap.disk_pct,
                                net_up_bps: snap.net_up_bps,
                                net_down_bps: snap.net_down_bps,
                                disk_read_bps: snap.disk_read_bps,
                                disk_write_bps: snap.disk_write_bps,
                                fps: None,
                                temp_c: snap.cpu_temp_c,
                                power_w: Some(snap.battery.power_w),
                                uptime_secs: snap.uptime_secs,
                            })
                        } else {
                            smp_in = None;
                            None
                        };
                        let pw = want_power.then(rf_win::sysstatus::toggles::power_status);
                        (st, pw, smp_in)
                    })
                    .await;
                sampler = smp_out;
                let _ = cx.update(|cx| {
                    let pending_pw = rf_win::sysstatus::toggles::is_power_pending();
                    let changed = cx.try_global::<SysState>().is_some_and(|s| {
                        s.stats.map(BarStatsSummary::shown) != next_stats.map(BarStatsSummary::shown)
                            || (!pending_pw && next_pwr.is_some_and(|pw| s.power_mode != pw.mode || s.energy_saver != pw.energy_saver))
                    });
                    if changed {
                        cx.update_global::<SysState, _>(|s, _| {
                            s.stats = next_stats;
                            if !pending_pw && let Some(pw) = next_pwr {
                                s.power_mode = pw.mode;
                                s.energy_saver = pw.energy_saver;
                            }
                        });
                    }
                });
            } else {
                sampler = None;
            }
            let wait = if mask_opt.is_none() && !want_power {
                sampler = None;
                let _ = cx.update(|cx| {
                    if cx.try_global::<SysState>().is_some_and(|s| s.stats.is_some()) {
                        cx.update_global::<SysState, _>(|s, _| s.stats = None);
                    }
                });
                if stats_rx.next().await.is_none() {
                    break;
                }
                continue;
            } else {
                rf_win::power_lifecycle::tier_duration(
                    std::time::Duration::from_secs(2),
                    std::time::Duration::from_secs(4),
                    std::time::Duration::from_secs(6),
                )
            };
            let timer_fut = cx.background_executor().timer(wait).fuse();
            futures::pin_mut!(timer_fut);
            futures::select! {
                ev = stats_rx.next().fuse() => {
                    if ev.is_none() {
                        break;
                    }
                }
                _ = timer_fut => {}
            }
        }
    })
    .detach();
    // fallback poll every 30 s in case firmware delays updating BatteryFlag without another power event
    if laptop {
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(30)).await;
                if rf_win::power_lifecycle::is_suspended() {
                    rf_win::power_lifecycle::resumed().await;
                    continue;
                }
                let now = cx.background_executor().spawn(async { rf_win::sysstatus::power::read() }).await;
                let _ = cx.update(|cx| {
                    let before = cx.try_global::<SysState>().map(|s| s.battery);
                    if before != Some(now) {
                        // Updating SysState automatically notifies RightIsland via observe_global (no duplicate notify).
                        cx.update_global::<SysState, _>(|s, _| s.battery = now);
                    }
                });
            }
        })
        .detach();
    }
    let _ = right;
    if laptop {
        follow_power_source(cx);
    }
    cx.spawn(async move |cx| {
        while let Some(ev) = rx.next().await {
            let _ = cx.update(|cx| {
                if matches!(&ev, Event::Power(b) if cx.try_global::<SysState>().is_some_and(|s| s.battery == *b)) {
                    return;
                }
                if matches!(&ev, Event::InUse(iu) if cx.try_global::<SysState>().is_some_and(|s| s.inuse == *iu)) {
                    return;
                }
                // Updating the global notifies all observers (RightIsland + Control Centre) in a single pass.
                cx.update_global::<SysState, _>(|s, _| match ev {
                    Event::Audio(a) => s.audio = Some(a),
                    Event::Network(n) => s.network = Some(n),
                    Event::Power(b) => s.battery = b,
                    Event::Media(m) => s.media = m,
                    Event::InUse(iu) => s.inuse = iu,
                });
            });
        }
    })
    .detach();
}

use rf_win::sysstatus::toggles::PowerMode;

/// 11.2: what to ask Windows for when the PC is now `on_ac` and `was` (`None`: the first look). `kept` is the mode that was on
/// before the switch to efficiency: it comes back with mains, and nothing is touched that was not changed here.
fn profile_step(on_ac: bool, was: Option<bool>, now: Option<PowerMode>, kept: &mut Option<PowerMode>) -> Option<PowerMode> {
    if was == Some(on_ac) {
        return None;
    }
    if on_ac {
        return kept.take();
    }
    if now.is_none() || now == Some(PowerMode::Efficiency) {
        return None;
    }
    *kept = now;
    Some(PowerMode::Efficiency)
}

/// The automatic battery profile: looks when the battery's state or the settings change.
fn follow_power_source(cx: &mut App) {
    let state = std::rc::Rc::new(std::cell::RefCell::new((None::<bool>, None::<PowerMode>)));
    let step = move |cx: &mut App| {
        let wanted = cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_auto_battery);
        let Some(battery) = cx.try_global::<SysState>().map(|s| s.battery) else { return };
        let mut st = state.borrow_mut();
        if !wanted || !battery.present {
            *st = (None, None);
            return;
        }
        let was = st.0.replace(battery.on_ac);
        if was == Some(battery.on_ac) {
            return;
        }
        let (on_ac, mut kept) = (battery.on_ac, st.1);
        let now = rf_win::sysstatus::toggles::power_mode();
        let ask = profile_step(on_ac, was, now, &mut kept);
        st.1 = kept;
        if let Some(mode) = ask {
            cx.background_executor().spawn(async move { rf_win::sysstatus::toggles::set_power_mode(mode) }).detach();
        }
    };
    let step = std::rc::Rc::new(step);
    let again = step.clone();
    cx.observe_global::<SysState>(move |cx| step(cx)).detach();
    cx.observe_global::<crate::settings::Settings>(move |cx| again(cx)).detach();
}

pub fn media_transport(t: media::Transport, cx: &App) {
    if let Some(m) = cx.try_global::<SysState>().and_then(|s| s._media.as_ref()) {
        m.transport(t);
    }
}

pub fn media_pick_source(id: &str, cx: &App) {
    if let Some(m) = cx.try_global::<SysState>().and_then(|s| s._media.as_ref()) {
        m.pick_source(id);
    }
}

pub fn media_seek(position_ms: u64, cx: &App) {
    if let Some(m) = cx.try_global::<SysState>().and_then(|s| s._media.as_ref()) {
        m.seek_ms(position_ms);
    }
}

pub fn media_shuffle(on: bool, cx: &App) {
    if let Some(m) = cx.try_global::<SysState>().and_then(|s| s._media.as_ref()) {
        m.set_shuffle(on);
    }
}

pub fn media_repeat(mode: media::RepeatMode, cx: &App) {
    if let Some(m) = cx.try_global::<SysState>().and_then(|s| s._media.as_ref()) {
        m.set_repeat(mode);
    }
}

pub fn media_next_source(cx: &App) {
    if let Some(m) = cx.try_global::<SysState>().and_then(|s| s._media.as_ref()) {
        m.next_source();
    }
}

pub fn audio(cx: &App) -> Option<AudioSnapshot> {
    cx.try_global::<SysState>().and_then(|s| s.audio.clone())
}

pub fn network(cx: &App) -> Option<NetworkSnapshot> {
    cx.try_global::<SysState>().and_then(|s| s.network.clone())
}

/// The right island's network symbol: what the machine is connected through (before the first reading, the full Wi-Fi symbol).
pub fn network_icon(cx: &App) -> L {
    network(cx).map_or(L::Wifi, |n| cc_model::network_icon(network::glyph(&n)))
}

/// Whether the machine has a battery (the right island shows the battery button only then).
pub fn has_battery(cx: &App) -> bool {
    cx.try_global::<SysState>().is_some_and(|s| s.battery.present)
}

/// The battery button's symbol: the level in steps, charging, low.
#[allow(dead_code)]
pub fn battery_icon(cx: &App) -> L {
    cx.try_global::<SysState>().map_or(L::Battery, |s| cc_model::battery_icon(&s.battery))
}

/// The battery button's tooltip: the level and what it is doing, and the time left when Windows says.
pub fn battery_tip(cx: &App) -> String {
    let Some(b) = cx.try_global::<SysState>().map(|s| s.battery) else { return crate::t!("Pil").to_string() };
    let t = cc_model::battery_text(&b, cc_model::Words::current());
    match b.minutes_left.filter(|_| !b.on_ac && !b.charging) {
        Some(m) => format!("{} · {}", t.subtitle, crate::t!("{h} sa {m} dk kaldı").replace("{h}", &(m / 60).to_string()).replace("{m}", &(m % 60).to_string())),
        None => t.subtitle.to_string(),
    }
}

/// The right island's volume symbol: the level in steps, muted, or no sound device (before the first reading, two waves).
pub fn volume_icon(cx: &App) -> L {
    audio(cx).map_or(L::Volume2, |a| cc_model::volume_icon(audio::glyph(&a)))
}

pub fn power_mode(cx: &App) -> (rf_win::sysstatus::toggles::PowerMode, bool) {
    cx.try_global::<SysState>()
        .map(|s| (s.power_mode.unwrap_or(rf_win::sysstatus::toggles::PowerMode::Balanced), s.energy_saver))
        .unwrap_or((rf_win::sysstatus::toggles::PowerMode::Balanced, false))
}

/// 1-click 3-way switch (Balanced -> Best Performance -> Best Power Efficiency) for the EasyBar Power button
/// (non-blocking UI + verified background write).
pub fn toggle_power_mode(cx: &mut App) {
    let cur = cx
        .try_global::<SysState>()
        .and_then(|s| s.power_mode)
        .unwrap_or(rf_win::sysstatus::toggles::PowerMode::Balanced);
    let next = rf_win::sysstatus::toggles::next_mode(cur);
    if cx.try_global::<SysState>().is_some() {
        cx.update_global::<SysState, _>(|s, _| s.power_mode = Some(next));
    }
    let label = match next {
        rf_win::sysstatus::toggles::PowerMode::Performance => "Best Performance",
        rf_win::sysstatus::toggles::PowerMode::Balanced => "Balanced",
        rf_win::sysstatus::toggles::PowerMode::Efficiency => "Best Power Efficiency",
    };
    super::osd::show(super::osd::OsdKind::PowerMode(label));
    cx.refresh_windows();
    cx.spawn(async move |cx| {
        let verified = cx
            .background_executor()
            .spawn(async move {
                let _ = rf_win::sysstatus::toggles::set_power_mode(next);
                rf_win::sysstatus::toggles::power_status()
            })
            .await;
        let _ = cx.update(|cx| {
            if cx.try_global::<SysState>().is_some() {
                cx.update_global::<SysState, _>(|s, _| {
                    if verified.mode.is_some() {
                        s.power_mode = verified.mode;
                    }
                    s.energy_saver = verified.energy_saver;
                });
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod shown_tests {
    use super::BarStatsSummary;

    #[test]
    fn numbers_that_look_the_same_do_not_redraw_the_bar() {
        let a = BarStatsSummary { cpu_pct: 5, ram_pct: 40, gpu_pct: 0, disk_pct: 60, net_up_bps: 100, net_down_bps: 100, disk_read_bps: 0, disk_write_bps: 0, fps: None, temp_c: Some(50.2), power_w: Some(7.1), uptime_secs: 61 };
        let b = BarStatsSummary { net_up_bps: 120, temp_c: Some(49.8), power_w: Some(6.9), uptime_secs: 119, ..a };
        assert!(a.shown() == b.shown());
        assert!(a.shown() != BarStatsSummary { cpu_pct: 6, ..a }.shown());
        assert!(a.shown() != BarStatsSummary { uptime_secs: 120, ..a }.shown());
    }
}

#[cfg(test)]
mod profile_tests {
    use super::{PowerMode, profile_step};

    #[test]
    fn battery_means_efficiency_and_mains_brings_the_mode_back() {
        let mut kept = None;
        assert_eq!(profile_step(false, Some(true), Some(PowerMode::Performance), &mut kept), Some(PowerMode::Efficiency));
        assert_eq!(profile_step(false, Some(false), Some(PowerMode::Efficiency), &mut kept), None);
        assert_eq!(profile_step(true, Some(false), Some(PowerMode::Efficiency), &mut kept), Some(PowerMode::Performance));
        // already efficient: nothing to do, and nothing to bring back
        assert_eq!(profile_step(false, None, Some(PowerMode::Efficiency), &mut kept), None);
        assert_eq!(profile_step(true, Some(false), Some(PowerMode::Efficiency), &mut kept), None);
    }
}
