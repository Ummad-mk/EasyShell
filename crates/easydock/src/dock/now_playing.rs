//! EasyBar's Now Playing dialog: centered pill in EasyBar opens a dedicated rich media control card styled identically to Control
//! Centre & Start Menu (`PopupGlass::start_dock_panel`, `glass_watch::dock_panel_fill`, `crate::theme::RADIUS`, Emperor gold outline).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;
use rf_win::dock::panel as geo;
use rf_win::sysstatus::audio;
use rf_win::sysstatus::media::{self, RepeatMode, Transport};
use rf_win::sysstatus::player;
use rf_win::sysstatus::spectrum::{self, SpectrumTap};

use super::backdrop::IslandGlass;
use super::host::{self, Kind, MonId};
use super::np_model;
use super::popup_win;
use super::split_motion::SpringTrack;
use crate::glass_watch::{self, PopupGlass};
use crate::t;

/// The pill on the bar (logical px): fixed width so switching tracks never shifts EasyBar controls.
pub const PILL_W: f32 = 248.0;
pub const PILL_H: f32 = 22.0;
const CARD_W: f32 = 420.0;
const CARD_H: f32 = 352.0;
const CARD_PAD: f32 = 16.0;
const COVER: f32 = 132.0;
const VOL_BAR_W: f32 = 96.0;
const VOL_PCT_W: f32 = 30.0;
const WATCH_EVERY: Duration = Duration::from_millis(45);
const CLOSE_MS: u64 = 140;

struct NpHost {
    handle: Option<WindowHandle<NpView>>,
    hwnd: isize,
    mon: MonId,
    card_rect: Rect,
    pill_rect: Rect,
    shown: bool,
    serial: u64,
    watch: Option<Task<()>>,
}
impl Global for NpHost {}

fn host_mut(cx: &mut App) -> &mut NpHost {
    if !cx.has_global::<NpHost>() {
        cx.set_global(NpHost {
            handle: None,
            hwnd: 0,
            mon: MonId::HOME,
            card_rect: Rect::new(0, 0, 0, 0),
            pill_rect: Rect::new(0, 0, 0, 0),
            shown: false,
            serial: 0,
            watch: None,
        });
    }
    cx.global_mut::<NpHost>()
}

pub fn is_open(cx: &App) -> bool {
    cx.try_global::<NpHost>().is_some_and(|h| h.shown)
}

pub fn window_ids(cx: &App) -> Vec<WindowId> {
    cx.try_global::<NpHost>().and_then(|h| h.handle).map(|h| vec![h.window_id()]).unwrap_or_default()
}

/// The pill was clicked: opens or dismisses the Now Playing popup card.
pub fn toggle(mon: MonId, cx: &mut App) {
    if is_open(cx) {
        hide(cx);
    } else if has_active_media(cx) {
        show(mon, cx);
    }
}

/// True when SMTC currently has an actively playing session (never shown when paused/idle).
pub fn has_active_media(cx: &App) -> bool {
    cx.try_global::<super::sysstate::SysState>()
        .and_then(|s| s.media.as_ref())
        .and_then(|m| m.session.as_ref())
        .is_some_and(|s| !s.title.trim().is_empty())
}

/// Dismisses the popup when there is no track any more (the player was closed).
pub fn dismiss_if_idle(cx: &mut App) {
    if is_open(cx) && !has_active_media(cx) {
        hide(cx);
    }
}

pub fn hide(cx: &mut App) {
    let Some(h) = cx.try_global::<NpHost>() else { return };
    if !h.shown {
        return;
    }
    let (hwnd, handle) = (h.hwnd, h.handle);
    let host = host_mut(cx);
    host.shown = false;
    host.watch = None;
    host.serial += 1;
    let serial = host.serial;
    if let Some(handle) = handle {
        let _ = handle.update(cx, |v, window, cx| {
            v.close(cx);
            window.refresh();
        });
    }
    if hwnd != 0 {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_millis(CLOSE_MS)).await;
            cx.update(|cx| {
                if cx.try_global::<NpHost>().is_some_and(|h| h.serial == serial && !h.shown) {
                    if let Some(handle) = cx.try_global::<NpHost>().and_then(|h| h.handle) {
                        let _ = handle.update(cx, |v, _, _| v.release_glass());
                    }
                    host::on_message_loop(cx, move || geo::hide(hwnd));
                }
            });
        })
        .detach();
    }
}

/// Unused for a while (`popup_win`): the window goes until the next click.
fn free(_: isize, cx: &mut App) {
    if !cx.try_global::<NpHost>().is_some_and(|h| !h.shown) {
        return;
    }
    let host = host_mut(cx);
    host.hwnd = 0;
    if let Some(handle) = host.handle.take() {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

/// Opens the card at the right end of this monitor's bar (also asked for from the control centre).
pub(super) fn show(mon: MonId, cx: &mut App) {
    let Some(glass) = host::visible_glass_rect_on(mon, Kind::Right, cx) else { return };
    let Some((scale, work)) = host::work_on(mon, cx) else { return };
    let island_glass = host::island_glass(Kind::Right, cx).unwrap_or_else(|| Rc::new(RefCell::new(IslandGlass::new())));

    let (cw, ch) = ((CARD_W * scale).round() as i32, (CARD_H * scale).round() as i32);
    let (pw, ph) = ((PILL_W * scale).round() as i32, (PILL_H * scale).round() as i32);
    let gap = (8.0 * scale).round() as i32;
    let centre = glass.left + glass.width() / 2;
    // under a bar at the top it is centred on the button; with the bar on another edge it opens inward from that edge
    let card = match host::dock_edge(cx) {
        rf_win::dock::layout::DockEdge::Top => {
            let left = (centre - cw / 2).clamp(work.left + gap, (work.right - gap - cw).max(work.left));
            let top = (glass.bottom + gap).min((work.bottom - gap - ch).max(work.top));
            Rect::from_xywh(left, top, cw.max(1), ch.max(1))
        }
        edge => geo::place_on_edge(glass, (CARD_W, CARD_H), scale, geo::Side::Right, work, edge),
    };
    let pill = Rect::from_xywh(centre - pw / 2, glass.top + (glass.height() - ph) / 2, pw, ph);

    let handle = match host_mut(cx).handle {
        Some(h) => h,
        None => {
            let display = cx.primary_display().map(|d| d.id());
            let ig = island_glass.clone();
            let Some(h) = popup_win::open_hidden(
                (CARD_W, CARD_H),
                display,
                card,
                scale,
                hide,
                free,
                move |window, cx| {
                    let hwnd = crate::look::window::hwnd_of(window);
                    let _ = island::make_popup(hwnd);
                    cx.observe_global::<super::sysstate::SysState>(NpView::heard).detach();
                    NpView::new(hwnd, ig, cx.focus_handle())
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
    {
        let st = host_mut(cx);
        st.shown = true;
        st.mon = mon;
        st.card_rect = card;
        st.pill_rect = pill;
        st.serial += 1;
    }

    let (emp, emp_dark) = super::host::effective_panel_emperor(cx);
    let _ = handle.update(cx, |v, window, cx| {
        v.island = island_glass;
        let dark = if emp { emp_dark } else { v.island.borrow().dark() };
        v.open(dark, cx);
        window.focus(&v.focus, cx);
        window.refresh();
    });
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            island::place(hwnd, card);
            island::set_visible(hwnd, true);
            island::raise(hwnd);
        });
    }

    let watch = cx.spawn(async move |cx| {
        let mut was_down = geo::any_button_down();
        loop {
            cx.background_executor().timer(WATCH_EVERY).await;
            if rf_win::power_lifecycle::is_suspended() {
                rf_win::power_lifecycle::resumed().await;
                continue;
            }
            let keep = cx.update(|cx| {
                let Some((shown, card, pill)) = cx.try_global::<NpHost>().map(|h| (h.shown, h.card_rect, h.pill_rect)) else { return false };
                if !shown {
                    return false;
                }
                let down = geo::any_button_down();
                let outside = geo::cursor().is_some_and(|c| geo::outside_click(was_down, down, c, card, pill));
                was_down = down;
                if outside {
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
    host_mut(cx).watch = Some(watch);
}

/// Lets go of a cover that is shown no more: GPUI keeps an uploaded picture in each window's sprite atlas until it is told to drop
/// it, so memory grew with every track. (Put off to after this draw: the frame on screen may still use the picture.)
pub(super) fn release_art(old: Option<(u64, Arc<RenderImage>)>, cx: &mut App) {
    if let Some((_, img)) = old {
        cx.defer(move |cx| cx.drop_image(img, None));
    }
}

fn art_image(a: &media::Artwork) -> Option<Arc<RenderImage>> {
    let buf = image::RgbaImage::from_raw(a.size, a.size, a.bgra.clone())?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
}

/// How far an arrow key or one notch of the wheel moves the track, ms.
const SEEK_STEP: i64 = 5_000;

/// What a key does on the card.
#[derive(Clone, Copy, Debug, PartialEq)]
enum CardKey {
    PlayPause,
    /// Move the track by this many ms.
    Seek(i64),
    /// Move the volume slider by this much (the slider runs from 0 to 1).
    Volume(f32),
    Close,
}

fn card_key(key: &str) -> Option<CardKey> {
    match key {
        "space" => Some(CardKey::PlayPause),
        "left" => Some(CardKey::Seek(-SEEK_STEP)),
        "right" => Some(CardKey::Seek(SEEK_STEP)),
        "up" => Some(CardKey::Volume(0.05)),
        "down" => Some(CardKey::Volume(-0.05)),
        "escape" => Some(CardKey::Close),
        _ => None,
    }
}

/// The place `by` ms from `from`, inside a track of `total` ms.
fn seek_to(from: u64, by: i64, total: u64) -> u64 {
    from.saturating_add_signed(by).min(total)
}

/// A list opened over the card.
#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Output,
    Timer,
}

/// The sleep timer. It runs on with the card shut, so it is not the card's.
struct SleepTimer {
    kind: np_model::Sleep,
    until: Instant,
    /// The track it was set on.
    track: String,
    _task: Task<()>,
}
impl Global for SleepTimer {}

fn track_key(cx: &App) -> String {
    cx.try_global::<super::sysstate::SysState>()
        .and_then(|s| s.media.as_ref()?.session.as_ref())
        .map(|s| format!("{}\n{}", s.title, s.artist))
        .unwrap_or_default()
}

/// Sets the sleep timer, or takes it off.
fn set_sleep(kind: Option<np_model::Sleep>, cx: &mut App) {
    let Some(kind) = kind else {
        if cx.has_global::<SleepTimer>() {
            cx.remove_global::<SleepTimer>();
        }
        return;
    };
    let minutes = match kind {
        np_model::Sleep::Minutes(m) => m,
        np_model::Sleep::EndOfTrack => 0,
    };
    let task = cx.spawn(async move |cx| loop {
        cx.background_executor().timer(Duration::from_millis(500)).await;
        let done = cx.update(|cx| {
            let Some((until, set_on)) = cx.try_global::<SleepTimer>().map(|t| (t.until, t.track.clone())) else { return true };
            let media = cx.try_global::<super::sysstate::SysState>().and_then(|s| s.media.as_ref());
            let playing = media.and_then(|m| m.session.as_ref()).is_some_and(|s| s.playing);
            let remaining = media.and_then(|m| m.timeline).map(|t| t.duration_ms.saturating_sub(t.position_at(Instant::now(), playing)));
            let due = np_model::sleep_due(kind, until.saturating_duration_since(Instant::now()), track_key(cx) != set_on, remaining);
            if due {
                if playing {
                    super::sysstate::media_transport(Transport::PlayPause, cx);
                }
                cx.remove_global::<SleepTimer>();
            }
            due
        });
        if done {
            break;
        }
    });
    let until = Instant::now() + Duration::from_secs(u64::from(minutes) * 60);
    let track = track_key(cx);
    cx.set_global(SleepTimer { kind, until, track, _task: task });
}

/// The program the card shows.
fn shown_player(cx: &App) -> String {
    cx.try_global::<super::sysstate::SysState>().and_then(|s| s.media.as_ref()).map(|m| m.source_id.clone()).unwrap_or_default()
}

struct NpView {
    focus: FocusHandle,
    hwnd: isize,
    island: Rc<RefCell<IslandGlass>>,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    spring: SpringTrack,
    spring_gen: u32,
    t0: Instant,
    open: bool,
    art: Option<(u64, Arc<RenderImage>)>,
    /// The colour of that cover, when it has one (see [`np_model::cover_tint`]).
    tint: Option<np_model::Rgb>,
    shuffle_ui: bool,
    repeat_ui: RepeatMode,
    tick: Option<Task<()>>,
    spectrum: Option<SpectrumTap>,
    /// The track line: what of the song has been heard, the place a drag is at, the place under the pointer, and the place just
    /// sought (shown until the player says it is there).
    heard: np_model::Heard,
    scrub: Option<f32>,
    hover: Option<f32>,
    sought: Option<(f32, Instant)>,
    /// The movements: the cover settling on a pause, the next cover and title coming in, the colour changing over.
    settle: np_model::Tween,
    slide: np_model::Tween,
    text_in: np_model::Tween,
    fade: np_model::Tween,
    tint_was: Option<np_model::Rgb>,
    leaving: Option<(u64, Arc<RenderImage>)>,
    /// Which way the last skip on the card went (1: next, -1: previous), and when.
    skip: Option<(f32, Instant)>,
    track: String,
    /// Just opened: what is there is drawn as it is, with nothing coming in.
    fresh: bool,
    /// The shown player's own level in Windows' mixer: (its id, 0 to 1, muted). `None`: it has no entry there, and the slider
    /// works the system's volume.
    level: Option<(String, f32, bool)>,
    /// Watches that level while the card is open.
    mixer: Option<Task<()>>,
    /// A level being written, and the one that waits behind it.
    writing: bool,
    next_level: Option<(String, f32)>,
    /// The volume slider is being dragged.
    sliding: bool,
    /// Where the volume slider was last drawn (left edge and width, in the window).
    slider: Rc<std::cell::Cell<(f32, f32)>>,
    menu: Option<Menu>,
    /// The sound and the track as the card last heard of them (see [`NpView::heard`]).
    seen: Option<(Option<media::MediaSnapshot>, Option<rf_win::sysstatus::audio::AudioSnapshot>)>,
}

impl NpView {
    fn new(hwnd: isize, island: Rc<RefCell<IslandGlass>>, focus: FocusHandle) -> Self {
        NpView {
            focus,
            hwnd,
            island,
            popup: None,
            _watch: None,
            spring: SpringTrack::settled(0.0),
            spring_gen: 0,
            t0: Instant::now(),
            open: false,
            art: None,
            tint: None,
            shuffle_ui: false,
            repeat_ui: RepeatMode::Off,
            tick: None,
            spectrum: None,
            heard: Default::default(),
            scrub: None,
            hover: None,
            sought: None,
            settle: np_model::Tween::still(1.0),
            slide: np_model::Tween::still(1.0),
            text_in: np_model::Tween::still(1.0),
            fade: np_model::Tween::still(1.0),
            tint_was: None,
            leaving: None,
            skip: None,
            track: String::new(),
            fresh: true,
            level: None,
            mixer: None,
            writing: false,
            next_level: None,
            sliding: false,
            slider: Default::default(),
            menu: None,
            seen: None,
        }
    }

    fn now_ms(&self) -> u64 {
        self.t0.elapsed().as_millis() as u64
    }

    /// The system status changed: draw again if it is something the card shows.
    fn heard(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        let seen = cx.try_global::<super::sysstate::SysState>().map(|s| (s.media.clone(), s.audio.clone()));
        if self.seen != seen {
            self.seen = seen;
            cx.notify();
        }
    }

    /// The button came up after a drag on the track line: seek there.
    fn let_go(&mut self, total_ms: u64, cx: &mut Context<Self>) {
        self.sliding = false;
        let Some(to) = self.scrub.take() else { return };
        super::sysstate::media_seek((to as f64 * total_ms as f64) as u64, cx);
        self.sought = Some((to, Instant::now()));
        cx.notify();
    }

    /// The slider was moved to `to`: the player's own level when it has one, else the system's.
    fn set_level(&mut self, to: f32, cx: &mut Context<Self>) {
        let to = to.clamp(0.0, 1.0);
        match &mut self.level {
            Some((id, level, muted)) => {
                (*level, *muted) = (to, *muted && to <= 0.0);
                self.next_level = Some((id.clone(), to));
                self.write_level(cx);
            }
            None => {
                if to > 0.01 {
                    audio::set_muted(false);
                }
                audio::set_volume(to);
            }
        }
        cx.notify();
    }

    /// One write at a time: a drag asks far more often than the mixer answers, and only the latest level matters.
    fn write_level(&mut self, cx: &mut Context<Self>) {
        if self.writing {
            return;
        }
        let Some((id, level)) = self.next_level.take() else { return };
        self.writing = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().spawn(async move { player::set_volume(&id, level) }).await;
            let _ = this.update(cx, |v, cx| {
                v.writing = false;
                v.write_level(cx);
            });
        })
        .detach();
    }

    fn toggle_mute(&mut self, system_muted: bool, cx: &mut Context<Self>) {
        match &mut self.level {
            Some((id, _, muted)) => {
                *muted = !*muted;
                let (id, muted) = (id.clone(), *muted);
                cx.background_executor().spawn(async move { player::set_muted(&id, muted) }).detach();
            }
            None => audio::set_muted(!system_muted),
        }
        cx.notify();
    }

    fn release_glass(&mut self) {
        self._watch = None;
        self.popup = None;
        self.spectrum = None;
    }

    fn open(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.open = true;
        self.fresh = true;
        self.menu = None;
        self.mixer = Some(cx.spawn(async move |this, cx| loop {
            let Ok(Some(id)) = this.update(cx, |v, cx| v.open.then(|| shown_player(cx))) else { break };
            let ask = id.clone();
            let found = cx.background_executor().spawn(async move { player::volume(&ask) }).await;
            let level = found.map(|(level, muted)| (id, level, muted));
            if this.update(cx, |v, cx| {
                if !v.sliding && !v.writing && v.level != level {
                    v.level = level;
                    cx.notify();
                }
            })
            .is_err()
            {
                break;
            }
            cx.background_executor().timer(Duration::from_secs(1)).await;
        }));
        if self.spectrum.is_none() {
            self.spectrum = Some(SpectrumTap::start());
        }
        if self.popup.is_none() && self.hwnd != 0 {
            self.popup = Some(PopupGlass::start_dock_panel(self.hwnd, dark));
            self._watch = Some(glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
        }
        let now = self.now_ms();
        let (g, _, _) = self.spring.retarget(1.0, 220.0, 0.08, crate::settings::animations(), now);
        self.spring_gen = g;
        self.tick = Some(cx.spawn(async move |this, cx| loop {
            let wait = rf_win::power_lifecycle::tier_duration(
                Duration::from_millis(33),
                Duration::from_millis(66),
                Duration::from_millis(120),
            );
            cx.background_executor().timer(wait).await;
            if rf_win::power_lifecycle::is_suspended() {
                rf_win::power_lifecycle::resumed().await;
                cx.background_executor().timer(Duration::from_millis(500)).await;
                continue;
            }
            if !matches!(this.update(cx, |v, cx| {
                // only a playing track moves; a paused one is drawn when something is heard (see `heard`)
                let playing = cx.try_global::<super::sysstate::SysState>().and_then(|s| s.media.as_ref()?.session.as_ref()).is_some_and(|s| s.playing);
                if v.open && playing {
                    cx.notify();
                }
                v.open
            }), Ok(true)) {
                break;
            }
        }));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        (self.scrub, self.hover, self.sought) = (None, None, None);
        (self.menu, self.mixer, self.sliding) = (None, None, false);
        self.tick = None;
        self.spectrum = None;
        let now = self.now_ms();
        let (g, _, _) = self.spring.retarget(0.0, 140.0, 0.0, crate::settings::animations(), now);
        self.spring_gen = g;
        cx.notify();
    }
}

fn control_btn(
    id: &'static str,
    icon: L,
    size: f32,
    glyph: f32,
    fg: Hsla,
    bg: Hsla,
    hover: Hsla,
    border: Option<Hsla>,
    enabled: bool,
    on: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(bg)
        .when_some(border, |d, b| d.border_1().border_color(b))
        // (greyed and dead when the player cannot do it)
        .when(!enabled, |d| d.opacity(0.35))
        .when(enabled, |d| {
            d.cursor_pointer().hover(move |s| s.bg(hover)).on_mouse_down(MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                on(cx);
            })
        })
        .child(Icon::new(icon).size(px(glyph)).text_color(fg))
}

fn shuffle_vector(color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let ox = f32::from(bounds.origin.x) + 1.5;
            let oy = f32::from(bounds.origin.y) + 2.5;
            let w = f32::from(bounds.size.width) - 3.0;
            let h = f32::from(bounds.size.height) - 5.0;
            // Crossing paths + crisp arrowheads
            let mut a = PathBuilder::stroke(px(1.4));
            a.move_to(point(px(ox), px(oy + h)));
            a.line_to(point(px(ox + w * 0.28), px(oy + h)));
            a.line_to(point(px(ox + w * 0.62), px(oy)));
            a.line_to(point(px(ox + w), px(oy)));
            let mut b = PathBuilder::stroke(px(1.4));
            b.move_to(point(px(ox), px(oy)));
            b.line_to(point(px(ox + w * 0.28), px(oy)));
            b.line_to(point(px(ox + w * 0.62), px(oy + h)));
            b.line_to(point(px(ox + w), px(oy + h)));
            let mut ah1 = PathBuilder::stroke(px(1.4));
            ah1.move_to(point(px(ox + w - 2.6), px(oy - 2.2)));
            ah1.line_to(point(px(ox + w), px(oy)));
            ah1.line_to(point(px(ox + w - 2.6), px(oy + 2.2)));
            let mut ah2 = PathBuilder::stroke(px(1.4));
            ah2.move_to(point(px(ox + w - 2.6), px(oy + h - 2.2)));
            ah2.line_to(point(px(ox + w), px(oy + h)));
            ah2.line_to(point(px(ox + w - 2.6), px(oy + h + 2.2)));
            for pb in [a, b, ah1, ah2] {
                if let Ok(p) = pb.build() {
                    window.paint_path(p, color);
                }
            }
        },
    )
    .size(px(14.0))
}

fn repeat_vector(color: Hsla, one: bool) -> impl IntoElement {
    div()
        .relative()
        .size(px(14.0))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let ox = f32::from(bounds.origin.x) + 1.5;
                    let oy = f32::from(bounds.origin.y) + 2.5;
                    let w = f32::from(bounds.size.width) - 3.0;
                    let h = f32::from(bounds.size.height) - 5.0;
                    let mut top_arc = PathBuilder::stroke(px(1.4));
                    top_arc.move_to(point(px(ox), px(oy + h * 0.45)));
                    top_arc.line_to(point(px(ox), px(oy)));
                    top_arc.line_to(point(px(ox + w), px(oy)));
                    let mut bot_arc = PathBuilder::stroke(px(1.4));
                    bot_arc.move_to(point(px(ox + w), px(oy + h * 0.55)));
                    bot_arc.line_to(point(px(ox + w), px(oy + h)));
                    bot_arc.line_to(point(px(ox), px(oy + h)));
                    let mut ah_top = PathBuilder::stroke(px(1.4));
                    ah_top.move_to(point(px(ox + w - 2.6), px(oy - 2.1)));
                    ah_top.line_to(point(px(ox + w), px(oy)));
                    ah_top.line_to(point(px(ox + w - 2.6), px(oy + 2.1)));
                    let mut ah_bot = PathBuilder::stroke(px(1.4));
                    ah_bot.move_to(point(px(ox + 2.6), px(oy + h - 2.1)));
                    ah_bot.line_to(point(px(ox), px(oy + h)));
                    ah_bot.line_to(point(px(ox + 2.6), px(oy + h + 2.1)));
                    for pb in [top_arc, bot_arc, ah_top, ah_bot] {
                        if let Ok(p) = pb.build() {
                            window.paint_path(p, color);
                        }
                    }
                },
            )
            .size_full(),
        )
        .when(one, |d| {
            d.child(
                div()
                    .absolute()
                    .right(px(-2.0))
                    .top(px(-2.0))
                    .size(px(9.5))
                    .rounded_full()
                    .bg(color)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0x09090B))
                    .child("1"),
            )
        })
}

fn skip_step_btn(
    id: &'static str,
    label: &'static str,
    fg: Hsla,
    hover: Hsla,
    enabled: bool,
    on: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(40.0))
        .px(px(6.0))
        .rounded_full()
        .bg(Hsla::transparent_black())
        .flex()
        .items_center()
        .justify_center()
        .when(!enabled, |d| d.opacity(0.35))
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .when(enabled, |d| {
            d.cursor_pointer().hover(move |s| s.bg(hover)).on_mouse_down(MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                on(cx);
            })
        })
        .child(label)
}

impl Render for NpView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = self.now_ms();
        if self.spring.tick(self.spring_gen, now) == Some(false) {
            window.request_animation_frame();
        }
        let t = self.spring.value.clamp(0.0, 1.0);
        if t <= 0.001 && !self.open {
            return div().size_full().into_any_element();
        }

        // Full 8-theme palette & glass computation matching Control Centre & EasyBar
        let theme_pref = super::host::effective_panel_theme(cx);
        let opacity = super::host::effective_panel_opacity(cx);
        let (emperor, emp_dark) = super::host::effective_panel_emperor(cx);
        let (pal, _) = host::frame_palette_raw(&self.island, window);
        let pal = match theme_pref {
            crate::settings::ThemePref::Light | crate::settings::ThemePref::Emperor => super::look::Palette { mix: 1.0 },
            crate::settings::ThemePref::Dark | crate::settings::ThemePref::Black | crate::settings::ThemePref::EmperorDark => super::look::Palette { mix: 0.0 },
            _ => if emperor {
                super::look::Palette { mix: if emp_dark { 0.0 } else { 1.0 } }
            } else {
                pal
            },
        };
        let dark = match theme_pref {
            crate::settings::ThemePref::Light | crate::settings::ThemePref::Emperor => false,
            crate::settings::ThemePref::Dark | crate::settings::ThemePref::Black | crate::settings::ThemePref::EmperorDark => true,
            _ => if emperor { emp_dark } else { pal.mix < 0.5 },
        };
        let theme = match theme_pref {
            crate::settings::ThemePref::Emperor => crate::theme::Palette::emperor(),
            crate::settings::ThemePref::EmperorDark => crate::theme::Palette::emperor_dark(),
            crate::settings::ThemePref::Black => crate::theme::Palette::black(),
            crate::settings::ThemePref::Light => crate::theme::Palette::light(),
            crate::settings::ThemePref::Dark => crate::theme::Palette::dark(),
            crate::settings::ThemePref::Translucent => crate::theme::Palette::translucent(dark, opacity),
            crate::settings::ThemePref::Acrylic => crate::theme::Palette::acrylic(dark, opacity),
            crate::settings::ThemePref::System => {
                if dark { crate::theme::Palette::dark() } else { crate::theme::Palette::light() }
            }
        };
        let fallback = self.popup.as_ref().is_none_or(|g| g.fallback());
        let card_bg: Hsla = match theme_pref {
            crate::settings::ThemePref::Black => gpui_kit::rgb(0x000000).into(),
            crate::settings::ThemePref::Emperor => gpui_kit::rgb(0xFFFFFF).into(),
            crate::settings::ThemePref::EmperorDark => gpui_kit::rgb(0x09090B).into(),
            _ => glass_watch::dock_panel_fill(dark, fallback),
        };
        let gold: Hsla = gpui_kit::rgb(super::look::EMPEROR_GOLD).into();
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let hover = pal.hover_fill().hsla();
        let field_surface = pal.field_fill().hsla();
        let card_surface: Hsla = if dark { rgba(0xFFFFFF0B).into() } else { rgba(0x00000008).into() };
        let sep = if emperor {
            Hsla { a: 0.45, ..gold }
        } else if theme_pref == crate::settings::ThemePref::Black {
            rgba(0xFFFFFF22).into()
        } else {
            pal.separator().hsla()
        };
        let sep_soft = Hsla { a: (sep.a * 0.55).clamp(0.06, 0.28), ..sep };
        let accent: Hsla = if emperor { gold } else { theme.accent };
        let accent_fg: Hsla = if emperor {
            if emp_dark { gpui_kit::rgb(0x09090B).into() } else { gpui_kit::rgb(0xFFFFFF).into() }
        } else {
            theme.accent_text
        };

        let sys = cx.try_global::<super::sysstate::SysState>();
        let media_snap = sys.and_then(|s| s.media.clone()).unwrap_or_default();
        let (session, timeline) = (media_snap.session, media_snap.timeline);
        let (players, source_id) = (media_snap.players, media_snap.source_id);
        let sound = sys.and_then(|s| s.audio.clone());
        let playing = session.as_ref().is_some_and(|s| s.playing);

        let clock = Instant::now();
        let ms = |ms: u32| if crate::settings::animations() && !self.fresh { ms } else { 0 };
        let way = self.skip.filter(|(_, when)| when.elapsed() < Duration::from_secs(3)).map_or(1.0, |(way, _)| way);
        if let Some(a) = session.as_ref().and_then(|s| s.artwork.as_ref()) {
            if self.art.as_ref().map(|(id, _)| *id) != Some(a.id) {
                let new = art_image(a).map(|img| (a.id, img));
                release_art(std::mem::replace(&mut self.leaving, std::mem::replace(&mut self.art, new)), cx);
                self.slide.run(0.0, 1.0, ms(280), clock);
                self.tint_was = std::mem::replace(&mut self.tint, np_model::cover_tint(&a.bgra));
                self.fade.run(0.0, 1.0, ms(400), clock);
            }
        } else {
            release_art(self.art.take(), cx);
            (self.tint, self.tint_was) = (None, None);
        }
        if !self.slide.running(clock) {
            release_art(self.leaving.take(), cx);
        }

        let elapsed = timeline.map(|tl| tl.position_at(Instant::now(), playing));
        let total = timeline.map(|tl| tl.duration_ms);
        let frac = timeline.map_or(0.0, |tl| tl.fraction_at(Instant::now(), playing)).clamp(0.0, 1.0);

        let (title, artist, album, app, rate) = session.as_ref().map_or(
            (
                String::from("Nothing playing"),
                String::from("Play music or video to control playback"),
                String::new(),
                String::from("Media"),
                None,
            ),
            |s| {
                let app_name = if s.app.trim().is_empty() { String::from("Media") } else { s.app.clone() };
                (s.title.clone(), s.artist.clone(), s.album.clone(), app_name, s.playback_rate)
            },
        );
        let has_track = session.as_ref().is_some_and(|s| !s.title.trim().is_empty());
        let can_prev = session.as_ref().is_some_and(|s| s.can_previous);
        let can_next = session.as_ref().is_some_and(|s| s.can_next);
        let can_shuffle = session.as_ref().is_some_and(|s| s.can_shuffle);
        let can_repeat = session.as_ref().is_some_and(|s| s.can_repeat);
        let can_seek = session.as_ref().is_some_and(|s| s.can_seek) || total.is_some_and(|d| d > 0);
        let shuffle_on = session.as_ref().and_then(|s| s.shuffle).unwrap_or(self.shuffle_ui);
        let repeat_mode = session.as_ref().and_then(|s| s.repeat).unwrap_or(self.repeat_ui);
        let art = self.art.as_ref().map(|(_, img)| img.clone());

        let scrub_on = cx.try_global::<crate::settings::Settings>().is_none_or(|st| st.dock_media_scrub);
        let audio_snap = sound.or_else(audio::snapshot);
        // the player's own level while it has one (the number the mixer shows for it), else the system's
        let own = self.level.as_ref().filter(|l| l.0 == source_id);
        let system_muted = audio_snap.as_ref().is_some_and(|a| a.muted);
        let is_muted = own.map_or(system_muted, |l| l.2);
        let vol_frac = if is_muted { 0.0 } else { own.map_or_else(|| audio_snap.as_ref().map_or(0.0, |a| audio::volume_to_slider(a.volume)), |l| l.1) };
        let vol_pct = if is_muted { 0 } else { own.map_or_else(|| audio_snap.as_ref().map_or(0, |a| audio::percent(a.volume)), |l| (l.1 * 100.0).round() as u8) };
        let out_dev = audio_snap
            .as_ref()
            .map(|a| a.device.trim())
            .filter(|d| !d.is_empty())
            .unwrap_or("Output Audio")
            .to_string();

        // the cover's own colour, except where the theme is gold; from one cover to the next it changes over
        let hsla = |c: np_model::Rgb| Hsla::from(Rgba { r: c[0], g: c[1], b: c[2], a: 1.0 });
        let (accent, accent_fg) = if emperor || (self.tint.is_none() && self.tint_was.is_none()) {
            (accent, accent_fg)
        } else {
            let card = if dark { [22.0, 24.0, 31.0] } else { [248.0, 249.0, 251.0] }.map(|v| v / 255.0);
            let themed = Rgba::from(accent);
            let of = |tint: Option<np_model::Rgb>| tint.map_or([themed.r, themed.g, themed.b], |t| np_model::readable(t, card));
            let (from, to, k) = (of(self.tint_was), of(self.tint), self.fade.at(clock));
            let now = [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * k);
            (hsla(now), hsla(np_model::on(now)))
        };

        let cover = div()
            .size(px(COVER))
            .flex_shrink_0()
            .rounded(px(8.0))
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .when(art.is_none(), |d| d.bg(field_surface).child(Icon::new(L::Music).size(px(40.0)).text_color(accent)));
        // paused, the picture sits a little smaller; a new one pushes the old one out, the way the skip went
        self.settle.go(if playing { COVER } else { COVER * 0.94 }, ms(300), clock);
        let (side, p) = (self.settle.at(clock), self.slide.at(clock));
        let picture = move |img: Arc<RenderImage>, off: f32| {
            let inset = (COVER - side) / 2.0;
            gpui_kit::img(img).absolute().left(px(inset + off)).top(px(inset)).size(px(side)).rounded(px(8.0))
        };
        // a click on the cover opens the player itself
        let open_it = (!source_id.is_empty()).then(|| source_id.clone());
        let cover = cover
            .id("np-cover")
            .relative()
            .when_some(open_it, |d, id| {
                let name = app.clone();
                d.cursor_pointer()
                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("{app} uygulamasını aç").replace("{app}", &name)).build(w, cx))
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                        let id = id.clone();
                        cx.background_executor().spawn(async move { player::show(&id) }).detach();
                        cx.defer(hide);
                    })
            })
            .when_some(self.leaving.as_ref().filter(|_| p < 1.0), |d, (_, old)| d.child(picture(old.clone(), -way * p * COVER)))
            .when_some(art.clone(), |d, img| d.child(picture(img, way * (1.0 - p) * COVER)));

        let (bands, live) = self.spectrum.as_ref().map_or(([0.0; spectrum::NUM_BANDS], false), |tap| tap.latest());
        let track = format!("{title}\n{artist}\n{}", total.unwrap_or(0));
        if self.track != track {
            self.text_in.run(0.0, 1.0, ms(240), clock);
            self.track.clone_from(&track);
        }
        self.heard.track(track);
        if playing && live && total.is_some() {
            self.heard.hear(frac, np_model::loudness(&bands));
        }
        if self.sought.is_some_and(|(to, when)| (frac - to).abs() < 0.02 || when.elapsed() > Duration::from_millis(1500)) {
            self.sought = None;
        }
        let shown = self.scrub.or(self.sought.map(|(to, _)| to)).unwrap_or(frac);
        let elapsed = total.map(|d| (shown as f64 * d as f64) as u64).or(elapsed);
        let remaining = match (elapsed, total) {
            (Some(e), Some(tot)) if tot >= e => format!("-{}", media::clock(tot - e)),
            _ => String::from("-:--"),
        };
        // every program that plays, by name (one alone: just its name)
        let several = players.len() > 1;
        let mut names: Vec<AnyElement> = np_model::players_shown(&players, &source_id)
            .into_iter()
            .enumerate()
            .map(|(i, (id, name))| {
                let (mine, id) = (*id == source_id, id.clone());
                div()
                    .id(("np-player", i))
                    .max_w(px(84.0))
                    .truncate()
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .text_size(px(12.0))
                    .text_color(if mine && several { text } else { secondary })
                    .when(mine && several, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .when(several && !mine, |d| {
                        d.cursor_pointer().hover(move |s| s.bg(hover)).on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            super::sysstate::media_pick_source(&id, cx);
                        })
                    })
                    .child(name.clone())
                    .into_any_element()
            })
            .collect();
        if names.is_empty() {
            names.push(div().px(px(8.0)).py(px(4.0)).text_size(px(12.0)).text_color(secondary).child(app.clone()).into_any_element());
        }
        let artist_line = if artist.trim().is_empty() && album.trim().is_empty() { app.clone() } else { artist.clone() };
        let track_inner_w = CARD_W - CARD_PAD * 2.0;
        let cur_pos = elapsed.unwrap_or(0);
        let dur_ms_val = total.unwrap_or(0);
        let slide_y = (1.0 - t) * -16.0;

        let line = |size: f32, height: f32| div().w_full().truncate().text_size(px(size)).line_height(px(height));
        let coming = self.text_in.at(clock);
        let meta = v_flex()
            .flex_1()
            .min_w_0()
            .h(px(COVER))
            .ml(px(way * 18.0 * (1.0 - coming)))
            .opacity(coming)
            .child(line(20.0, 26.0).font_weight(FontWeight::SEMIBOLD).text_color(text).child(title))
            .child(line(14.0, 20.0).text_color(text).child(artist_line))
            .child(line(12.0, 18.0).text_color(secondary).child(album))
            .child(
                h_flex()
                    .mt_auto()
                    .justify_between()
                    .items_center()
                    .child(h_flex().min_w_0().ml(px(-8.0)).gap(px(2.0)).children(names))
                    .when_some(rate.filter(|r| (*r - 1.0).abs() > 0.05), |d, r| {
                        d.child(div().text_size(px(12.0)).text_color(secondary).child(format!("{r:.2}x")))
                    }),
            );

        let toggle = |id: &'static str, on: bool, enabled: bool| {
            div()
                .id(id)
                .size(px(40.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(if on { Hsla { a: 0.18, ..accent } } else { Hsla::transparent_black() })
                .when(!enabled, |d| d.opacity(0.35))
                .when(enabled, |d| d.cursor_pointer().hover(move |s| s.bg(hover)))
        };
        let me = cx.entity().downgrade();
        let skip_to = move |way: f32, t: Transport, cx: &mut App| {
            let _ = me.update(cx, |v, _| v.skip = Some((way, Instant::now())));
            super::sysstate::media_transport(t, cx);
        };
        let (back, on) = (skip_to.clone(), skip_to);
        let controls = h_flex()
            .w_full()
            .mt(px(8.0))
            .gap(px(8.0))
            .justify_center()
            .items_center()
            .child(
                toggle("np-shuffle", shuffle_on, can_shuffle)
                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                        cx.stop_propagation();
                        if !can_shuffle {
                            return;
                        }
                        let next = !shuffle_on;
                        me.shuffle_ui = next;
                        super::sysstate::media_shuffle(next, cx);
                        cx.notify();
                    }))
                    .child(shuffle_vector(if shuffle_on { accent } else { secondary })),
            )
            .when(scrub_on, |d| {
                d.child(skip_step_btn("np-rw15", "-15s", if can_seek && has_track { text } else { secondary }, hover, can_seek && has_track, move |cx| {
                    super::sysstate::media_seek(cur_pos.saturating_sub(15_000), cx)
                }))
            })
            .child(control_btn("np-prev", L::SkipBack, 40.0, 18.0, if can_prev { text } else { secondary }, Hsla::transparent_black(), hover, None, can_prev, move |cx| {
                back(-1.0, Transport::Previous, cx)
            }))
            .child(control_btn(
                "np-play",
                if playing { L::Pause } else { L::Play },
                52.0,
                22.0,
                if has_track { accent_fg } else { text },
                if has_track { accent } else { card_surface },
                if has_track { Hsla { a: 0.88, ..accent } } else { hover },
                (!has_track).then_some(sep),
                has_track,
                |cx| super::sysstate::media_transport(Transport::PlayPause, cx),
            ))
            .child(control_btn("np-next", L::SkipForward, 40.0, 18.0, if can_next { text } else { secondary }, Hsla::transparent_black(), hover, None, can_next, move |cx| {
                on(1.0, Transport::Next, cx)
            }))
            .when(scrub_on, |d| {
                d.child(skip_step_btn("np-ff15", "+15s", if can_seek && has_track { text } else { secondary }, hover, can_seek && has_track, move |cx| {
                    let limit = if dur_ms_val > 0 { dur_ms_val } else { cur_pos + 15_000 };
                    super::sysstate::media_seek((cur_pos + 15_000).min(limit), cx);
                }))
            })
            .child(
                toggle("np-repeat", repeat_mode != RepeatMode::Off, can_repeat)
                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                        cx.stop_propagation();
                        if !can_repeat {
                            return;
                        }
                        let next = repeat_mode.next();
                        me.repeat_ui = next;
                        super::sysstate::media_repeat(next, cx);
                        cx.notify();
                    }))
                    .child(repeat_vector(if repeat_mode != RepeatMode::Off { accent } else { secondary }, repeat_mode == RepeatMode::Track)),
            );

        let can_drag = scrub_on && can_seek && dur_ms_val > 0;
        let at_x = move |x: Pixels| ((f32::from(x) - CARD_PAD) / track_inner_w).clamp(0.0, 1.0);
        let bars = self.heard.bars().to_vec();
        let (ahead, unheard) = (Hsla { a: 0.55, ..secondary }, field_surface);
        let head = if has_track { Some(shown) } else { None };
        let line_of_sound = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let (ox, oy) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let step = w / bars.len().max(1) as f32;
                let width = (step - 2.0).max(2.0);
                for (i, &level) in bars.iter().enumerate() {
                    let played = head.is_some_and(|p| (i as f32) < p * bars.len() as f32);
                    let color = if played { accent } else if level > 0.0 { ahead } else { unheard };
                    let tall = (level * (h - 4.0)).max(3.0);
                    let at = Bounds::new(point(px(ox + i as f32 * step), px(oy + (h - tall) / 2.0)), size(px(width), px(tall)));
                    window.paint_quad(fill(at, color).corner_radii(Corners::all(px(1.0))));
                }
                if let Some(p) = head {
                    let at = Bounds::new(point(px(ox + (p * w).min(w - 2.0)), px(oy + 2.0)), size(px(2.0), px(h - 4.0)));
                    window.paint_quad(fill(at, text));
                }
            },
        )
        .size_full();
        let seek = v_flex()
            .mt(px(14.0))
            .gap(px(2.0))
            .child(
                div()
                    .id("np-seek-bar")
                    .relative()
                    .w_full()
                    .h(px(44.0))
                    .when(can_seek && dur_ms_val > 0, |d| {
                        d.on_scroll_wheel(move |ev: &ScrollWheelEvent, _, cx| {
                            cx.stop_propagation();
                            let up = f32::from(ev.delta.pixel_delta(px(20.0)).y);
                            if up != 0.0 {
                                super::sysstate::media_seek(seek_to(cur_pos, if up > 0.0 { SEEK_STEP } else { -SEEK_STEP }, dur_ms_val), cx);
                            }
                        })
                    })
                    .when(can_drag, |d| {
                        d.cursor_pointer()
                            .on_mouse_down(MouseButton::Left, cx.listener(move |me, ev: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                me.scrub = Some(at_x(ev.position.x));
                                cx.notify();
                            }))
                            .on_mouse_move(cx.listener(move |me, ev: &MouseMoveEvent, _, cx| {
                                me.hover = Some(at_x(ev.position.x));
                                cx.notify();
                            }))
                            .on_hover(cx.listener(|me, over: &bool, _, cx| {
                                if !*over {
                                    me.hover = None;
                                    cx.notify();
                                }
                            }))
                    })
                    .child(line_of_sound)
                    .when_some(self.scrub.or(self.hover).filter(|_| can_drag), |d, p| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(-12.0))
                                .left(relative(p.clamp(0.04, 0.96)))
                                .ml(px(-24.0))
                                .w(px(48.0))
                                .flex()
                                .justify_center()
                                .rounded(px(4.0))
                                .bg(text)
                                .text_color(if dark { rgb(0x16181F) } else { rgb(0xF8F9FB) })
                                .text_size(px(12.0))
                                .child(media::clock((p as f64 * dur_ms_val as f64) as u64)),
                        )
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .text_size(px(12.0))
                    .text_color(secondary)
                    .child(div().child(elapsed.map_or(String::from("0:00"), media::clock)))
                    .child(div().child(remaining)),
            );

        let sleep = cx.try_global::<SleepTimer>().map(|t| (t.kind, t.until));
        let timer_label: SharedString = match sleep {
            Some((np_model::Sleep::EndOfTrack, _)) => t!("Parça sonunda").into(),
            Some((_, until)) => t!("{n} dk").replace("{n}", &until.saturating_duration_since(clock).as_secs().div_ceil(60).to_string()).into(),
            None => t!("Zamanlayıcı").into(),
        };
        let slider = self.slider.clone();
        let device = out_dev.clone();
        let footer = h_flex()
            .mt_auto()
            .w_full()
            .pt(px(12.0))
            .border_t_1()
            .border_color(sep_soft)
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .id("np-mute")
                    .size(px(28.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                        cx.stop_propagation();
                        me.toggle_mute(system_muted, cx);
                    }))
                    .child(Icon::new(if is_muted { L::VolumeX } else { L::Volume2 }).size(px(15.0)).text_color(if is_muted { accent } else { text })),
            )
            .child(
                div()
                    .id("np-vol-bar")
                    .relative()
                    .w(px(VOL_BAR_W))
                    .h(px(20.0))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, cx.listener(|me, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        me.sliding = true;
                        let (left, width) = me.slider.get();
                        me.set_level((f32::from(ev.position.x) - left) / width.max(1.0), cx);
                    }))
                    .child(
                        canvas(move |bounds, _, _| slider.set((f32::from(bounds.origin.x), f32::from(bounds.size.width))), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(4.0))
                            .rounded_full()
                            .bg(field_surface)
                            .child(div().h_full().w(relative(vol_frac)).rounded_full().bg(accent))
                            .child(div().absolute().top(px(-3.0)).left(relative(vol_frac)).ml(px(-5.0)).size(px(10.0)).rounded_full().bg(accent)),
                    ),
            )
            .child(div().w(px(VOL_PCT_W)).flex().justify_end().text_size(px(11.0)).text_color(secondary).child(format!("{vol_pct}%")))
            .child(div().flex_1())
            .child(
                h_flex()
                    .id("np-output")
                    .min_w_0()
                    .max_w(px(140.0))
                    .px(px(8.0))
                    .py(px(5.0))
                    .gap(px(6.0))
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                        cx.stop_propagation();
                        me.menu = (me.menu != Some(Menu::Output)).then_some(Menu::Output);
                        cx.notify();
                    }))
                    .child(Icon::new(L::Headphones).size(px(14.0)).text_color(secondary))
                    .child(div().min_w_0().truncate().text_size(px(12.0)).text_color(text).child(device)),
            )
            .child(
                h_flex()
                    .id("np-timer")
                    .flex_shrink_0()
                    .px(px(8.0))
                    .py(px(5.0))
                    .gap(px(6.0))
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                        cx.stop_propagation();
                        me.menu = (me.menu != Some(Menu::Timer)).then_some(Menu::Timer);
                        cx.notify();
                    }))
                    .child(Icon::new(L::Timer).size(px(14.0)).text_color(if sleep.is_some() { accent } else { secondary }))
                    .child(div().text_size(px(12.0)).text_color(if sleep.is_some() { accent } else { text }).child(timer_label)),
            );

        // an open list sits over the card, above the footer
        let choices: Vec<(SharedString, bool, Box<dyn Fn(&mut NpView, &mut Context<NpView>)>)> = match self.menu {
            Some(Menu::Output) => audio_snap
                .as_ref()
                .map(|a| a.devices.clone())
                .unwrap_or_default()
                .into_iter()
                .map(|d| {
                    let id = d.id;
                    let pick: Box<dyn Fn(&mut NpView, &mut Context<NpView>)> = Box::new(move |_, _| audio::set_default_output(&id));
                    (SharedString::from(d.name), d.default, pick)
                })
                .collect(),
            Some(Menu::Timer) => {
                let set = sleep.map(|(kind, _)| kind);
                [
                    (t!("Kapalı"), None),
                    (t!("15 dakika"), Some(np_model::Sleep::Minutes(15))),
                    (t!("30 dakika"), Some(np_model::Sleep::Minutes(30))),
                    (t!("Parça sonunda"), Some(np_model::Sleep::EndOfTrack)),
                ]
                .into_iter()
                .map(|(name, kind)| {
                    let pick: Box<dyn Fn(&mut NpView, &mut Context<NpView>)> = Box::new(move |_, cx| set_sleep(kind, cx));
                    (SharedString::from(name), set == kind, pick)
                })
                .collect()
            }
            None => Vec::new(),
        };
        let list = (!choices.is_empty()).then(|| {
            v_flex()
                .id("np-menu")
                .absolute()
                .right(px(CARD_PAD))
                .bottom(px(CARD_PAD + 44.0))
                .w(px(240.0))
                .max_h(px(220.0))
                .overflow_y_scroll()
                .p(px(4.0))
                .rounded(px(10.0))
                .bg(theme.card_bg)
                .border_1()
                .border_color(sep)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children(choices.into_iter().enumerate().map(|(i, (name, chosen, pick))| {
                    h_flex()
                        .id(("np-choice", i))
                        .flex_shrink_0()
                        .h(px(32.0))
                        .px(px(8.0))
                        .gap(px(8.0))
                        .justify_between()
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .text_size(px(12.0))
                        .text_color(if chosen { accent } else { text })
                        .when(chosen, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .child(div().min_w_0().truncate().child(name))
                        .when(chosen, |d| d.child(Icon::new(L::Check).size(px(14.0)).text_color(accent)))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                            cx.stop_propagation();
                            pick(me, cx);
                            me.menu = None;
                            cx.notify();
                        }))
                }))
        });

        self.fresh = false;
        if [self.settle, self.slide, self.text_in, self.fade].iter().any(|m| m.running(clock)) {
            window.request_animation_frame();
        }

        let border_col = if emperor {
            gold
        } else if theme_pref == crate::settings::ThemePref::Black {
            rgba(0xFFFFFF2A).into()
        } else {
            sep
        };
        let keys = cx.entity().downgrade();
        div()
            .id("now-playing-dialog-card")
            .track_focus(&self.focus)
            .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                if me.menu.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(move |me, ev: &MouseMoveEvent, _, cx| {
                if ev.pressed_button != Some(MouseButton::Left) {
                    return;
                }
                if me.scrub.is_some() {
                    me.scrub = Some(at_x(ev.position.x));
                    cx.notify();
                }
                if me.sliding {
                    let (left, width) = me.slider.get();
                    me.set_level((f32::from(ev.position.x) - left) / width.max(1.0), cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(move |me, _: &MouseUpEvent, _, cx| me.let_go(dur_ms_val, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(move |me, _: &MouseUpEvent, _, cx| me.let_go(dur_ms_val, cx)))
            .on_key_down(move |ev: &KeyDownEvent, _, cx| {
                let Some(action) = card_key(ev.keystroke.key.as_str()) else { return };
                cx.stop_propagation();
                match action {
                    CardKey::PlayPause => super::sysstate::media_transport(Transport::PlayPause, cx),
                    CardKey::Seek(by) if can_seek && dur_ms_val > 0 => super::sysstate::media_seek(seek_to(cur_pos, by, dur_ms_val), cx),
                    CardKey::Seek(_) => {}
                    CardKey::Volume(by) => {
                        let _ = keys.update(cx, |v, cx| v.set_level(vol_frac + by, cx));
                    }
                    CardKey::Close => cx.defer(hide),
                }
            })
            .size_full()
            .bg(card_bg)
            .border_1()
            .border_color(border_col)
            .rounded(px(14.0))
            .child(
                v_flex()
                    .size_full()
                    .p(px(CARD_PAD))
                    .opacity(t)
                    .mt(px(slide_y))
                    .child(h_flex().w_full().gap(px(16.0)).child(cover).child(meta))
                    .child(seek)
                    .child(controls)
                    .child(footer),
            )
            .children(list)
            .into_any_element()
    }
}

#[cfg(test)]
mod key_tests {
    use super::{CardKey, card_key, seek_to};

    #[test]
    fn keys_control_the_track_and_seeking_stays_inside_it() {
        assert_eq!(card_key("space"), Some(CardKey::PlayPause));
        assert_eq!(card_key("left"), Some(CardKey::Seek(-5_000)));
        assert_eq!(card_key("a"), None);
        assert_eq!(seek_to(2_000, -5_000, 60_000), 0);
        assert_eq!(seek_to(58_000, 5_000, 60_000), 60_000);
    }
}
