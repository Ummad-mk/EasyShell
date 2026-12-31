//! EasyStats Menus & EasyBattery — macOS iStat Menus + AlDente-inspired performance,
//! sensor, memory, Lenovo Conservation/Bypass Charging, 40°C Heat Protection, Top Up
//! force charging, and EasyAwake dialog anchored below the Top-Center Pill.
//!
//! - Uses `PopupGlass::start_dock_panel` + full-window `dock_panel_fill` so its edges, corners,
//!   and frosted glass match Control Center, Calendar, and Notifications identically (no close `X`).
//! - Top segmented tab bar (`CPU`, `Memory`, `Sensors`, `Battery`) is always pinned at the top.
//! - Zero CPU when closed (polling & click-outside tasks drop on hide).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;
use rf_win::dock::panel as geo;
use rf_win::dock::spring::Spring;
use rf_win::dock::sysmon::{self, Sampler, Snapshot};
use rf_win::sysstatus::toggles;

use super::backdrop::IslandGlass;
use super::host::{self, Kind, MonId};
use super::popup_win;
use crate::glass_watch::{self, PopupGlass};

const CARD_W: f32 = 368.0;
const CARD_H: f32 = 620.0;
const HISTORY_LEN: usize = 48;
pub(super) const HEAT_LIMIT_C: f32 = 40.0;

pub(super) fn format_temp(temp_c: f32, fahrenheit: bool, with_unit: bool) -> String {
    let v = if fahrenheit { temp_c * 9.0 / 5.0 + 32.0 } else { temp_c };
    match (fahrenheit, with_unit) {
        (true, true) => format!("{v:.0}°F"),
        (false, true) => format!("{v:.0}°C"),
        (_, false) => format!("{v:.0}°"),
    }
}
const HEAT_RESUME_C: f32 = 38.0;
const CLICK_WATCH_EVERY: Duration = Duration::from_millis(45);
const REFRESH_EVERY: Duration = Duration::from_secs(1);
/// How long a first click on a process's X waits for the second one that ends it.
const END_CONFIRM: Duration = Duration::from_secs(4);

// Signature iStat Menus & EasyBattery accent palette
pub(super) const CYAN_RGB: u32 = 0x22D3EE;
pub(super) const RED_RGB: u32 = 0xF43F5E;
pub(super) const BLUE_RGB: u32 = 0x3B82F6;
pub(super) const GREEN_RGB: u32 = 0x22C55E;
pub(super) const AMBER_RGB: u32 = 0xF59E0B;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Combined,
    Cpu,
    Memory,
    Sensors,
    EasyBattery,
}

struct AnimSpring {
    spring: Spring,
    value: f32,
    vel: f32,
    target: f32,
    last: Instant,
}

impl AnimSpring {
    fn new(duration_ms: f32, initial: f32) -> Self {
        Self {
            spring: Spring::smooth(duration_ms),
            value: initial,
            vel: 0.0,
            target: initial,
            last: Instant::now(),
        }
    }

    fn reset(&mut self, value: f32, target: f32) {
        self.value = value;
        self.vel = 0.0;
        self.target = target;
        self.last = Instant::now();
    }

    fn advance(&mut self, now: Instant) -> bool {
        let dt_ms = now.saturating_duration_since(self.last).as_secs_f32() * 1000.0;
        self.last = now;
        if dt_ms > 0.0 {
            let (e, v) = self.spring.at(self.value - self.target, self.vel, dt_ms.min(64.0));
            self.value = self.target + e;
            self.vel = v;
        }
        let settled = (self.value - self.target).abs() < 0.0015 && self.vel.abs() < 0.0005;
        if settled {
            self.value = self.target;
            self.vel = 0.0;
        }
        !settled
    }
}

struct SysMonHost {
    handle: Option<WindowHandle<SysMonView>>,
    hwnd: isize,
    mon: MonId,
    card_rect: Rect,
    shown: bool,
    watch_task: Option<Task<()>>,
    poll_task: Option<Task<()>>,
    sampler: std::sync::Arc<std::sync::Mutex<Option<Sampler>>>,
    snap: Snapshot,
    cpu_history: VecDeque<(u8, u8)>,
    heat_protection: bool,
    heat_tripped: bool,
    /// Charging is paused because Heat Protection paused it.
    heat_paused: bool,
    top_up_force: bool,
}

impl Global for SysMonHost {}

fn host_mut(cx: &mut App) -> &mut SysMonHost {
    if !cx.has_global::<SysMonHost>() {
        cx.set_global(SysMonHost {
            handle: None,
            hwnd: 0,
            mon: MonId::HOME,
            card_rect: Rect::new(0, 0, 0, 0),
            shown: false,
            watch_task: None,
            poll_task: None,
            sampler: std::sync::Arc::new(std::sync::Mutex::new(None)),
            snap: Snapshot::default(),
            cpu_history: VecDeque::with_capacity(HISTORY_LEN),
            heat_protection: true,
            heat_tripped: false,
            heat_paused: false,
            top_up_force: false,
        });
    }
    cx.global_mut::<SysMonHost>()
}

fn push_history(hist: &mut VecDeque<(u8, u8)>, user: u8, sys: u8) {
    if hist.len() >= HISTORY_LEN {
        hist.pop_front();
    }
    hist.push_back((user, sys));
}

/// What Heat Protection does about charging now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HeatStep {
    Pause,
    Resume,
    Keep,
}

/// Pause at `HEAT_LIMIT_C`; give charging back once the battery is at `HEAT_RESUME_C` or cooler, and whenever the guard no longer
/// applies. Only a pause this program made is ever undone: the user's own charge limit stays.
fn heat_step(temp: Option<f32>, protect: bool, top_up: bool, charging_paused: bool, paused_by_us: bool) -> HeatStep {
    match temp {
        Some(t) if protect && !top_up => {
            if t >= HEAT_LIMIT_C && !charging_paused {
                HeatStep::Pause
            } else if t <= HEAT_RESUME_C && paused_by_us {
                HeatStep::Resume
            } else {
                HeatStep::Keep
            }
        }
        _ if paused_by_us => HeatStep::Resume,
        _ => HeatStep::Keep,
    }
}

/// Evaluates 40°C Heat Protection: pauses charging (enables Lenovo Bypass/Conservation) ONLY when a genuine hardware battery
/// temperature reads >= 40°C (never from an ACPI chassis fallback) and Top Up is off, and turns charging on again afterwards.
fn enforce_heat_protection(st: &mut SysMonHost, snap: &mut Snapshot) -> Option<String> {
    let temp = snap.battery.temp_c.filter(|_| snap.battery.temp_from_hardware);
    match temp {
        Some(t) if t >= HEAT_LIMIT_C && st.heat_protection && !st.top_up_force => st.heat_tripped = true,
        Some(t) if t > HEAT_RESUME_C && st.heat_protection && !st.top_up_force => {}
        _ => st.heat_tripped = false,
    }
    if !snap.conservation.supported {
        return None;
    }
    let pause = match heat_step(temp, st.heat_protection, st.top_up_force, snap.conservation.conservation_on, st.heat_paused) {
        HeatStep::Pause => true,
        HeatStep::Resume => false,
        HeatStep::Keep => return None,
    };
    match sysmon::set_conservation(pause) {
        Ok(next) => {
            snap.conservation = next;
            st.heat_paused = pause;
            let note = if pause {
                format!("Heat Protection (battery ≥ {HEAT_LIMIT_C:.0}°C): charging paused via Bypass")
            } else {
                "Heat Protection: charging is on again".to_string()
            };
            log::info!("battery: {note}");
            Some(note)
        }
        Err(e) => {
            log::warn!("battery: charging could not be switched: {e}");
            None
        }
    }
}

/// How often the battery is looked at while the panel is closed.
const HEAT_WATCH_EVERY: Duration = Duration::from_secs(60);

/// Heat Protection with the panel closed: one look a minute, and none at all on a PC whose charging cannot be switched.
pub fn watch_heat(cx: &mut App) {
    cx.spawn(async move |cx| {
        if !cx.background_executor().spawn(async { sysmon::query_conservation().supported }).await {
            return;
        }
        loop {
            cx.background_executor().timer(HEAT_WATCH_EVERY).await;
            if rf_win::power_lifecycle::is_suspended() {
                continue;
            }
            let wanted = cx.update(|cx| {
                let st = host_mut(cx);
                !st.shown && (st.heat_protection || st.heat_paused)
            });
            if !wanted {
                continue;
            }
            let (battery, conservation) = cx.background_executor().spawn(async { sysmon::battery_heat() }).await;
            cx.update(|cx| {
                let mut snap = Snapshot { battery, conservation, ..Snapshot::default() };
                enforce_heat_protection(host_mut(cx), &mut snap);
            });
        }
    })
    .detach();
}

/// At the dock's end: a pause made by Heat Protection does not outlive the program that would have ended it.
pub fn release_heat_pause(cx: &mut App) {
    if cx.try_global::<SysMonHost>().is_some_and(|h| h.heat_paused) && sysmon::set_conservation(false).is_ok() {
        host_mut(cx).heat_paused = false;
    }
}

pub fn is_shown(cx: &App) -> bool {
    cx.try_global::<SysMonHost>().is_some_and(|h| h.shown)
}

/// Click-to-open / click-to-close toggle for EasyStats Menus.
pub fn toggle(mon: MonId, cx: &mut App) {
    if is_shown(cx) {
        hide(cx);
    } else {
        show(mon, None, cx);
    }
}

/// Opens EasyStats Menus directly on a specific tab (toggles closed if already open on that same tab).
pub fn open_tab(mon: MonId, tab: Tab, cx: &mut App) {
    if is_shown(cx) {
        let same = cx
            .try_global::<SysMonHost>()
            .and_then(|h| h.handle)
            .and_then(|handle| handle.update(cx, |v, _, _| v.tab == tab).ok())
            .unwrap_or(false);
        if same {
            hide(cx);
            return;
        }
    }
    show(mon, Some(tab), cx);
}

pub fn hide(cx: &mut App) {
    let Some(h) = cx.try_global::<SysMonHost>() else { return };
    if !h.shown {
        return;
    }
    let hwnd = h.hwnd;
    let handle = h.handle;
    let h = host_mut(cx);
    h.shown = false;
    h.watch_task = None;
    h.poll_task = None;
    if let Some(handle) = handle {
        let _ = handle.update(cx, |v, _, _| {
            v.glass_task = None;
            v.glass = None;
        });
    }
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            geo::hide(hwnd);
        });
    }
}

/// Unused for a while (`popup_win`): the window goes until the next click. (What the panel watches lives in its host.)
fn free(_: isize, cx: &mut App) {
    if !cx.try_global::<SysMonHost>().is_some_and(|h| !h.shown) {
        return;
    }
    let host = host_mut(cx);
    host.hwnd = 0;
    if let Some(handle) = host.handle.take() {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

fn show(mon: MonId, select_tab: Option<Tab>, cx: &mut App) {
    let Some(glass_rect) = host::visible_glass_rect_on(mon, Kind::Right, cx) else { return };
    let Some((scale, work)) = host::work_on(mon, cx) else { return };
    let island_glass = host::island_glass(Kind::Right, cx).unwrap_or_else(|| Rc::new(RefCell::new(IslandGlass::new())));

    let (snap, history, heat_on, heat_tripped, top_up_force, heat_note, sampler_arc) = {
        let st = host_mut(cx);
        (st.snap.clone(), st.cpu_history.clone(), st.heat_protection, st.heat_tripped, st.top_up_force, None::<String>, st.sampler.clone())
    };

    let max_h = ((work.bottom - work.top) as f32 / scale - 20.0).max(420.0);
    let card_h = CARD_H.min(max_h);
    let w_px = (CARD_W * scale).round() as i32;
    let h_px = (card_h * scale).round() as i32;
    let gap = (8.0 * scale).round() as i32;
    let anchor_x = geo::cursor()
        .map(|(x, _)| x)
        .filter(|&x| x >= glass_rect.left - 32 && x <= glass_rect.right + 32)
        .unwrap_or(glass_rect.left + glass_rect.width() / 2);
    let left = (anchor_x - w_px / 2).clamp(work.left + gap, (work.right - gap - w_px).max(work.left));
    let top = (glass_rect.bottom + gap).min((work.bottom - gap - h_px).max(work.top));
    let target = Rect::from_xywh(left, top, w_px.max(1), h_px.max(1));

    let existing = host_mut(cx).handle;
    let handle = match existing {
        Some(h) => h,
        None => {
            let display = cx.primary_display().map(|d| d.id());
            let ig = island_glass.clone();
            let init_snap = snap.clone();
            let init_hist = history.clone();
            let Some(h) = popup_win::open_hidden(
                (CARD_W, card_h),
                display,
                target,
                scale,
                hide,
                free,
                move |window, cx| {
                    let hwnd = crate::look::window::hwnd_of(window);
                    let _ = island::make_popup(hwnd);
                    SysMonView::new(hwnd, ig, init_snap, init_hist, heat_on, heat_tripped, top_up_force, window, cx)
                },
                cx,
            ) else {
                return;
            };
            let hwnd = h.update(cx, |v, _, _| v.hwnd).unwrap_or(0);
            let st = host_mut(cx);
            st.handle = Some(h);
            st.hwnd = hwnd;
            h
        }
    };

    let hwnd = host_mut(cx).hwnd;
    let was_shown = host_mut(cx).shown;
    {
        let st = host_mut(cx);
        st.shown = true;
        st.mon = mon;
        st.card_rect = target;
    }

    let (emp, emp_dark) = super::host::effective_panel_emperor(cx);
    let _ = handle.update(cx, |v, _, cx| {
        v.island = island_glass;
        v.snap = snap;
        v.cpu_history = history;
        v.awake_on = toggles::is_awake();
        v.heat_protection = heat_on;
        v.heat_tripped = heat_tripped;
        v.top_up_force = top_up_force;
        // (a message from the last time the panel was open says nothing now)
        if !was_shown {
            v.status_note = None;
        }
        if let Some(n) = heat_note {
            v.status_note = Some(n);
        }
        if let Some(t) = select_tab {
            v.tab = t;
        }
        if !was_shown && v.hwnd != 0 {
            v.open_spring.reset(0.0, 1.0);
            let dark = if emp { emp_dark } else { v.island.borrow().dark() };
            v.glass = Some(PopupGlass::start_dock_panel(v.hwnd, dark));
            v.glass_task = Some(glass_watch::watch(cx, |v: &mut SysMonView| v.glass.as_mut()));
        }
        cx.notify();
    });

    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            island::place(hwnd, target);
            island::set_visible(hwnd, true);
            island::raise(hwnd);
        });
    }

    if !was_shown {
        let watch = cx.spawn(async move |cx| {
            let mut was_down = geo::any_button_down();
            loop {
                cx.background_executor().timer(CLICK_WATCH_EVERY).await;
                let keep = cx.update(|cx| {
                    let Some((shown, mon, card_rect)) =
                        cx.try_global::<SysMonHost>().map(|s| (s.shown, s.mon, s.card_rect))
                    else {
                        return false;
                    };
                    if !shown {
                        return false;
                    }
                    let down = geo::any_button_down();
                    let pill_rect = host::visible_glass_rect_on(mon, Kind::Right, cx).unwrap_or(card_rect);
                    let clicked_outside = geo::cursor()
                        .is_some_and(|cursor| geo::outside_click(was_down, down, cursor, card_rect, pill_rect));
                    was_down = down;
                    if clicked_outside {
                        hide(cx);
                        false
                    } else {
                        true
                    }
                });
                if !keep {
                    break;
                }
            }
        });
        host_mut(cx).watch_task = Some(watch);

        let task = cx.spawn(async move |cx| {
            let mut first = true;
            loop {
                if !first {
                    cx.background_executor().timer(REFRESH_EVERY).await;
                }
                first = false;
                if rf_win::power_lifecycle::is_suspended() || rf_win::power_lifecycle::in_wake_window(rf_win::power_lifecycle::Wake::Meters.ms()) {
                    continue;
                }
                let Some(tab) = cx.update(|cx| {
                    let host = cx.try_global::<SysMonHost>().filter(|s| s.shown)?;
                    let view = host.handle?.entity(cx).ok()?;
                    Some(view.read(cx).tab)
                }) else { break };
                let mask = sysmon::SampleMask {
                    want_dgpu: false,
                    procs: matches!(tab, Tab::Cpu | Tab::Memory | Tab::EasyBattery),
                    net_disk_pdh: tab == Tab::Combined,
                    gpu_vram: matches!(tab, Tab::Cpu | Tab::Sensors),
                    disk_space: tab == Tab::Combined,
                    thermals: matches!(tab, Tab::Combined | Tab::Cpu | Tab::Sensors | Tab::EasyBattery),
                    battery_detail: true,
                    nvme_temp: matches!(tab, Tab::Combined | Tab::Sensors),
                    ext_sensors: tab == Tab::Sensors,
                    fps: false,
                };
                let s_arc = sampler_arc.clone();
                let mut next_snap = cx
                    .background_executor()
                    .spawn(async move {
                        let mut g = s_arc.lock().unwrap_or_else(|p| p.into_inner());
                        g.get_or_insert_with(Sampler::new).sample_masked(mask)
                    })
                    .await;
                let keep = cx.update(|cx| {
                    let Some(st) = cx.try_global::<SysMonHost>() else { return false };
                    if !st.shown {
                        return false;
                    }
                    let handle = st.handle;
                    let (next_hist, heat_on, heat_tripped, top_up_force, heat_note) = {
                        let hm = host_mut(cx);
                        let note = enforce_heat_protection(hm, &mut next_snap);
                        hm.snap = next_snap.clone();
                        push_history(&mut hm.cpu_history, next_snap.cpu_user_pct, next_snap.cpu_system_pct);
                        (hm.cpu_history.clone(), hm.heat_protection, hm.heat_tripped, hm.top_up_force, note)
                    };
                    if let Some(h) = handle {
                        let _ = h.update(cx, |v, _, cx| {
                            v.snap = next_snap;
                            v.cpu_history = next_hist;
                            v.awake_on = toggles::is_awake();
                            v.heat_protection = heat_on;
                            v.heat_tripped = heat_tripped;
                            v.top_up_force = top_up_force;
                            if let Some(n) = heat_note {
                                v.status_note = Some(n);
                            }
                            cx.notify();
                        });
                    }
                    true
                });
                if !keep {
                    break;
                }
            }
        });
        host_mut(cx).poll_task = Some(task);
    }
}

pub(super) struct SysMonView {
    hwnd: isize,
    glass: Option<PopupGlass>,
    glass_task: Option<Task<()>>,
    island: Rc<RefCell<IslandGlass>>,
    snap: Snapshot,
    cpu_history: VecDeque<(u8, u8)>,
    pub(super) tab: Tab,
    pub(super) battery_flow_expanded: bool,
    pub(super) battery_details_open: bool,
    awake_on: bool,
    heat_protection: bool,
    heat_tripped: bool,
    top_up_force: bool,
    status_note: Option<String>,
    process_search: Entity<InputState>,
    _process_search_events: Subscription,
    open_spring: AnimSpring,
    /// The process whose X was clicked once, and when.
    end_armed: Option<(u32, Instant, u64)>,
}

/// Whether a click on `pid`'s X at `now` ends it: it was clicked before, lately, and not so lately that it was a double click.
fn confirms_end(armed: Option<(u32, Instant)>, pid: u32, now: Instant) -> bool {
    armed.is_some_and(|(p, at)| p == pid && (Duration::from_millis(400)..END_CONFIRM).contains(&now.saturating_duration_since(at)))
}

impl SysMonView {
    fn new(
        hwnd: isize,
        island: Rc<RefCell<IslandGlass>>,
        snap: Snapshot,
        cpu_history: VecDeque<(u8, u8)>,
        heat_protection: bool,
        heat_tripped: bool,
        top_up_force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let process_search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a process"));
        let events = cx.subscribe_in(&process_search, window, |_, _, event: &InputEvent, _, cx| {
            if let InputEvent::Change = event {
                cx.notify();
            }
        });
        Self {
            hwnd,
            glass: None,
            glass_task: None,
            island,
            snap,
            cpu_history,
            tab: Tab::Combined,
            battery_flow_expanded: false,
            battery_details_open: false,
            awake_on: toggles::is_awake(),
            heat_protection,
            heat_tripped,
            top_up_force,
            status_note: None,
            process_search,
            _process_search_events: events,
            open_spring: AnimSpring::new(220.0, 0.0),
            end_armed: None,
        }
    }

    pub(super) fn toggle_bypass(&mut self, cx: &mut Context<Self>) {
        let target = !self.snap.conservation.conservation_on;
        match sysmon::set_conservation(target) {
            Ok(next) => {
                self.snap.conservation = next;
                if next.conservation_on {
                    self.top_up_force = false;
                    host_mut(cx).top_up_force = false;
                }
                self.status_note = Some(if next.conservation_on {
                    "Bypass / Conservation Mode ON (~80% limit)".into()
                } else {
                    "Bypass / Conservation Mode OFF (100% charge)".into()
                });
            }
            Err(err) => {
                self.status_note = Some(err);
            }
        }
        cx.notify();
    }

    pub(super) fn toggle_top_up(&mut self, cx: &mut Context<Self>) {
        let next_force = !self.top_up_force;
        self.top_up_force = next_force;
        host_mut(cx).top_up_force = next_force;

        if next_force {
            // Top Up ON: disable Bypass and force charging (even overriding 40°C Heat Protection!)
            self.heat_tripped = false;
            host_mut(cx).heat_tripped = false;
            if self.snap.conservation.conservation_on {
                match sysmon::set_conservation(false) {
                    Ok(next) => {
                        self.snap.conservation = next;
                        self.status_note = Some("Top Up ON — Bypass disabled & force charging to 100%".into());
                    }
                    Err(err) => self.status_note = Some(err),
                }
            } else {
                self.status_note = Some("Top Up ON — Force charging to 100% (overrides Heat Guard)".into());
            }
        } else {
            // Top Up OFF: re-check Heat Protection immediately
            let mut snap_copy = self.snap.clone();
            let note = {
                let st = host_mut(cx);
                enforce_heat_protection(st, &mut snap_copy)
            };
            self.snap = snap_copy;
            self.heat_tripped = host_mut(cx).heat_tripped;
            self.status_note = note.or_else(|| Some("Top Up OFF — normal charging rules active".into()));
        }
        cx.notify();
    }

    pub(super) fn toggle_heat_protection(&mut self, cx: &mut Context<Self>) {
        let next = !self.heat_protection;
        self.heat_protection = next;
        host_mut(cx).heat_protection = next;
        let mut reading = self.snap.clone();
        let status = enforce_heat_protection(host_mut(cx), &mut reading);
        self.snap = reading;
        self.heat_tripped = host_mut(cx).heat_tripped;
        self.status_note = status.or_else(|| Some(if next { "Heat Guard on" } else { "Heat Guard off" }.into()));
        cx.notify();
    }

    pub(super) fn toggle_awake(&mut self, cx: &mut Context<Self>) {
        let next = !toggles::is_awake();
        toggles::set_awake(next);
        self.awake_on = toggles::is_awake();
        self.status_note = Some(if self.awake_on {
            "EasyAwake ON — display & sleep prevented".into()
        } else {
            "EasyAwake OFF — normal sleep restored".into()
        });
        cx.notify();
    }
}

// ---------------------------------------------------------------- Canvas primitives

fn paint_arc(window: &mut Window, cx_p: f32, cy_p: f32, r: f32, stroke: f32, start_frac: f32, span_frac: f32, color: Hsla) {
    if span_frac <= 0.002 {
        return;
    }
    let segs = ((span_frac * 48.0).ceil() as usize).max(3);
    let mut pb = PathBuilder::stroke(px(stroke));
    for i in 0..=segs {
        let a = -FRAC_PI_2 + TAU * (start_frac + span_frac * (i as f32 / segs as f32));
        let pt = point(px(cx_p + r * a.cos()), px(cy_p + r * a.sin()));
        if i == 0 {
            pb.move_to(pt);
        } else {
            pb.line_to(pt);
        }
    }
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

pub(super) fn ring_gauge(
    size: f32,
    stroke: f32,
    segments: Vec<(f32, u32)>,
    track: Hsla,
    center_top: String,
    center_sub: Option<String>,
    fg: Hsla,
    top_size: f32,
    sub_size: f32,
) -> impl IntoElement {
    // (nothing below 11 px, however small the ring)
    let (top_size, sub_size) = (top_size.max(11.0), sub_size.max(11.0));
    div()
        .relative()
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                    let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                    let r = (f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5 - stroke * 0.5 - 1.5).max(3.0);
                    paint_arc(window, cx_p, cy_p, r, stroke, 0.0, 1.0, track);
                    let mut cursor = 0.0_f32;
                    for &(frac, col_rgb) in &segments {
                        let span = frac.clamp(0.0, 1.0 - cursor);
                        if span > 0.002 {
                            let col: Hsla = rgb(col_rgb).into();
                            paint_arc(window, cx_p, cy_p, r, stroke, cursor, span, col);
                            cursor += span;
                        }
                    }
                },
            )
            .size_full(),
        )
        .child(
            v_flex()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .child(div().text_size(px(top_size)).font_weight(FontWeight::BOLD).text_color(fg).line_height(px(top_size + 1.5)).child(center_top))
                .when_some(center_sub, |d, sub| {
                    d.child(
                        div()
                            .text_size(px(sub_size))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Hsla { a: 0.68, ..fg })
                            .line_height(px(sub_size + 1.5))
                            .child(sub),
                    )
                }),
        )
}

fn mini_ring(size: f32, stroke: f32, frac: f32, color_rgb: u32, track: Hsla) -> impl IntoElement {
    let frac = frac.clamp(0.0, 1.0);
    div()
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                    let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                    let r = (f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5 - stroke * 0.5 - 1.0).max(2.0);
                    paint_arc(window, cx_p, cy_p, r, stroke, 0.0, 1.0, track);
                    if frac > 0.005 {
                        let col: Hsla = rgb(color_rgb).into();
                        paint_arc(window, cx_p, cy_p, r, stroke, 0.0, frac, col);
                    }
                },
            )
            .size_full(),
        )
}

pub(super) fn toggle_pill(on: bool, accent_rgb: u32, track: Hsla) -> impl IntoElement {
    let bg: Hsla = if on { rgb(accent_rgb).into() } else { track };
    h_flex()
        .w(px(30.0))
        .h(px(16.0))
        .px(px(2.0))
        .rounded_full()
        .bg(bg)
        .items_center()
        .when(on, |d| d.justify_end())
        .when(!on, |d| d.justify_start())
        .child(div().w(px(12.0)).h(px(12.0)).rounded_full().bg(rgb(0xFFFFFF)))
}

fn net_history_chart(up_hist: Vec<u64>, down_hist: Vec<u64>, track: Hsla, fg: Hsla) -> impl IntoElement {
    let up_col: Hsla = rgb(RED_RGB).into();
    let down_col: Hsla = rgb(CYAN_RGB).into();
    // the busiest moment on the chart, which is the height of a full bar (at least 16 KB/s, so an idle line stays flat)
    let top = up_hist.iter().chain(down_hist.iter()).copied().max().unwrap_or(0).max(16 * 1024);
    div()
        .relative()
        .w_full()
        .h(px(44.0))
        .flex_shrink_0()
        .rounded(px(6.0))
        .child(div().absolute().right_0().top(px(-1.0)).text_size(px(9.0)).text_color(Hsla { a: 0.55, ..fg }).child(format_rate(top)))
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    let x0 = f32::from(bounds.origin.x);
                    let y0 = f32::from(bounds.origin.y);
                    let mid_y = y0 + h * 0.5;
                    let half_h = (h * 0.5 - 1.5).max(1.0);
                    let n = up_hist.len().max(down_hist.len()).max(24);
                    let slot = w / n as f32;
                    let bar_w = (slot - 1.2).max(1.5);

                    window.paint_quad(fill(
                        Bounds::new(point(px(x0), px(mid_y)), size(px(w), px(1.0))),
                        track,
                    ));
                    let max_bps = top as f32;

                    for i in 0..n {
                        let u = up_hist.get(i).copied().unwrap_or(0) as f32;
                        let d = down_hist.get(i).copied().unwrap_or(0) as f32;
                        let bx = x0 + i as f32 * slot;
                        let u_h = ((u / max_bps).clamp(0.0, 1.0)) * half_h;
                        let d_h = ((d / max_bps).clamp(0.0, 1.0)) * half_h;
                        if u_h > 0.6 {
                            window.paint_quad(fill(
                                Bounds::new(point(px(bx), px(mid_y - u_h)), size(px(bar_w), px(u_h))),
                                up_col,
                            ));
                        }
                        if d_h > 0.6 {
                            window.paint_quad(fill(
                                Bounds::new(point(px(bx), px(mid_y + 1.0)), size(px(bar_w), px(d_h))),
                                down_col,
                            ));
                        }
                    }
                },
            )
            .size_full(),
        )
}

pub(super) fn format_rate(bps: u64) -> String {
    if bps >= 1024 * 1024 * 1024 {
        format!("{:.1} GB/s", bps as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bps >= 1024 * 1024 {
        format!("{:.1} MB/s", bps as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB/s", bps / 1024)
    }
}

fn render_combined_tab(s: &Snapshot, hist: &VecDeque<(u8, u8)>, fahrenheit: bool, show_net: bool, _show_fans: bool, fg: Hsla, track: Hsla, sep: Hsla) -> AnyElement {
    let cpu_right = match (s.cpu_ghz, s.cpu_temp_c) {
        (Some(g), Some(t)) => format!("{g:.2} GHz, {}", format_temp(t, fahrenheit, false)),
        (Some(g), None) => format!("{g:.2} GHz"),
        (None, Some(t)) => format_temp(t, fahrenheit, false),
        (None, None) => format!("{}%", s.cpu_pct),
    };
    let total_mem = s.ram_total_gb.max(0.1);
    let app_f = (s.ram_app_gb / total_mem).clamp(0.0, 1.0);
    let kern_f = (s.ram_kernel_gb / total_mem).clamp(0.0, 1.0);
    let cache_f = (s.ram_cached_gb / total_mem).clamp(0.0, 1.0);
    let pressure_col = if s.ram_pressure_pct >= 80 { RED_RGB } else if s.ram_pressure_pct >= 60 { AMBER_RGB } else { CYAN_RGB };

    let _fan_text = s
        .fan_rpms
        .first()
        .map_or_else(|| "OFF".to_string(), |f| if f.value <= 0.5 { "OFF".into() } else { format!("{:.0}", f.value) });
    let _fan_frac = s.fan_rpms.first().map_or(0.0, |f| if f.unit == "%" { (f.value / 100.0).clamp(0.0, 1.0) } else { (f.value / 5000.0).clamp(0.0, 1.0) });
    let cpu_tmp = s.cpu_temp_c.map_or_else(|| "--".into(), |t| format_temp(t, fahrenheit, false));
    let cpu_tmp_f = s.cpu_temp_c.map_or(0.0, |t| (t / 100.0).clamp(0.0, 1.0));
    let gpu_tmp = s.gpu_temp_c.map_or_else(|| "--".into(), |t| format_temp(t, fahrenheit, false));
    let gpu_tmp_f = s.gpu_temp_c.map_or(0.0, |t| (t / 100.0).clamp(0.0, 1.0));

    let b = &s.battery;
    let bat_frac = if b.present { (f32::from(b.pct) / 100.0).clamp(0.0, 1.0) } else { 0.0 };
    let bat_right = if !b.present {
        "AC Desktop".to_string()
    } else if b.charging {
        format!("{}% · Charging ({:+.1}W)", b.pct, b.power_w)
    } else if b.on_ac {
        format!("{}% · AC Connected", b.pct)
    } else if b.power_w < -0.5 && b.remaining_wh > 0.1 {
        let mins = ((b.remaining_wh / (-b.power_w)) * 60.0).round() as u32;
        format!("{}:{:02} remaining", mins / 60, mins % 60)
    } else {
        format!("{}% battery", b.pct)
    };

    let cpu_points: Vec<(u8, u8)> = if s.cpu_hist.len() >= hist.len() { s.cpu_hist.clone() } else { hist.iter().copied().collect() };

    v_flex()
        .w_full()
        .flex_1()
        .gap(px(6.5))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(Hsla { a: 0.72, ..fg }).child("CPU"))
                .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(cpu_right)),
        )
        .child(cpu_history_chart(cpu_points, track, fg))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .gap(px(5.0))
                        .items_center()
                        .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(rgb(CYAN_RGB)))
                        .child(div().text_size(px(11.0)).text_color(Hsla { a: 0.80, ..fg }).child("User"))
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("{}%", s.cpu_user_pct))),
                )
                .child(
                    h_flex()
                        .gap(px(5.0))
                        .items_center()
                        .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(rgb(RED_RGB)))
                        .child(div().text_size(px(11.0)).text_color(Hsla { a: 0.80, ..fg }).child("System"))
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("{}%", s.cpu_system_pct))),
                ),
        )
        .child(section_divider(sep))
        .child(
            h_flex()
                .w_full()
                .justify_around()
                .items_center()
                .py(px(2.0))
                .child(ring_gauge(86.0, 6.0, vec![(f32::from(s.ram_pressure_pct) / 100.0, pressure_col)], track, format!("{}%", s.ram_pressure_pct), Some("COMMITTED".into()), fg, 17.5, 8.0))
                .child(ring_gauge(86.0, 6.0, vec![(app_f, CYAN_RGB), (kern_f, RED_RGB), (cache_f, BLUE_RGB)], track, format!("{}%", s.ram_pct), Some("MEMORY".into()), fg, 17.5, 8.0)),
        )
        .child(section_divider(sep))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(ring_gauge(28.0, 2.5, vec![(f32::from(s.disk_pct) / 100.0, CYAN_RGB)], track, format!("{}", s.disk_pct), None, fg, 9.5, 6.0))
                .child(
                    v_flex()
                        .flex_1()
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(fg).child("System Drive (C:)"))
                        .child(div().text_size(px(11.0)).text_color(Hsla { a: 0.72, ..fg }).child(match s.disk_temp_c {
                            Some(t) => format!("{:.1} GB available, {}", s.disk_free_gb, format_temp(t, fahrenheit, true)),
                            None => format!("{:.1} GB available", s.disk_free_gb),
                        })),
                )
                .child(
                    v_flex()
                        .items_end()
                        .gap(px(2.0))
                        .child(h_flex().gap(px(4.0)).items_center().child(div().text_size(px(11.0)).text_color(Hsla { a: 0.65, ..fg }).child(format_rate(s.disk_write_bps))).child(div().w(px(6.5)).h(px(6.5)).rounded_full().bg(rgb(RED_RGB))))
                        .child(h_flex().gap(px(4.0)).items_center().child(div().text_size(px(11.0)).text_color(Hsla { a: 0.65, ..fg }).child(format_rate(s.disk_read_bps))).child(div().w(px(6.5)).h(px(6.5)).rounded_full().bg(rgb(CYAN_RGB)))),
                ),
        )
        .when(show_net, |d| {
            d.child(section_divider(sep)).child(
                v_flex()
                    .w_full()
                    .gap(px(4.0))
                    .child(
                        h_flex()
                            .w_full()
                            .justify_around()
                            .child(
                                v_flex()
                                    .items_center()
                                    .child(div().text_size(px(12.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format_rate(s.net_up_bps)))
                                    .child(h_flex().gap(px(4.0)).items_center().child(div().w(px(6.5)).h(px(6.5)).rounded_full().bg(rgb(RED_RGB))).child(div().text_size(px(11.0)).text_color(Hsla { a: 0.75, ..fg }).child("Upload"))),
                            )
                            .child(
                                v_flex()
                                    .items_center()
                                    .child(div().text_size(px(12.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format_rate(s.net_down_bps)))
                                    .child(h_flex().gap(px(4.0)).items_center().child(div().w(px(6.5)).h(px(6.5)).rounded_full().bg(rgb(CYAN_RGB))).child(div().text_size(px(11.0)).text_color(Hsla { a: 0.75, ..fg }).child("Download"))),
                            ),
                    )
                    .child(net_history_chart(s.net_up_hist.clone(), s.net_down_hist.clone(), track, fg)),
            )
        })
        .child(section_divider(sep))
        .child(
            h_flex()
                .w_full()
                .justify_around()
                .items_center()
                .child(ring_gauge(58.0, 3.8, vec![(cpu_tmp_f, CYAN_RGB)], track, cpu_tmp, Some(s.cpu_ghz.map_or_else(|| "CPU".into(), |g| format!("{g:.2}G"))), fg, 12.0, 8.0))
                .child(ring_gauge(58.0, 3.8, vec![(gpu_tmp_f, CYAN_RGB)], track, gpu_tmp, Some(s.gpu_ghz.map_or_else(|| "GPU".into(), |g| format!("{g:.2}G"))), fg, 12.0, 8.0)),
        )
        .child(section_divider(sep))
        .child(
            v_flex()
                .w_full()
                .gap(px(4.0))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(Hsla { a: 0.68, ..fg }).child("BATTERY"))
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(fg).child(bat_right)),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(6.0))
                        .rounded_full()
                        .bg(track)
                        .overflow_hidden()
                        .child(div().h_full().w(relative(bat_frac)).rounded_full().bg(rgb(CYAN_RGB))),
                ),
        )
        .into_any_element()
}

fn cpu_history_chart(history: Vec<(u8, u8)>, track: Hsla, fg: Hsla) -> impl IntoElement {
    let user_col: Hsla = rgb(CYAN_RGB).into();
    let sys_col: Hsla = rgb(RED_RGB).into();
    let figure = |top: f32, label: &'static str| div().absolute().right_0().top(px(top)).text_size(px(9.0)).text_color(Hsla { a: 0.55, ..fg }).child(label);
    div()
        .relative()
        .w_full()
        .h(px(58.0))
        .flex_shrink_0()
        .rounded(px(6.0))
        .child(figure(-1.0, "100%"))
        .child(figure(23.0, "50%"))
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    let x0 = f32::from(bounds.origin.x);
                    let y0 = f32::from(bounds.origin.y);
                    let n = history.len().max(1);
                    let slot = w / n as f32;
                    let bar_w = (slot - 1.5).max(2.0);

                    // the base line, and the lines for 50% and 100%
                    for at in [h - 1.0, h / 2.0, 1.0] {
                        window.paint_quad(fill(Bounds::new(point(px(x0), px(y0 + at)), size(px(w), px(1.0))), track));
                    }

                    for (i, &(u_pct, s_pct)) in history.iter().enumerate() {
                        let u_h = ((f32::from(u_pct.min(100)) / 100.0) * (h - 2.0)).max(0.0);
                        let s_h = ((f32::from(s_pct.min(100)) / 100.0) * (h - 2.0)).min((h - 2.0 - u_h).max(0.0));
                        let bx = x0 + i as f32 * slot;

                        if u_h > 0.5 {
                            window.paint_quad(fill(
                                Bounds::new(point(px(bx), px(y0 + h - u_h)), size(px(bar_w), px(u_h))),
                                user_col,
                            ));
                        }
                        if s_h > 0.5 {
                            window.paint_quad(fill(
                                Bounds::new(point(px(bx), px(y0 + h - u_h - s_h)), size(px(bar_w), px(s_h))),
                                sys_col,
                            ));
                        }
                        if u_h <= 0.5 && s_h <= 0.5 {
                            window.paint_quad(fill(
                                Bounds::new(point(px(bx), px(y0 + h - 2.0)), size(px(bar_w), px(2.0))),
                                track,
                            ));
                        }
                    }
                },
            )
            .size_full(),
        )
}

fn section_divider(sep: Hsla) -> impl IntoElement {
    div().w_full().h(px(1.0)).bg(sep).flex_shrink_0()
}

fn kv_row(label: impl Into<SharedString>, value: impl Into<SharedString>, fg: Hsla) -> impl IntoElement {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .child(div().text_size(px(11.0)).text_color(Hsla { a: 0.78, ..fg }).child(label.into()))
        .child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(fg).child(value.into()))
}

fn dot_kv_row(dot_rgb: u32, label: &'static str, value: String, fg: Hsla) -> impl IntoElement {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .child(
            h_flex()
                .gap(px(6.0))
                .items_center()
                .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(rgb(dot_rgb)).flex_shrink_0())
                .child(div().text_size(px(11.0)).text_color(Hsla { a: 0.85, ..fg }).child(label)),
        )
        .child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(fg).child(value))
}

fn compact_core_rings(cores: &[u8]) -> Vec<u8> {
    if cores.is_empty() {
        return vec![0; 8];
    }
    if cores.len() <= 10 {
        return cores.to_vec();
    }
    let mut out = Vec::with_capacity(10);
    let chunk = (cores.len() + 9) / 10;
    for group in cores.chunks(chunk) {
        let sum: u32 = group.iter().map(|&v| u32::from(v)).sum();
        out.push((sum / group.len() as u32) as u8);
    }
    out
}

// ---------------------------------------------------------------- Tab Views

#[allow(clippy::too_many_arguments)]
fn render_cpu_tab(s: &Snapshot, process_query: &str, hist: &VecDeque<(u8, u8)>, fahrenheit: bool, allow_end: bool, fg: Hsla, track: Hsla, sep: Hsla, armed: Option<(u32, Instant, u64)>, cx: &mut Context<SysMonView>) -> AnyElement {
    let cpu_right = match (s.cpu_ghz, s.cpu_temp_c) {
        (Some(g), Some(t)) => format!("{g:.2} GHz, {}", format_temp(t, fahrenheit, false)),
        (Some(g), None) => format!("{g:.2} GHz"),
        (None, Some(t)) => format_temp(t, fahrenheit, false),
        (None, None) => format!("{}%", s.cpu_pct),
    };

    let rings = compact_core_rings(&s.core_pcts);
    let half = (rings.len() / 2).max(1);
    let first_avg = rings[..half].iter().map(|&v| u32::from(v)).sum::<u32>() / half as u32;
    let second_slice = &rings[half..];
    let second_avg = if second_slice.is_empty() {
        first_avg
    } else {
        second_slice.iter().map(|&v| u32::from(v)).sum::<u32>() / second_slice.len() as u32
    };

    let gpu_util = s.gpu_util_pct;
    let gpu_tmp_str = s.gpu_temp_c.map_or_else(|| "--".into(), |t| format_temp(t, fahrenheit, false));
    let gpu_tmp_frac = s.gpu_temp_c.map_or(0.0, |t| (t / 100.0).clamp(0.0, 1.0));
    let (fourth_val, fourth_lbl, fourth_frac) = if let Some(ghz) = s.gpu_ghz {
        (format!("{ghz:.2}"), "GHZ", (ghz / 2.5).clamp(0.0, 1.0))
    } else {
        (format!("{}%", s.disk_pct), "DISK", f32::from(s.disk_pct) / 100.0)
    };

    v_flex()
        .w_full()
        .flex_1()
        .gap(px(7.0))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(Hsla { a: 0.72, ..fg }).child("CPU"))
                .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(cpu_right)),
        )
        .child(cpu_history_chart(hist.iter().copied().collect(), track, fg))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .gap(px(5.0))
                        .items_center()
                        .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(rgb(CYAN_RGB)))
                        .child(div().text_size(px(11.0)).text_color(Hsla { a: 0.80, ..fg }).child("User"))
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("{}%", s.cpu_user_pct))),
                )
                .child(
                    h_flex()
                        .gap(px(5.0))
                        .items_center()
                        .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(rgb(RED_RGB)))
                        .child(div().text_size(px(11.0)).text_color(Hsla { a: 0.80, ..fg }).child("System"))
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("{}%", s.cpu_system_pct))),
                ),
        )
        .child(section_divider(sep))
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .children(rings.iter().enumerate().map(|(i, &pct)| {
                    let col = if pct >= 70 { RED_RGB } else if i < 2 && pct >= 45 { RED_RGB } else { CYAN_RGB };
                    mini_ring(25.0, 3.0, f32::from(pct) / 100.0, col, track)
                })),
        )
        .child(
            v_flex()
                .w_full()
                .gap(px(2.0))
                .child(dot_kv_row(RED_RGB, "Primary Cores", format!("{first_avg}%"), fg))
                .child(dot_kv_row(CYAN_RGB, "Secondary Cores", format!("{second_avg}%"), fg)),
        )
        .child(section_divider(sep))
        .child(
            v_flex()
                .w_full()
                .gap(px(3.0))
                .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(Hsla { a: 0.62, ..fg }).child("PROCESSES"))
                .children(s.top_cpu_procs.iter().filter(|p| p.name.to_lowercase().contains(process_query)).take(if process_query.is_empty() { 5 } else { 20 }).enumerate().map(|(ix, p)| {
                    let pid = p.pid;
                    let asking = armed.is_some_and(|(a, at, _)| a == pid && at.elapsed() < END_CONFIRM);
                    h_flex()
                        .w_full()
                        .gap(px(4.0))
                        .items_center()
                        .justify_between()
                        .child(div().flex_1().overflow_hidden().text_size(px(11.0)).text_color(Hsla { a: 0.90, ..fg }).child(p.name.clone()))
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(Hsla { a: 0.85, ..fg }).child(format!("{:.1}%", p.cpu_pct)))
                        .when(allow_end && pid > 4, |d| {
                            d.child(
                                div()
                                    .id(("sysmon-end-cpu", ix))
                                    .min_w(px(16.0))
                                    .h(px(16.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|st| st.bg(rgba(0xEF444433)))
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                        cx.stop_propagation();
                                        let now = Instant::now();
                                        let armed = me.end_armed.map(|(p, at, _)| (p, at));
                                        if confirms_end(armed, pid, now) {
                                            if let Some((_, _, created_at)) = me.end_armed.take()
                                                && !rf_win::dock::winops::end_pid(pid, created_at)
                                            {
                                                super::osd::failed("Could not end process", "The process exited or access was denied");
                                            }
                                        } else {
                                            me.end_armed = rf_win::dock::winops::process_created_at(pid)
                                                .map(|created_at| (pid, now, created_at));
                                        }
                                        cx.notify();
                                    }))
                                    .map(|d| {
                                        if asking {
                                            d.px(px(4.0)).text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(RED_RGB)).child("End?")
                                        } else {
                                            d.child(Icon::new(L::X).size(px(10.0)).text_color(Hsla { a: 0.65, ..fg }))
                                        }
                                    }),
                            )
                        })
                })),
        )
        .child(section_divider(sep))
        .child(
            v_flex()
                .w_full()
                .gap(px(4.5))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(Hsla { a: 0.62, ..fg }).child("GPU"))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(Hsla { a: 0.72, ..fg })
                                .child(if s.gpu_name.is_empty() { "Integrated".into() } else { s.gpu_name.chars().take(26).collect::<String>() }),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(ring_gauge(62.0, 4.4, vec![(f32::from(gpu_util.unwrap_or_default()) / 100.0, CYAN_RGB)], track, gpu_util.map_or_else(|| "?".into(), |util| format!("{util}%")), Some("GPU".into()), fg, 12.0, 8.0))
                        .child(ring_gauge(62.0, 4.4, vec![(f32::from(s.gpu_pct) / 100.0, CYAN_RGB)], track, format!("{}%", s.gpu_pct), Some("APP VRAM".into()), fg, 12.0, 8.0))
                        .child(ring_gauge(62.0, 4.4, vec![(gpu_tmp_frac, CYAN_RGB)], track, gpu_tmp_str, Some("TMP".into()), fg, 12.0, 8.0))
                        .child(ring_gauge(62.0, 4.4, vec![(fourth_frac, CYAN_RGB)], track, fourth_val, Some(fourth_lbl.into()), fg, 11.5, 8.0)),
                )
                .when(s.gpu_total_gb > 0.0, |d| d.child(kv_row("EasySpace VRAM budget", format!("{:.1} / {:.1} GB", s.gpu_used_gb, s.gpu_total_gb), fg))),
        )
        .child(section_divider(sep))
        .child(
            v_flex()
                .w_full()
                .gap(px(2.5))
                .child(kv_row("Busy cores (averages)", format!("{:.2}  {:.2}  {:.2}", s.load_avg[0], s.load_avg[1], s.load_avg[2]), fg))
                .child(kv_row("UPTIME", sysmon::format_uptime(s.uptime_secs), fg)),
        )
        .into_any_element()
}

fn render_memory_tab(s: &Snapshot, process_query: &str, fg: Hsla, track: Hsla, sep: Hsla) -> AnyElement {
    let total = s.ram_total_gb.max(0.1);
    let app_f = (s.ram_app_gb / total).clamp(0.0, 1.0);
    let kern_f = (s.ram_kernel_gb / total).clamp(0.0, 1.0);
    let cache_f = (s.ram_cached_gb / total).clamp(0.0, 1.0);
    let pressure_col = if s.ram_pressure_pct >= 80 { RED_RGB } else if s.ram_pressure_pct >= 60 { AMBER_RGB } else { CYAN_RGB };

    v_flex()
        .w_full()
        .flex_1()
        .gap(px(10.0))
        .child(
            h_flex()
                .w_full()
                .justify_around()
                .items_center()
                .py(px(6.0))
                .child(ring_gauge(
                    112.0,
                    8.0,
                    vec![(f32::from(s.ram_pressure_pct) / 100.0, pressure_col)],
                    track,
                    format!("{}%", s.ram_pressure_pct),
                    Some("COMMITTED".into()),
                    fg,
                    22.0,
                    9.0,
                ))
                .child(ring_gauge(
                    112.0,
                    8.0,
                    vec![(app_f, CYAN_RGB), (kern_f, RED_RGB), (cache_f, BLUE_RGB)],
                    track,
                    format!("{}%", s.ram_pct),
                    Some("MEMORY".into()),
                    fg,
                    22.0,
                    9.0,
                )),
        )
        .child(section_divider(sep))
        .child(
            v_flex()
                .w_full()
                .gap(px(5.0))
                .child(dot_kv_row(CYAN_RGB, "App", format!("{:.1} GB", s.ram_app_gb), fg))
                .child(dot_kv_row(RED_RGB, "Wired (Kernel)", format!("{:.1} GB", s.ram_kernel_gb), fg))
                .child(dot_kv_row(BLUE_RGB, "Cached", format!("{:.1} GB", s.ram_cached_gb), fg))
                .child(dot_kv_row(0x6B7280, "Free", format!("{:.1} GB", s.ram_free_gb), fg)),
        )
        .child(section_divider(sep))
        .child(
            v_flex()
                .w_full()
                .gap(px(4.5))
                .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(Hsla { a: 0.62, ..fg }).child("PROCESSES"))
                .children(s.top_mem_procs.iter().filter(|p| p.name.to_lowercase().contains(process_query)).take(if process_query.is_empty() { 5 } else { 20 }).map(|p| {
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(div().flex_1().overflow_hidden().text_size(px(11.5)).text_color(Hsla { a: 0.90, ..fg }).child(p.name.clone()))
                        .child(div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(fg).child(sysmon::format_bytes(p.mem_bytes)))
                })),
        )
        .child(section_divider(sep))
        .child(
            v_flex()
                .w_full()
                .gap(px(5.0))
                .child(kv_row("SWAP / PAGEFILE", format!("{:.1} / {:.1} GB", s.swap_used_gb, s.swap_total_gb), fg))
                .child(kv_row("DISK C:", format!("{:.0} / {:.0} GB ({}%)", s.disk_used_gb, s.disk_total_gb, s.disk_pct), fg)),
        )
        .into_any_element()
}

fn render_sensors_tab(s: &Snapshot, fahrenheit: bool, show_gpu_fan: bool, fg: Hsla, track: Hsla, sep: Hsla) -> AnyElement {
    let fans: Vec<_> = s.fan_rpms.iter().filter(|f| show_gpu_fan || f.name != "GPU Fan").take(12).collect();
    let cpu_t = s.cpu_temp_c.map_or_else(|| "--".into(), |t| format_temp(t, fahrenheit, false));
    let cpu_f = s.cpu_temp_c.map_or(0.0, |t| (t / 100.0).clamp(0.0, 1.0));
    let cpu_sub = s.cpu_ghz.map_or_else(|| "CPU".into(), |g| format!("{g:.2}GHz"));

    let gpu_t = s.gpu_temp_c.map_or_else(|| "--".into(), |t| format_temp(t, fahrenheit, false));
    let gpu_f = s.gpu_temp_c.map_or(0.0, |t| (t / 100.0).clamp(0.0, 1.0));
    let gpu_sub = s.gpu_ghz.map_or_else(|| format!("{}% app VRAM", s.gpu_pct), |g| format!("{g:.2}GHz"));
    let _fan_top = s.fan_rpms.first().map_or_else(|| "OFF".to_string(), |f| if f.value <= 0.5 { "OFF".into() } else if f.unit == "%" { format!("{:.0}%", f.value) } else { format!("{:.0}", f.value) });
    let _fan_f = s.fan_rpms.first().map_or(0.0, |f| if f.unit == "%" { (f.value / 100.0).clamp(0.0, 1.0) } else { (f.value / 5000.0).clamp(0.0, 1.0) });

    let b = &s.battery;

    div()
        .id("sensors-scroll-box")
        .w_full()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(
            v_flex()
                .w_full()
                .gap(px(7.0))
                .child(
                    h_flex()
                        .w_full()
                        .justify_around()
                        .items_center()
                        .py(px(2.0))
                        .child(ring_gauge(74.0, 4.8, vec![(cpu_f, CYAN_RGB)], track, cpu_t, Some(cpu_sub), fg, 14.5, 8.5))
                        .child(ring_gauge(74.0, 4.8, vec![(gpu_f, CYAN_RGB)], track, gpu_t, Some(gpu_sub), fg, 14.5, 8.5)),
                )
                .child(section_divider(sep))
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(3.5))
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(Hsla { a: 0.62, ..fg }).child("TEMPERATURE"))
                        .when(s.sensors.is_empty(), |d| {
                            d.child(div().text_size(px(11.0)).text_color(Hsla { a: 0.60, ..fg }).child("No ACPI thermal zones exposed"))
                        })
                        .children(s.sensors.iter().take(24).map(|sensor| {
                            let frac = (sensor.temp_c / 100.0).clamp(0.0, 1.0);
                            let col = sysmon::temp_color_rgb(sensor.temp_c);
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .child(div().text_size(px(11.0)).text_color(Hsla { a: 0.85, ..fg }).child(sensor.name.clone()))
                                .child(
                                    h_flex()
                                        .gap(px(6.0))
                                        .items_center()
                                        .child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(fg).child(format_temp(sensor.temp_c, fahrenheit, false)))
                                        .child(mini_ring(14.0, 2.2, frac, col, track)),
                                )
                        })),
                )
                .child(section_divider(sep))
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(3.0))
                        .when(!fans.is_empty(), |d| {
                            d.child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(Hsla { a: 0.62, ..fg }).child("FANS")).children(fans.iter().map(|f| {
                                h_flex()
                                    .w_full()
                                    .justify_between()
                                    .child(div().text_size(px(11.0)).text_color(Hsla { a: 0.85, ..fg }).child(f.name.clone()))
                                    .child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(fg).child(format!("{:.0} {}", f.value, f.unit)))
                            }))
                        })
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(Hsla { a: 0.62, ..fg }).child("AMPERAGE"))
                        .child(kv_row("Battery", if b.present { format!("{:+.0} mA", b.current_a * 1000.0) } else { "--".into() }, fg)),
                )
                .child(section_divider(sep))
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(3.0))
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(Hsla { a: 0.62, ..fg }).child("POWER"))
                        .when(s.power_rails.is_empty(), |d| d.child(kv_row("System", "--", fg)))
                        .children(s.power_rails.iter().map(|r| kv_row(r.name.clone(), format!("{:.1} {}", r.value, r.unit), fg))),
                )
                .child(section_divider(sep))
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(3.0))
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(Hsla { a: 0.62, ..fg }).child("VOLTAGE"))
                        .when(s.voltage_rails.is_empty(), |d| d.child(kv_row("Battery", "--", fg)))
                        .children(s.voltage_rails.iter().map(|r| kv_row(r.name.clone(), format!("{:.2} {}", r.value, r.unit), fg))),
                )
                .child(section_divider(sep))
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(3.0))
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(Hsla { a: 0.62, ..fg }).child("FREQUENCY"))
                        .child(kv_row("CPU Active", s.cpu_ghz.map_or_else(|| "--".into(), |g| format!("{g:.2} GHz")), fg))
                        .child(kv_row("CPU Max", s.cpu_max_ghz.map_or_else(|| "--".into(), |g| format!("{g:.2} GHz")), fg))
                        .when_some(s.gpu_ghz, |d, g| d.child(kv_row("Graphics", format!("{g:.2} GHz"), fg))),
                ),
        )
        .into_any_element()
}

fn tab_btn(
    id: &'static str,
    icon: L,
    label: &'static str,
    active: bool,
    fg: Hsla,
    hover_bg: Hsla,
    on_click: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let active_bg: Hsla = if active {
        Hsla { a: 0.20, ..rgb(CYAN_RGB).into() }
    } else {
        rgba(0x00000000).into()
    };
    let active_border: Hsla = if active {
        Hsla { a: 0.45, ..rgb(CYAN_RGB).into() }
    } else {
        rgba(0x00000000).into()
    };
    let icon_col: Hsla = if active { rgb(CYAN_RGB).into() } else { Hsla { a: 0.72, ..fg } };
    h_flex()
        .id(id)
        .flex_1()
        .h(px(27.0))
        .gap(px(4.5))
        .rounded(px(7.0))
        .bg(active_bg)
        .border_1()
        .border_color(active_border)
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(if active { active_bg } else { hover_bg }))
        .active(|s| s.opacity(super::motion::PRESS_OPACITY))
        .on_mouse_down(MouseButton::Left, on_click)
        .child(Icon::new(icon).size(px(12.5)).text_color(icon_col))
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                .text_color(icon_col)
                .child(label),
        )
}

impl Render for SysMonView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.open_spring.advance(Instant::now()) {
            window.request_animation_frame();
        }

        let open_t = self.open_spring.value.clamp(0.0, 1.0);
        let slide_y = (1.0 - open_t) * -7.0;

        let (emperor, emp_dark) = host::effective_panel_emperor(cx);
        let (pal, _) = host::frame_palette_raw(&self.island, window);
        let pal = if emperor { super::look::Palette { mix: if emp_dark { 0.0 } else { 1.0 } } } else { pal };
        let fallback = self.glass.as_ref().is_none_or(|g| g.fallback());
        let dark = if emperor { emp_dark } else { pal.mix < 0.5 };
        let bg = glass_watch::dock_panel_fill(dark, fallback);
        let track: Hsla = if emperor { rgba(0xD4AF3726).into() } else if dark { rgba(0xFFFFFF1C).into() } else { rgba(0x00000016).into() };
        let sep: Hsla = if emperor { rgba(0xD4AF3780).into() } else if dark { rgba(0xFFFFFF14).into() } else { rgba(0x00000012).into() };
        let chip_bg = pal.field_fill().hsla();
        let hover_bg = pal.hover_fill().hsla();
        let fg = pal.text().hsla();

        let s = &self.snap;
        let peak = s.peak_pct();
        let header_title = match self.tab {
            Tab::EasyBattery => "EasyBattery",
            _ => "EasyStats Menus",
        };
        let st_cfg = cx.try_global::<crate::settings::Settings>();
        let fahrenheit = st_cfg.is_some_and(|st| st.temp_unit_fahrenheit);
        let show_net = st_cfg.is_none_or(|st| st.dock_sysmon_net_speed);
        let show_fans = st_cfg.is_none_or(|st| st.dock_sysmon_gpu_fan);
        let allow_end = st_cfg.is_none_or(|st| st.dock_sysmon_end_task);
        let heat_guard_label = format!("Heat Guard {}", format_temp(HEAT_LIMIT_C, fahrenheit, true));
        let (badge_rgb, badge_label): (u32, String) = if self.heat_tripped {
            (RED_RGB, heat_guard_label)
        } else if self.top_up_force {
            (AMBER_RGB, "Top Up Force".into())
        } else if s.conservation.conservation_on {
            (GREEN_RGB, "Bypass 80%".into())
        } else {
            (sysmon::usage_color_rgb(peak), sysmon::usage_level_label(peak).into())
        };
        let mut badge_bg: Hsla = rgb(badge_rgb).into();
        badge_bg.a = 0.20;
        let badge_fg: Hsla = rgb(badge_rgb).into();

        let process_query = self.process_search.read(cx).value().trim().to_lowercase();
        let body = match self.tab {
            Tab::Combined => {
                let wake = cx.try_global::<host::WakeTimings>().map(|wake| {
                    let format_stage = |stage: Option<(Duration, Duration)>| {
                        stage.map_or_else(|| "pending".into(), |(end, run)| {
                            format!("{} ms after wake, {} ms UI", end.as_millis(), run.as_millis())
                        })
                    };
                    v_flex().gap(px(4.0)).p(px(8.0)).bg(track).rounded(px(7.0))
                        .child(div().text_xs().child(format!("Last wake #{}", wake.id)))
                        .child(kv_row("Layout", format_stage(wake.layout), fg))
                        .child(kv_row("Glass", format_stage(wake.glass), fg))
                });
                v_flex().gap(px(8.0))
                    .child(render_combined_tab(s, &self.cpu_history, fahrenheit, show_net, show_fans, fg, track, sep))
                    .children(wake)
                    .into_any_element()
            }
            Tab::Cpu => render_cpu_tab(s, &process_query, &self.cpu_history, fahrenheit, allow_end, fg, track, sep, self.end_armed, cx),
            Tab::Memory => render_memory_tab(s, &process_query, fg, track, sep),
            Tab::Sensors => render_sensors_tab(s, fahrenheit, show_fans, fg, track, sep),
            Tab::EasyBattery => super::easybattery_view::render(
                super::easybattery_view::BatteryViewState {
                    snap: s,
                    cpu_history: &self.cpu_history,
                    expanded: self.battery_flow_expanded,
                    details_open: self.battery_details_open,
                    awake_on: self.awake_on,
                    heat_protection: self.heat_protection,
                    heat_tripped: self.heat_tripped,
                    top_up_force: self.top_up_force,
                    fahrenheit,
                },
                fg,
                chip_bg,
                track,
                sep,
                dark,
                cx,
            ),
        };

        div()
            .id("sysmon-dialog-card")
            .size_full()
            .bg(bg)
            .when(emperor, |d| d.border_1().border_color(rgb(super::look::EMPEROR_GOLD)).rounded(px(14.0)))
            .child(
                v_flex()
                    .size_full()
                    .p(px(12.0))
                    .gap(px(8.0))
                    .opacity(open_t)
                    .mt(px(slide_y))
                    // Header (click status pill to jump directly to EasyBattery)
                    .child(
                        h_flex()
                            .w_full()
                            .flex_shrink_0()
                            .items_center()
                            .justify_between()
                            .child(
                                h_flex()
                                    .gap(px(7.0))
                                    .items_center()
                                    .child(div().w(px(7.5)).h(px(7.5)).rounded_full().bg(badge_fg))
                                    .child(div().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(header_title)),
                            )
                            .child(
                                h_flex()
                                    .id("easystats-header-badge")
                                    .px(px(8.0))
                                    .py(px(2.5))
                                    .gap(px(4.0))
                                    .rounded_full()
                                    .bg(badge_bg)
                                    .border_1()
                                    .border_color(Hsla { a: 0.40, ..badge_fg })
                                    .items_center()
                                    .cursor_pointer()
                                    .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|me, _, _, cx| {
                                            cx.stop_propagation();
                                            me.tab = Tab::EasyBattery;
                                            cx.notify();
                                        }),
                                    )
                                    .child(Icon::new(L::Activity).size(px(10.5)).text_color(badge_fg))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(badge_fg)
                                            .child(badge_label),
                                    ),
                            ),
                    )
                    // Pinned Top Segmented Tab Bar
                    .child(
                        h_flex()
                            .w_full()
                            .flex_shrink_0()
                            .p(px(3.0))
                            .gap(px(3.0))
                            .rounded(px(9.0))
                            .bg(chip_bg)
                            .border_1()
                            .border_color(sep)
                            .child(tab_btn(
                                "easystats-tab-combined",
                                L::Gauge,
                                "All",
                                self.tab == Tab::Combined,
                                fg,
                                hover_bg,
                                cx.listener(|me, _, _, cx| {
                                    cx.stop_propagation();
                                    me.tab = Tab::Combined;
                                    cx.notify();
                                }),
                            ))
                            .child(tab_btn(
                                "easystats-tab-cpu",
                                L::Cpu,
                                "CPU",
                                self.tab == Tab::Cpu,
                                fg,
                                hover_bg,
                                cx.listener(|me, _, _, cx| {
                                    cx.stop_propagation();
                                    me.tab = Tab::Cpu;
                                    cx.notify();
                                }),
                            ))
                            .child(tab_btn(
                                "easystats-tab-mem",
                                L::Layers,
                                "Memory",
                                self.tab == Tab::Memory,
                                fg,
                                hover_bg,
                                cx.listener(|me, _, _, cx| {
                                    cx.stop_propagation();
                                    me.tab = Tab::Memory;
                                    cx.notify();
                                }),
                            ))
                            .child(tab_btn(
                                "easystats-tab-sensors",
                                L::Thermometer,
                                "Sensors",
                                self.tab == Tab::Sensors,
                                fg,
                                hover_bg,
                                cx.listener(|me, _, _, cx| {
                                    cx.stop_propagation();
                                    me.tab = Tab::Sensors;
                                    cx.notify();
                                }),
                            ))
                            .child(tab_btn(
                                "easystats-tab-battery",
                                L::BatteryCharging,
                                "Battery",
                                self.tab == Tab::EasyBattery,
                                fg,
                                hover_bg,
                                cx.listener(|me, _, _, cx| {
                                    cx.stop_propagation();
                                    me.tab = Tab::EasyBattery;
                                    cx.notify();
                                }),
                            )),
                    )
                    // What the last battery action did, or why it could not
                    .when_some(self.status_note.clone().filter(|_| self.tab == Tab::EasyBattery), |d, note| {
                        d.child(div().w_full().flex_shrink_0().text_size(px(11.0)).text_color(Hsla { a: 0.80, ..fg }).child(note))
                    })
                    .when(matches!(self.tab, Tab::Cpu | Tab::Memory), |d| {
                        d.child(crate::text_menu::input(&self.process_search))
                    })
                    // Active Component View
                    .child(
                        div()
                            .id("stats-content")
                            .w_full()
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(super::motion::enter_tab(
                                body,
                                SharedString::from(format!("stats-tab-anim-{}", self.tab as usize)),
                                5.0,
                            )),
                    ),
            )
    }
}

#[cfg(test)]
mod heat_tests {
    use super::{HeatStep, heat_step};

    #[test]
    fn charging_pauses_when_hot_and_comes_back_when_cool() {
        assert_eq!(heat_step(Some(41.0), true, false, false, false), HeatStep::Pause);
        assert_eq!(heat_step(Some(39.0), true, false, true, true), HeatStep::Keep);
        assert_eq!(heat_step(Some(38.0), true, false, true, true), HeatStep::Resume);
        // the user's own charge limit is never taken off
        assert_eq!(heat_step(Some(20.0), true, false, true, false), HeatStep::Keep);
        // switched off, topped up or no sensor: a pause of ours is undone
        assert_eq!(heat_step(Some(45.0), false, false, true, true), HeatStep::Resume);
        assert_eq!(heat_step(Some(45.0), true, true, true, true), HeatStep::Resume);
        assert_eq!(heat_step(None, true, false, true, true), HeatStep::Resume);
        assert_eq!(heat_step(Some(45.0), false, false, false, false), HeatStep::Keep);
    }
}

#[cfg(test)]
mod end_confirm_tests {
    use super::{Duration, Instant, confirms_end};

    #[test]
    fn a_program_is_ended_only_on_a_second_click_that_is_not_a_double_click() {
        let at = Instant::now();
        let later = |ms| at + Duration::from_millis(ms);
        assert!(!confirms_end(None, 100, at));
        assert!(!confirms_end(Some((100, at)), 100, later(150)));
        assert!(confirms_end(Some((100, at)), 100, later(1000)));
        assert!(!confirms_end(Some((100, at)), 200, later(1000)));
        assert!(!confirms_end(Some((100, at)), 100, later(5000)));
    }
}
