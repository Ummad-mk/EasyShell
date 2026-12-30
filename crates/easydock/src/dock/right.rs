//! The right island: a network and a volume symbol (they show the real state and open our own control centre, `control_centre.rs`;
//! with "rustyfiles denetim merkezini kullan" off they open Windows' quick settings as before), a thin separator, the time and the date in two
//! lines (they open our own calendar panel, `cal_view.rs`; Windows' notification centre and calendar with "rustyfiles takvimini kullan"
//! off) and a bell (our own notification panel, `notif_view.rs`, with a badge carrying the count of notifications while there are
//! any; Windows' notification centre with "rustyfiles bildirim panelini kullan" off). All of it is the user's
//! own click on that element; nothing here ever presses a key by itself.
//!
//! THE SYMBOLS follow the system: the volume symbol is the level in steps, muted, or no sound device; the network symbol is Ethernet,
//! Wi-Fi in four strengths, or not connected (`sysstate.rs` keeps the sources, which call back when Windows says something changed).
//!
//! THE ISLAND'S OWN BUTTONS are those two symbols, Windows Security and safe removal (while a removable drive holds a volume). Their
//! order and which of them are shown are the user's (Settings > Dock > "Durum simgeleri"; `rf_win::dock::status_order`). A button
//! can also be DRAGGED to another place among them, as the programs' tray icons beside them are: the press is followed by looks at
//! the pointer (`tray_strip::step`, the same rule and the same four logical px before a press is a drag), the dragged button is drawn
//! faint, a thin mark in the accent colour shows where it would land, and the release writes the new order to the settings. A press
//! that never became a drag is the button's click.
//!
//! ON A SECONDARY MONITOR (`mon` is not the home dock) the island holds the clock and the bell only: the tray strip, the network and
//! volume symbols and the separator after them stay on the primary monitor's, as on Windows' secondary taskbars; on a narrow monitor the
//! bell goes too (`rf_win::dock::monitors::content`).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::clock::{self, ClockLines};
use rf_win::dock::monitors::Content;
use rf_win::dock::panel as geo;
use rf_win::dock::status_order::{self, Status};
use rf_win::dock::tray_strip::{self as ts, PointerButton, Press, Step};

use super::backdrop::IslandGlass;
use crate::t;
use super::host::{Kind, MonId};
use super::look::Palette;
use super::plan;

pub struct RightIsland {
    glass: Rc<RefCell<IslandGlass>>,
    /// The monitor whose dock this island is on.
    mon: MonId,
    /// What the host's layout last said this island holds (the bell may be gone on a narrow secondary monitor).
    content: Content,
    lines: ClockLines,
    /// The clock shows the seconds (`dock_clock_seconds`), as the island last read the setting.
    seconds: bool,
    /// The task that keeps the clock on time; replaced (and so ended) when `seconds` changes.
    clock_task: Option<Task<()>>,
    reported: f32,
    /// What the tray strip adds to the island's width (logical px; 0 without one).
    tray_extra: f32,
    /// The keys, once the keyboard is in the tray strip (`tray_strip::focus_strip`). Made when the island first draws a strip: without
    /// one the island tracks no focus at all, so it behaves as it did before the strip existed.
    focus: Option<FocusHandle>,
    /// The drives have been read once: the first reading also tells the host the island's width with its own buttons.
    drives_read: bool,
    /// One of the island's own buttons is held, or dragged to another place.
    status_press: Option<StatusPress>,
    /// The input language of the window in front and how many keyboard layouts the user has (`rf_win::inputlang`; the primary
    /// monitor's island reads it). The button is there with two input methods or more, and the IME's mode while the window in front
    /// types through an IME.
    lang: rf_win::inputlang::Current,
    /// The own control the pointer rests on, for its tooltip (`own_hover`).
    tip_on: Option<OwnTip>,
    /// The icons of the IMEs the button has shown, by text service (`rf_win::inputlang::ImeTool::clsid`): read once each, on a worker.
    ime_icons: std::collections::HashMap<String, Option<std::sync::Arc<RenderImage>>>,
    /// A part of a wheel notch turned over the volume symbol and not used yet (a touchpad turns in small parts).
    vol_rest: f32,
    /// Brief 1.5s pause grace holding the EasyBar media pill across track transitions; vanishes once idle.
    media_grace: Option<(std::time::Instant, rf_win::sysstatus::media::MediaSnapshot)>,
    media_last_playing: Option<rf_win::sysstatus::media::MediaSnapshot>,
    media_grace_task: Option<Task<()>>,
    hwnd: isize,
    bar_hover: super::hover_anim::BarHover,
}

/// A button held on one of the island's own buttons, from the press to the release.
struct StatusPress {
    which: Status,
    press: Press,
    /// While it is dragged: where it would be put, an index into the buttons the island shows (`status_order::drop_index`); `None`
    /// while the pointer is away from the island (a release there changes nothing).
    target: Option<usize>,
}

/// The right island's symbols (network, volume, the bell…), dock units: sized to sit within the 20-unit separator
/// height and balance with the 16-unit tray icons, language label, and two-line clock inside the 32-unit button.
const STATUS_GLYPH: f32 = 18.0;
/// The bell's badge, dock units (issue 1953: the 8-unit dot was easy to miss): macOS' dock badge, an accent pill over the glyph's
/// top-right corner with the count of notifications in it. As tall as a digit needs, never narrower than it is tall, and as wide as
/// its digits are.
const BELL_BADGE_H: f32 = 14.0;
const BELL_BADGE_PAD: f32 = 3.5;
const BELL_BADGE_TEXT: f32 = 11.0;
const BELL_BADGE_TOP: f32 = 0.0;
const BELL_BADGE_RIGHT: f32 = 0.0;
/// From this many notifications the badge reads "99+": a fourth digit would not fit inside the button.
const BELL_BADGE_MAX: usize = 99;

/// How often the pointer is looked at while one of the island's own buttons is held (the tray strip's rate).
const STATUS_POLL: Duration = Duration::from_millis(16);

/// The size the IMEs' icons are read at, device px (drawn at 20 units on the input language's button and 20 px in its list: sharp up
/// to about 160 % scale, and still clear above it).
const IME_ICON_PX: u32 = 32;

/// How often the removable drives are looked at (off the UI thread: a few system calls).
const DRIVES_EVERY: Duration = Duration::from_secs(5);

/// How often the input language of the window in front is looked at while its button is shown (off the UI thread: three system
/// calls, and two short questions to the IME with a Japanese, Chinese or Korean layout; the island hears of it only when it changed).
const LANG_EVERY: Duration = Duration::from_millis(500);
/// The same with one layout without an IME: only whether a second one was added.
const LANG_IDLE: Duration = Duration::from_secs(10);
/// The longest the worker looks without telling the island anything (the island may be gone: then the looking ends).
const LANG_ROUND: Duration = Duration::from_secs(30);

impl RightIsland {
    pub fn new(glass: Rc<RefCell<IslandGlass>>, mon: MonId, lines: ClockLines, content: Content, cx: &mut Context<Self>) -> Self {
        let reported = if mon.is_home() { plan::right_width(&lines) } else { plan::right_width_secondary(plan::clock_width(&lines), content.bell) };
        // The island's own safe-removal button (and Windows Security, beside the network and volume
        // symbols, as ours and not as Windows' notification icons, which reach a taskbar that is not Explorer's only by luck). It is
        // there while a removable drive holds a volume and opens OUR panel with the drives (`eject_view.rs`). The drives are read
        // every few seconds on a worker thread, and the island is drawn again only when they changed.
        if mon.is_home() {
            cx.spawn(async move |this, cx| {
                loop {
                    rf_win::power_lifecycle::resumed().await;
                    if !rf_win::power_lifecycle::in_wake_window(rf_win::power_lifecycle::Wake::Bar.ms()) {
                        let drives = cx.background_executor().spawn(async { super::eject_view::read_drives() }).await;
                        if this.update(cx, |me, cx| me.set_drives(drives, cx)).is_err() {
                            break;
                        }
                    }
                    let wait = rf_win::power_lifecycle::tier_duration(
                        DRIVES_EVERY,
                        Duration::from_secs(10),
                        Duration::from_secs(15),
                    );
                    cx.background_executor().timer(wait).await;
                }
            })
            .detach();
            // The input language of the window in front (issue 21: "i don't see language switcher icon"). Read on a worker, which
            // comes back when it changed (or after a while, so that the looking ends with the island).
            cx.spawn(async move |this, cx| {
                let mut last = rf_win::inputlang::Current::default();
                loop {
                    let (prev, timers) = (last.clone(), cx.background_executor().clone());
                    let now = cx
                        .background_executor()
                        .spawn(async move {
                            let (began, mut empty) = (std::time::Instant::now(), 0);
                            loop {
                                if rf_win::power_lifecycle::is_suspended() || rf_win::power_lifecycle::in_wake_window(rf_win::power_lifecycle::Wake::Bar.ms()) {
                                    rf_win::power_lifecycle::resumed().await;
                                    timers.timer(Duration::from_secs(1)).await;
                                    continue;
                                }
                                let mut now = read_language();
                                // (no window in front for a moment, as between two windows, is not a change of language; for two
                                // readings in a row it is the desktop, and the IME's mode becomes "×", as on Windows' taskbar)
                                empty = if now.no_window { empty + 1 } else { 0 };
                                now.no_window = empty >= 2;
                                let same = now.no_window == prev.no_window && now.layouts == prev.layouts && now.methods == prev.methods && now.has_ime == prev.has_ime && ((now.code == prev.code && now.ime == prev.ime && now.mode == prev.mode && now.ime_layout == prev.ime_layout && now.tool == prev.tool) || now.code.is_empty());
                                if !same || began.elapsed() >= LANG_ROUND {
                                    return now;
                                }
                                let wait = if now.shown() {
                                    rf_win::power_lifecycle::tier_duration(
                                        LANG_EVERY,
                                        Duration::from_millis(900),
                                        Duration::from_millis(1_200),
                                    )
                                } else {
                                    LANG_IDLE
                                };
                                timers.timer(wait).await;
                            }
                        })
                        .await;
                    let Ok(kept) = this.update(cx, |me, cx| me.set_language(now, cx)) else { break };
                    last = kept;
                }
            })
            .detach();
        }
        let mut island = RightIsland {
            glass,
            mon,
            content,
            lines,
            seconds: clock_seconds_on(cx),
            clock_task: None,
            reported,
            tray_extra: 0.0,
            focus: None,
            drives_read: false,
            status_press: None,
            lang: Default::default(),
            vol_rest: 0.0,
            tip_on: None,
            ime_icons: Default::default(),
            media_grace: None,
            media_last_playing: None,
            media_grace_task: None,
            hwnd: 0,
            bar_hover: super::hover_anim::BarHover::default(),
        };
        cx.observe_global::<super::sysstate::SysState>(|me, cx| {
            me.on_sysstate_changed(cx);
            cx.notify();
        })
        .detach();
        cx.observe_global::<super::weather_state::WeatherState>(|_, cx| cx.notify()).detach();
        island.start_clock(cx);
        island
    }

    /// The clock follows the wall clock: one wake-up per minute (per second when it shows the seconds), a moment after it changes.
    fn start_clock(&mut self, cx: &mut Context<Self>) {
        let seconds = self.seconds;
        self.clock_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let now = clock::local_time();
                let wait = if seconds { super::cal_view::ms_to_next_second(now.millisecond) + 5 } else { u64::from(clock::ms_until_next_minute(&now)) + 50 };
                cx.background_executor().timer(Duration::from_millis(wait)).await;
                if this.update(cx, |me, cx| me.refresh_clock(cx)).is_err() {
                    break;
                }
            }
        }));
    }

    /// The settings were read again: the seconds may have been switched on or off.
    pub fn clock_setting_changed(&mut self, cx: &mut Context<Self>) {
        let seconds = clock_seconds_on(cx);
        if seconds != self.seconds {
            self.seconds = seconds;
            self.start_clock(cx);
            self.refresh_clock(cx);
        }
    }

    /// The input language was read: the button follows it. A reading without a window in front keeps the name that was shown.
    /// Returns what the island now holds.
    fn set_language(&mut self, mut now: rf_win::inputlang::Current, cx: &mut Context<Self>) -> rf_win::inputlang::Current {
        if now.code.is_empty() && now.shown() {
            now.code = self.lang.code.clone();
            now.ime = self.lang.ime.clone();
            now.mode = self.lang.mode;
            now.ime_layout = self.lang.ime_layout;
            now.tool = self.lang.tool.clone();
            // (the desktop in front with an IME in use: nothing to type in, the mode is a cross (`ime_off`), and the window's mode is
            // not kept; the IME's button stays. A reading that has not seen the desktop twice yet, as the first of the worker's next
            // round, keeps it.)
            now.no_window |= self.lang.no_window;
            if now.no_window && now.ime_layout {
                (now.ime, now.mode) = (String::new(), None);
            }
        }
        // The input language's picture with an IME: the IME in use by its own icon, as Windows' taskbar shows it (read from the IME's
        // file once, on a worker).
        if let Some(tool) = now.tool.clone()
            && !self.ime_icons.contains_key(&tool.clsid)
        {
            self.ime_icons.insert(tool.clsid.clone(), None);
            cx.spawn(async move |this, cx| {
                let bgra = cx
                    .background_executor()
                    .spawn(async move {
                        let (file, index) = tool.icon.clone()?;
                        super::icons::load_bgra(&[rf_win::dock::IconSource::Resource { file, index }], IME_ICON_PX)
                    })
                    .await;
                let _ = this.update(cx, |me, cx| {
                    if let Some(img) = bgra.and_then(super::icons::to_image) {
                        me.ime_icons.insert(tool.clsid.clone(), Some(img));
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        if now != self.lang {
            self.lang = now;
            // (the button comes and goes with the second layout: the island's width follows, as with the drives)
            self.drives_changed(cx);
            // The tip over the IME's mode says the new mode at once, as the volume's says its new level: the mode also changes while
            // the pointer rests on it (the IME's key, or the desktop clicked), and the tip kept the old name. Only the text of a tip
            // already shown, and only with the pointer on the button: the island is not always told the pointer left (`tip_on` may
            // be stale), and a tip opened from here then stood where the pointer was not. After this update, not inside it (issue
            // 193: showing the tip reads this island).
            if self.tip_on == Some(OwnTip::Status(Status::ImeMode))
                && let Some(anchor) = self.own_anchor(OwnTip::Status(Status::ImeMode), cx)
                && geo::cursor().is_some_and(|(x, y)| anchor.rect.contains(x, y))
            {
                cx.defer(move |cx| super::tray_tip::update(Some(anchor), cx));
            }
        }
        self.lang.clone()
    }

    /// A click on the IME's mode: what a click on Windows' own symbol does, a Japanese IME on or off (あ/A), a Chinese or Korean one
    /// between its letters and Latin ones (中/英, 가/A; `rf_win::inputlang::toggled`). The IME is asked with a short time limit: on a
    /// worker, and the island shows what it reads after.
    fn toggle_ime(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let now = cx.background_executor().spawn(async { (rf_win::inputlang::toggle_foreground_ime(), read_language()) }).await;
            if !now.0 {
                log::info!("dock: the IME was not turned on or off (no window in front, no IME, or it did not answer)");
            }
            let _ = this.update(cx, |me, cx| me.set_language(now.1, cx));
        })
        .detach();
    }

    /// The island's own buttons to draw now, in the user's order and without the ones the user hid (the settings `dock_status_order`
    /// and `dock_status_hidden`; `status_order::drawn`: the IME's mode with the input language). Safe removal is among them only while
    /// there is something to remove. They are the primary monitor's: a secondary monitor's island has none.
    fn status_buttons(&self, cx: &App) -> Vec<Status> {
        if !self.mon.is_home() {
            return Vec::new();
        }
        let (removable, languages, mode) = (!super::eject_view::drives(cx).is_empty(), self.lang.languages(), !self.lang.ime.is_empty() || self.ime_off());
        let menu_bar = super::host::bar_visuals(cx).is_some();
        let list = match cx.try_global::<crate::settings::Settings>() {
            Some(s) => {
                let show_bat = super::sysstate::has_battery(cx) && !(menu_bar && s.dock_top_pill.bar_show_stats_battery);
                status_order::drawn(&s.dock_status_order, &s.dock_status_hidden, removable, languages, mode, show_bat)
            }
            None => status_order::drawn(&[], &[], removable, languages, mode, super::sysstate::has_battery(cx)),
        };
        // the tray strip leaves Windows Security's own icon out while this button is drawn (tray_feed: no second shield)
        super::tray_feed::SECURITY_BUTTON_SHOWN.store(list.contains(&Status::Security), std::sync::atomic::Ordering::Relaxed);
        list
    }

    /// Nothing can be typed in while an IME is in use (the desktop in front): the IME's mode is a cross, as on Windows' taskbar.
    fn ime_off(&self) -> bool {
        self.lang.no_window && self.lang.ime_layout
    }

    /// The icon of the IME in use, once it was read: the input language's picture while the window in front types through an IME.
    fn lang_icon(&self) -> Option<std::sync::Arc<RenderImage>> {
        self.lang.tool.as_ref().and_then(|t| self.ime_icons.get(&t.clsid).cloned().flatten())
    }

    /// The drives were read (by this island's own look every few seconds): kept where the panel reads them too, and when they
    /// changed the island's width and picture follow.
    fn set_drives(&mut self, drives: Vec<(char, String)>, cx: &mut Context<Self>) {
        // a drive that came after the first read (not one that was there when the dock started): AutoPlay, when we are the shell
        if self.drives_read {
            let before: Vec<char> = super::eject_view::drives(cx).iter().map(|(l, _)| *l).collect();
            for (letter, _) in drives.iter().filter(|(l, _)| !before.contains(l)) {
                crate::shell::autoplay::arrived(*letter);
            }
        }
        let changed = super::eject_view::set_drives(drives, cx);
        if changed || !self.drives_read {
            self.drives_read = true;
            self.drives_changed(cx);
        }
    }

    /// The island's own buttons on the screen (device px): the first one's left edge, the distance from one's left edge to the next
    /// one's, a button's width, and the glass they stand in as it is drawn now.
    fn status_geo(&self, cx: &App) -> Option<(i32, i32, i32, rf_win::dock::layout::Rect)> {
        let glass = rf_win::dock::layout::edge_axes(super::host::current_glass_rect_on(self.mon, Kind::Right, cx)?, super::host::side_edge(cx));
        let unit = super::host::side_unit_on(self.mon, cx)?;
        let u = |v: f32| rf_win::dock::layout::px(v, unit);
        let split_offset = if super::host::split_mode(cx) { super::host::split_top_left_width(self.mon, cx) } else { 0.0 };
        Some((glass.left + u(split_offset + plan::SIDE_PAD + self.tray_extra), u(plan::BUTTON + plan::RIGHT_GAP), u(plan::BUTTON), glass))
    }

    /// Where the pointer at `cursor` would put a dragged button: `None` when it is away from the island (more than the island's
    /// height above or below it, or more than a button beside it).
    fn status_target(&self, cursor: (i32, i32), cx: &App) -> Option<usize> {
        let cursor = if super::host::vertical(cx) { (cursor.1, cursor.0) } else { cursor };
        let (first, step, button, glass) = self.status_geo(cx)?;
        let near = cursor.1 >= glass.top - glass.height() && cursor.1 < glass.bottom + glass.height() && cursor.0 >= glass.left - step && cursor.0 < glass.right + step;
        near.then(|| status_order::drop_index(self.status_buttons(cx).len(), first, step, button, cursor.0))
    }

    /// Whether the pointer at `cursor` is on this button.
    fn status_hit(&self, which: Status, cursor: (i32, i32), cx: &App) -> bool {
        let cursor = if super::host::vertical(cx) { (cursor.1, cursor.0) } else { cursor };
        let Some((first, step, button, glass)) = self.status_geo(cx) else { return false };
        let Some(i) = self.status_buttons(cx).iter().position(|s| *s == which) else { return false };
        rf_win::dock::layout::Rect::from_xywh(first + i as i32 * step, glass.top + (glass.height() - button) / 2, button, button).contains(cursor.0, cursor.1)
    }

    /// The left button went down on one of the island's own buttons: the pointer is looked at until it is up again.
    fn status_down(&mut self, which: Status, count: usize, cx: &mut Context<Self>) {
        // (a second button pressed while one is held is ignored)
        if self.status_press.is_some() {
            return;
        }
        let Some(at) = geo::cursor() else { return };
        self.status_press = Some(StatusPress { which, press: Press { button: PointerButton::Left, count, at, dragging: false }, target: None });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(STATUS_POLL).await;
                if !this.update(cx, |me, cx| me.status_poll(cx)).unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// One look at the held button. False when the press is over: a drag that ended on the island wrote the new order, a press that
    /// never became a drag and ended on its button was that button's click.
    fn status_poll(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(mut sp) = self.status_press.take() else { return false };
        let cursor = geo::cursor().unwrap_or(sp.press.at);
        let scale = super::host::home_work(cx).map_or(1.0, |(s, _)| s);
        match ts::step(&mut sp.press, cursor, geo::any_button_down(), scale) {
            Step::Idle => {
                self.status_press = Some(sp);
                true
            }
            step @ (Step::DragBegan | Step::DragMove) => {
                let target = self.status_target(cursor, cx);
                if step == Step::DragBegan || target != sp.target {
                    cx.notify();
                }
                sp.target = target;
                self.status_press = Some(sp);
                true
            }
            Step::Released { dragged } => {
                if dragged {
                    let new = self.status_target(cursor, cx).and_then(|insert| {
                        let saved = cx.try_global::<crate::settings::Settings>().map(|s| s.dock_status_order.clone()).unwrap_or_default();
                        status_order::dropped(&saved, &self.status_buttons(cx), sp.which, insert)
                    });
                    if let Some(new) = new {
                        // (this process's own change of the settings: the save writes this key on top of the file as it is now)
                        crate::settings::update(cx, move |s| s.dock_status_order = new);
                    }
                } else if self.status_hit(sp.which, cursor, cx)
                    || super::host::current_glass_rect_on(self.mon, Kind::Right, cx)
                        .is_some_and(|g| cursor.0 >= g.left - 8 && cursor.0 < g.right + 8 && cursor.1 >= g.top - 8 && cursor.1 < g.bottom + 8)
                {
                    if sp.which == Status::Language {
                        self.open_methods_menu(cx);
                    } else if sp.which == Status::ImeMode {
                        self.toggle_ime(cx);
                    } else {
                        run_status(sp.which, cx);
                    }
                }
                cx.notify();
                false
            }
        }
    }

    /// The island's own buttons changed (the removable drives were read here or one was removed from the panel, or the settings gave
    /// them another order or hid one): the island's width and its picture follow.
    pub fn drives_changed(&mut self, cx: &mut Context<Self>) {
        let w = self.wanted_width(cx);
        if (w - self.reported).abs() > 0.5 {
            self.reported = w;
            super::host::set_width(self.mon, Kind::Right, w, cx);
        }
        cx.notify();
    }

    /// The width the content needs now (logical px). The primary monitor's: the symbols, the clock and the bell, and the tray strip's
    /// room; a secondary monitor's: the clock and, when there is room, the bell.
    fn wanted_width(&self, cx: &App) -> f32 {
        let buttons = self.status_buttons(cx).len();
        let awake = plan::awake_block(buttons);
        let widgets = if self.mon.is_home() && cx.try_global::<crate::settings::Settings>()
            .is_none_or(|s| s.dock_top_pill.bar_show_widgets)
        {
            23.0 + plan::RIGHT_GAP
        } else {
            0.0
        };
        if super::host::vertical(cx) {
            let status = plan::status_block(buttons);
            return 2.0 * plan::SIDE_PAD + awake + widgets + status + plan::CLOCK_H + self.tray_extra + if self.content.bell { plan::RIGHT_GAP + plan::BUTTON } else { 0.0 } + if self.mon.is_home() && show_desktop_on(cx) { plan::SHOW_DESKTOP_EXTRA } else { 0.0 };
        }
        let split_sysmon = if super::host::top_pill_anim(self.mon, cx).is_some() { 2.0 * (plan::BUTTON + plan::RIGHT_GAP) } else { 0.0 };
        if self.mon.is_home() {
            plan::right_width_for(&self.lines, buttons) + awake + widgets + self.tray_extra + split_sysmon + if show_desktop_on(cx) { plan::SHOW_DESKTOP_EXTRA } else { 0.0 }
        } else {
            plan::right_width_secondary(plan::clock_width(&self.lines), self.content.bell) + awake + split_sysmon
        }
    }

    /// The host's layout may have changed what this island holds (the bell, by the monitor's width): true when it did.
    fn sync_content(&mut self, cx: &App) -> bool {
        let content = super::host::content_on(self.mon, cx);
        std::mem::replace(&mut self.content, content) != content
    }

    /// Reads the time and the user's formats again (a minute or a second went by, or the system time or zone changed).
    pub fn refresh_clock(&mut self, cx: &mut Context<Self>) {
        let mut lines = clock::system_lines(self.seconds);
        // 11.3: an event within the hour takes the date's place
        if self.mon.is_home() && !super::host::vertical(cx) && cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_bar_next_event) {
            use chrono::Datelike as _;
            let now = chrono::Local::now().naive_local();
            let today = rf_win::dock::calendar::Date { year: now.year(), month: now.month() as _, day: now.day() as _ };
            if let Some(next) = next_event(&super::cal_feed::events(today, today), now) {
                lines.date = next;
            }
        }
        if lines != self.lines {
            self.lines = lines;
            let w = self.wanted_width(cx);
            if (w - self.reported).abs() > 0.5 {
                self.reported = w;
                super::host::set_width(self.mon, Kind::Right, w, cx);
            }
            cx.notify();
        }
    }

    /// The tray strip needs `extra` logical px of the island's width (0: it has gone). All three islands are placed again.
    pub fn set_tray_extra(&mut self, extra: f32, cx: &mut Context<Self>) {
        if (extra - self.tray_extra).abs() < 0.01 {
            return;
        }
        self.tray_extra = extra;
        let w = self.wanted_width(cx);
        if (w - self.reported).abs() > 0.5 {
            self.reported = w;
            super::host::set_width(self.mon, Kind::Right, w, cx);
        }
        cx.notify();
    }

    /// A right click at `at` (the window's logical px): the island's menu for what is there (`island_menu`): the empty glass (or
    /// anywhere on the island with Shift held, or a plain right click on the overflow chevron), one of the island's own symbols, the
    /// clock or the bell. Without Shift, a tray icon's right click is its program's, and the volume symbol's is the list of output
    /// devices: nothing here.
    fn right_click(&mut self, at: Point<Pixels>, shift: bool, cx: &mut Context<Self>) {
        let spot = if shift {
            // (on a tray icon the menu also offers to hide it)
            match self.spot_hit(at, cx) {
                Some(hit) if self.mon.is_home() => super::tray_strip::visible_key(hit, cx).map_or(super::island_menu::Spot::Glass, super::island_menu::Spot::TrayIcon),
                _ => super::island_menu::Spot::Glass,
            }
        } else {
            let Some(spot) = self.spot_at(at, true, cx) else { return };
            if spot == super::island_menu::Spot::Status(Status::Volume) {
                return;
            }
            spot
        };
        let Some((x, _)) = geo::cursor() else { return };
        let offered = if self.mon.is_home() { super::island_menu::offered(self.lang.shown(), super::sysstate::has_battery(cx)) } else { Vec::new() };
        let tray = self.mon.is_home() && super::tray_strip::shape(cx).is_some();
        let req = super::island_menu::MenuRequest { kind: Kind::Right, spot, mon: self.mon, offered, tray, anchor_x: x as f32, glass: self.glass.clone(), ime: None };
        // The IME's mode: its menu has the IME's modes and settings first, as Windows' own does. The window that types and its mode
        // are read now, before the menu takes the keyboard; the IME is asked with a short time limit and the registry is read, so on a
        // worker, and the menu opens after.
        if spot == super::island_menu::Spot::Status(Status::ImeMode) {
            cx.spawn(async move |_, cx| {
                let ime = cx
                    .background_executor()
                    .spawn(async {
                        // (the IME in use, when it can be told: only its settings, as its own menu on Windows' taskbar has; else
                        // every IME's)
                        let tools = rf_win::inputlang::ime_tools();
                        let active = rf_win::inputlang::active_tool(&tools);
                        let tools = match active {
                            Some(i) => tools.into_iter().skip(i).take(1).collect(),
                            None => tools,
                        };
                        super::island_menu::ImeMenu { target: rf_win::inputlang::japanese_ime_of_foreground(), tools, ..Default::default() }
                    })
                    .await;
                cx.update(|cx| super::island_menu::open(super::island_menu::MenuRequest { ime: Some(ime), ..req }, cx));
            })
            .detach();
            return;
        }
        super::island_menu::open(req, cx);
    }

    /// A click on the input language: the user's input methods to switch to, the one in use ticked, as Windows 11's taskbar lists
    /// them on a click on its button (`rf_win::inputlang::methods_of`: each keyboard layout, and each IME in its language's place).
    /// Read on a worker (registry reads and the window in front's threads), and the menu opens after. The list is read again here,
    /// not the one the reading of the indicator keeps, so an IME just added is in it.
    fn open_methods_menu(&mut self, cx: &mut Context<Self>) {
        let Some((x, _)) = geo::cursor() else { return };
        let spot = super::island_menu::Spot::Status(Status::Language);
        let offered = if self.mon.is_home() { super::island_menu::offered(self.lang.shown(), super::sysstate::has_battery(cx)) } else { Vec::new() };
        let tray = self.mon.is_home() && super::tray_strip::shape(cx).is_some();
        let req = super::island_menu::MenuRequest { kind: Kind::Right, spot, mon: self.mon, offered, tray, anchor_x: x as f32, glass: self.glass.clone(), ime: None };
        cx.spawn(async move |_, cx| {
            let ime = cx
                .background_executor()
                .spawn(async move {
                    use rf_win::inputlang as il;
                    let tools = il::methods_of(&il::layouts(), &il::ime_tools(), il::layout_name);
                    let active = il::of_foreground().and_then(|(_, layout)| il::active_method(&tools, layout));
                    // (each IME's own icon, read from its file, for its row; a keyboard layout has none)
                    let icons: Vec<_> = tools
                        .iter()
                        .map(|t| t.icon.clone().and_then(|(file, index)| super::icons::load_bgra(&[rf_win::dock::IconSource::Resource { file, index }], IME_ICON_PX)))
                        .collect();
                    // (each row's language by the name Windows' list gives it, and a keyboard layout's short name for its icon's place)
                    let langs = tools.iter().map(|t| il::language_name(t.lang)).collect();
                    let codes = tools.iter().map(|t| if t.layout != 0 { il::code(t.layout) } else { String::new() }).collect();
                    // (nothing to list, as when the layouts could not be read: the button's usual menu instead of an empty one)
                    let only = !tools.is_empty();
                    (super::island_menu::ImeMenu { target: None, tools, active, switch: true, only, icons: Vec::new(), langs, codes }, icons)
                })
                .await;
            let (mut ime, icons) = ime;
            ime.icons = icons.into_iter().map(|b| b.and_then(super::icons::to_image)).collect();
            cx.update(|cx| super::island_menu::open(super::island_menu::MenuRequest { ime: Some(ime), ..req }, cx));
        })
        .detach();
    }

    /// A left press at `at`: the second of a double click on the empty glass shows the desktop (again: brings the windows back), as
    /// the island's menu says beside "Masaüstünü göster".
    fn left_down(&mut self, at: Point<Pixels>, clicks: usize, cx: &mut Context<Self>) {
        if clicks == 2 && self.spot_at(at, false, cx) == Some(super::island_menu::Spot::Glass) {
            crate::shell::keylayer::toggle_show_desktop();
        }
    }

    /// What is at `at` (the window's logical px): the empty glass (the "Show desktop" strip counts as glass, and for a right click
    /// `for_menu = true` the tray overflow chevron counts as glass too), one of the island's own symbols, the clock or the bell.
    /// `None` off the glass and on a tray icon (and on the chevron for a left double click, so double-clicking it never minimizes windows).
    /// The control under `at`, by its place in [`Self::controls`] (tray cells first).
    fn spot_hit(&self, at: Point<Pixels>, cx: &App) -> Option<usize> {
        let (point, height) = self.glass_point(at, cx);
        let down = (height - rf_win::dock::layout::SIDE_HEIGHT) / 2.0;
        self.controls(cx).iter().position(|b| point.0 >= b[0] && point.0 < b[0] + b[2] && point.1 >= b[1] + down && point.1 < b[1] + down + b[3])
    }

    /// `at` (the window's logical px) in dock units from the glass's corner, and the glass's height in them.
    fn glass_point(&self, at: Point<Pixels>, cx: &App) -> ((f32, f32), f32) {
        let k = super::host::side_size_on(self.mon, cx);
        let [ml, mt, ..] = super::host::insets_on(self.mon, Kind::Right, cx).margins;
        let left_off = if super::host::split_mode(cx) { super::host::split_top_left_width(self.mon, cx) } else { 0.0 };
        let point = ((f32::from(at.x) - ml) / k - left_off, (f32::from(at.y) - mt) / k);
        let point = if super::host::vertical(cx) { (point.1, point.0) } else { point };
        (point, super::host::side_height_on(self.mon, cx))
    }

    fn spot_at(&self, at: Point<Pixels>, for_menu: bool, cx: &App) -> Option<super::island_menu::Spot> {
        use super::island_menu::Spot;
        let (point, height) = self.glass_point(at, cx);
        if point.0 < 0.0 {
            return Some(Spot::Glass);
        }
        let width = self.wanted_width(cx);
        let controls = self.controls(cx);
        if super::empty::side_is_empty(width, height, &controls, point) {
            return Some(Spot::Glass);
        }
        let hit = self.spot_hit(at, cx)?;
        if !self.mon.is_home() {
            return Some(if hit == 0 { Spot::Clock } else { Spot::Bell });
        }
        let shape = super::tray_strip::shape(cx);
        let visible = shape.map_or(0, |s| s.visible);
        let has_chevron = shape.is_some_and(|s| s.chevron);
        let buttons = self.status_buttons(cx);
        classify_home_hit(hit, visible, has_chevron, &buttons, for_menu)
    }

    /// The boxes of the island's controls, dock units from its glass's top left corner (`empty.rs`).
    fn controls(&self, cx: &App) -> Vec<[f32; 4]> {
        let clock_width = if super::host::vertical(cx) { plan::CLOCK_H } else { plan::clock_width(&self.lines) };
        if self.mon.is_home() {
            let shape = super::tray_strip::shape(cx);
            let buttons = self.status_buttons(cx).len();
            let mut c = super::empty::right_controls(clock_width, shape, self.tray_extra, buttons);
            // the coffee button is drawn in front of the status buttons and is not one of these boxes (its own handlers take the click)
            place_awake(&mut c, shape.map_or(0, |s| s.visible + usize::from(s.chevron)), buttons);
            // the "Show desktop" strip after the bell (the last box), the island's full height
            if show_desktop_on(cx)
                && let Some(bell) = c.last().copied()
            {
                c.push([bell[0] + bell[2] + plan::RIGHT_GAP, 0.0, plan::SHOW_DESKTOP_W, super::host::side_height_on(self.mon, cx)]);
            }
            c
        } else {
            let mut c = super::empty::right_controls_secondary(clock_width, self.content.bell);
            place_awake(&mut c, 0, 0);
            c
        }
    }

    /// The pointer rests on (`on`) or left one of the island's own controls: the tray's tooltip window shows its name above it, as
    /// Windows' taskbar does for its symbols and its clock (issue 147: "The icons in the right dock don't show a tooltip when hovering
    /// over them"). A toolkit tooltip cannot be used: it is drawn inside the island's window, which is cut to the island's shape.
    fn own_hover(&mut self, which: OwnTip, on: bool, cx: &mut Context<Self>) {
        if !on {
            // (moving from one control to the next is a leave and then an enter: the tip is told only if nothing was entered)
            self.tip_on = self.tip_on.filter(|t| *t != which);
            cx.spawn(async move |this, cx| {
                let still = this.update(cx, |me, _| me.tip_on.is_some()).unwrap_or(false);
                if !still {
                    let _ = cx.update(|cx| super::tray_tip::hover(None, cx));
                }
            })
            .detach();
            return;
        }
        self.tip_on = Some(which);
        let anchor = self.own_anchor(which, cx);
        super::tray_tip::hover(anchor, cx);
    }

    /// Where one of the island's own controls is on the screen (device px), with its tip's text.
    fn own_anchor(&self, which: OwnTip, cx: &App) -> Option<super::tray_tip::Anchor> {
        if let OwnTip::Button(id) = which {
            return button_anchor(self.mon, Kind::Right, id, button_name(id)?.to_string(), cx);
        }
        let glass = rf_win::dock::layout::edge_axes(super::host::current_glass_rect_on(self.mon, Kind::Right, cx)?, super::host::side_edge(cx));
        let unit = super::host::side_unit_on(self.mon, cx)?;
        let clock_w = if super::host::vertical(cx) { plan::CLOCK_H } else { plan::clock_width(&self.lines) };
        let (controls, first_button) = if self.mon.is_home() {
            let shape = super::tray_strip::shape(cx);
            let cells = shape.map_or(0, |s| s.visible + usize::from(s.chevron));
            let buttons = self.status_buttons(cx).len();
            let mut controls = super::empty::right_controls(clock_w, shape, self.tray_extra, buttons);
            place_awake(&mut controls, cells, buttons);
            (controls, cells)
        } else {
            let mut controls = super::empty::right_controls_secondary(clock_w, self.content.bell);
            place_awake(&mut controls, 0, 0);
            (controls, 0)
        };
        let buttons = self.status_buttons(cx);
        let clock_ix = if self.mon.is_home() { first_button + buttons.len() } else { 0 };
        let (ix, text) = match which {
            OwnTip::Status(s) => (
                first_button + buttons.iter().position(|b| *b == s)?,
                // (the battery says its level and what it is doing, as Windows' own does)
                match s {
                    Status::Battery => super::sysstate::battery_tip(cx),
                    // (the volume says its level, as Windows' own symbol does: issue 147, "the Volume % when changing the volume")
                    Status::Volume => volume_tip(rf_win::sysstatus::audio::snapshot().filter(|a| a.available).map(|a| (a.volume, a.muted))),
                    // (the IME's mode by its name, as Windows' own symbol says it; the symbol itself for an IME whose modes have no
                    // name here)
                    Status::ImeMode if self.ime_off() => crate::t!("IME devre dışı").to_string(),
                    Status::ImeMode => self.lang.mode.map_or_else(|| self.lang.ime.clone(), |m| super::island_menu::mode_name(m).to_string()),
                    // (the input language with an IME: the IME in use by its name, when it can be told)
                    Status::Language if self.lang.ime_layout => self.lang.tool.as_ref().map_or_else(|| super::status_card::name(s).to_string(), |t| t.name.clone()),
                    _ => super::status_card::name(s).to_string(),
                },
            ),
            OwnTip::Clock => {
                let base = rf_win::dock::clock::long_date().unwrap_or_else(|| self.lines.date.clone());
                let details = cx
                    .try_global::<crate::settings::Settings>()
                    .is_none_or(|st| st.dock_top_pill.bar_show_clock_details);
                let text = if details {
                    use chrono::Datelike as _;
                    let wk = chrono::Local::now().iso_week().week();
                    let up = cx
                        .try_global::<super::sysstate::SysState>()
                        .and_then(|s| s.stats)
                        .map(|st| st.uptime_secs)
                        .unwrap_or(0);
                    if up > 0 {
                        format!("{base}  ·  W{wk}  ·  Up {}", format_uptime_short(up))
                    } else {
                        format!("{base}  ·  W{wk}")
                    }
                } else {
                    base
                };
                (clock_ix, text)
            }
            OwnTip::Bell => (clock_ix + 1, crate::t!("Bildirimler").to_string()),
            OwnTip::ShowDesktop => (clock_ix + 2, crate::t!("Masaüstünü göster").to_string()),
            OwnTip::Button(_) => return None,
        };
        let b = match (which, controls.get(ix).copied()) {
            (_, Some(b)) => b,
            // (the "Show desktop" strip is not among the controls: it stands after the bell, the island's full height)
            (OwnTip::ShowDesktop, None) => {
                let bell = controls.last().copied()?;
                [bell[0] + bell[2] + plan::RIGHT_GAP, 0.0, plan::SHOW_DESKTOP_W, super::host::side_height_on(self.mon, cx)]
            }
            _ => return None,
        };
        let d = |v: f32| rf_win::dock::layout::px(v, unit);
        let edge = super::host::side_edge(cx);
        let logical = rf_win::dock::layout::edge_axes(glass, edge);
        let down = (super::host::side_height_on(self.mon, cx) - rf_win::dock::layout::SIDE_HEIGHT) / 2.0;
        let rect = rf_win::dock::layout::edge_axes(rf_win::dock::layout::Rect::from_xywh(logical.left + d(b[0]), logical.top + d(b[1] + if super::host::vertical(cx) { down } else { 0.0 }), d(b[2]), d(b[3])), edge);
        Some(super::tray_tip::Anchor { key: which.key(), text, rect, clear_top: glass.top.min(rect.top) })
    }

    /// The island's glass (the tray strip's tips take its tone).
    pub fn island_glass(&self) -> Rc<RefCell<IslandGlass>> {
        self.glass.clone()
    }

    /// The focus the island's keys go to while the keyboard is in the tray strip.
    pub fn focus_handle(&self) -> Option<FocusHandle> {
        self.focus.clone()
    }
}

fn format_uptime_short(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    if days > 0 {
        format!("{days}d {hours}h {mins}m")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else {
        format!("{mins}m")
    }
}

fn show_clock_details_osd(cx: &mut App) {
    use chrono::Datelike as _;
    let wk = chrono::Local::now().iso_week().week();
    let up = cx
        .try_global::<super::sysstate::SysState>()
        .and_then(|s| s.stats)
        .map(|st| st.uptime_secs)
        .unwrap_or(0);
    let label = if up > 0 {
        format!("Week {wk} · Up {}", format_uptime_short(up))
    } else {
        format!("Week {wk}")
    };
    super::osd::show(super::osd::OsdKind::Info(L::Clock, label));
}

/// What a click on one of the island's own buttons does: safe removal opens our own panel with the drives, Windows Security opens
/// that app, the network and the volume symbol open the control centre. (The input language is the island's own:
/// `RightIsland::open_methods_menu`; the island does not take the focus, so the window the user types in is still in front.)
fn run_status(which: Status, cx: &mut App) {
    match which {
        Status::Eject => super::panel::toggle_eject(cx),
        Status::Security => super::panel_parts::open_uri("windowsdefender:"),
        // (the island's own: `RightIsland::open_methods_menu`, `RightIsland::toggle_ime`)
        Status::Language | Status::ImeMode => {}
        Status::Network | Status::Volume | Status::Battery => open_controls(cx),
    }
}

/// Moves the controls that sit after the tray by the coffee button drawn in front of them, so a click still lands on the clock,
/// the bell and the status symbols. The coffee button is not a box here: its own handlers take the click, and Shift+right click
/// falls through to the empty glass.
fn place_awake(controls: &mut [[f32; 4]], tray_cells: usize, buttons: usize) {
    let shift = plan::awake_block(buttons);
    for b in controls.iter_mut().skip(tray_cells) {
        b[0] += shift;
    }
}

/// The coffee button changed, or a timed session may have ended: draw the islands and the control centre again, and once more when a
/// timed session runs out. Deferred, because this is called from a click on one of those views.
pub fn refresh_awake(cx: &mut App) {
    cx.defer(|cx| {
        paint_awake(cx);
        let Some(ms) = rf_win::sysstatus::toggles::remaining_ms() else { return };
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_millis(ms.saturating_add(40))).await;
            let _ = cx.update(paint_awake);
        })
        .detach();
    });
}

fn paint_awake(cx: &mut App) {
    for island in super::host::right_islands(cx) {
        island.update(cx, |_, cx| cx.notify());
    }
    super::panel::redraw(rf_win::dock::panel::PanelId::CONTROL_CENTRE, cx);
}

/// The keep-awake coffee button. A click holds the screen on for the duration chosen last (indefinitely until one is chosen).
/// A right click opens that list. Shift+right click falls through to the island's own menu.
fn awake_button(pal: Palette, emperor: bool, show_timer: bool, k: f32, vertical: bool, mon: MonId, glass: Rc<RefCell<IslandGlass>>, hbind: &super::hover_anim::HoverBind, cx: &mut Context<RightIsland>) -> impl IntoElement {
    let on = rf_win::sysstatus::toggles::is_awake();
    let rem_min = (on && show_timer && !vertical)
        .then(|| rf_win::sysstatus::toggles::remaining_ms())
        .flatten()
        .map(|ms| (ms / 60_000).max(1));
    let (hover, pressed) = (pal.hover_fill().hsla(), pal.press_plate().hsla());
    let accent: Hsla = if emperor {
        gpui_kit::rgb(0xC59B27).into()
    } else {
        gpui_kit::rgb(super::host::env_on(mon, cx).accent).into()
    };
    let icon = if emperor || on { accent } else { pal.text().hsla() };
    hbind
        .wire(
            div()
                .id("dock-awake")
                .when(!vertical, |d| d.mr(px(plan::RIGHT_GAP * k)))
                .when(vertical, |d| d.mb(px(plan::RIGHT_GAP * k)))
                .h(px(plan::BUTTON * k))
                .when(rem_min.is_none(), |d| d.w(px(plan::BUTTON * k)))
                .when(rem_min.is_some(), |d| d.px(px(6. * k)).gap(px(4. * k)))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8. * k))
                .cursor_pointer()
                .active(move |s| s.bg(pressed)),
            super::hover_anim::key("dock-awake"),
            None,
            hover,
        )
        .child(Icon::new(L::Coffee).size(px(STATUS_GLYPH * k)).text_color(icon))
        .when_some(rem_min, |d, mins| {
            d.child(div().text_size(px(11.0 * k)).font_weight(FontWeight::SEMIBOLD).text_color(icon).child(SharedString::from(format!("{mins}m"))))
        })
        .on_mouse_down(MouseButton::Left, cx.listener(move |_, _: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            super::tray_tip::press(cx);
            rf_win::sysstatus::toggles::set_awake(!rf_win::sysstatus::toggles::is_awake());
            super::osd::show(super::osd::OsdKind::Toggle(L::Coffee, "EasyAwake", rf_win::sysstatus::toggles::is_awake()));
            refresh_awake(cx);
        }))
        .on_mouse_up(MouseButton::Right, cx.listener(move |_, ev: &MouseUpEvent, _, cx| {
            if ev.modifiers.shift {
                return;
            }
            cx.stop_propagation();
            let Some((x, _)) = geo::cursor() else { return };
            super::island_menu::open(
                super::island_menu::MenuRequest {
                    kind: Kind::Right,
                    spot: super::island_menu::Spot::Awake,
                    mon,
                    offered: Vec::new(),
                    tray: false,
                    anchor_x: x as f32,
                    glass: glass.clone(),
                    ime: None,
                },
                cx,
            );
        }))
}

/// One of the island's own buttons as it looks; what it does is `run_status`, started by the island when a press ends on it
/// (`RightIsland::status_poll`), because the same press may turn into a drag. (`k` is the dock's size factor: the lengths are dock
/// units.)
fn icon_button_tinted(id: &'static str, icon: L, pal: Palette, emperor: bool, k: f32, hbind: &super::hover_anim::HoverBind) -> impl IntoElement {
    let (hover, pressed) = (pal.hover_fill().hsla(), pal.press_plate().hsla());
    let col: Hsla = if emperor { rgb(0xC59B27).into() } else { pal.text().hsla() };
    hbind
        .wire(
            div()
                .id(id)
                .size(px(plan::BUTTON * k))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8. * k))
                .cursor_pointer()
                .active(move |s| s.bg(pressed)),
            super::hover_anim::key(id),
            None,
            hover,
        )
        // (18, not 16: the island's symbols looked small for its height, issue 455)
        .child(Icon::new(icon).size(px(STATUS_GLYPH * k)).text_color(col))
}

fn battery_tone_color(snap: &rf_win::sysstatus::power::BatterySnapshot, pal: Palette, emperor: bool) -> gpui::Hsla {
    if emperor {
        return rgb(0xC59B27).into();
    }
    match super::cc_model::battery_tone(snap) {
        super::cc_model::BatteryTone::Plain => pal.text().hsla(),
        super::cc_model::BatteryTone::Charging => gpui::rgb(0x22C55E).into(),
        super::cc_model::BatteryTone::PluggedBypass => gpui::rgb(0x38BDF8).into(),
        super::cc_model::BatteryTone::Low => gpui::rgb(0xF59E0B).into(),
        super::cc_model::BatteryTone::Critical => gpui::rgb(0xEF4444).into(),
    }
}

/// Crisp proportional battery gauge: rounded shell with terminal nub, exact fill bar, and charging/AC badge.
fn battery_glyph(snap: &rf_win::sysstatus::power::BatterySnapshot, color: Hsla, k: f32) -> gpui::AnyElement {
    let pct = snap.percent.unwrap_or(50).min(100);
    let frac = (f32::from(pct) / 100.0).clamp(0.08, 1.0);
    let fill_col = Hsla { a: if snap.charging || snap.on_ac { 0.88 } else { 0.94 }, ..color };
    let border_col = Hsla { a: 0.72, ..color };
    let nub_col = Hsla { a: 0.62, ..color };
    let badge = if snap.charging {
        Some(L::Zap)
    } else if snap.on_ac {
        Some(L::PlugZap)
    } else {
        None
    };

    h_flex()
        .items_center()
        .gap(px(1.2 * k))
        .flex_shrink_0()
        .child(
            div()
                .relative()
                .w(px(20.0 * k))
                .h(px(11.0 * k))
                .p(px(1.5 * k))
                .rounded(px(3.0 * k))
                .border_1()
                .border_color(border_col)
                .flex()
                .items_center()
                .child(div().w(relative(frac)).h_full().rounded(px(1.5 * k)).bg(fill_col))
                .when_some(badge, |d, ic| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(ic).size(px(8.0 * k)).text_color(rgb(0xFFFFFF))),
                    )
                }),
        )
        .child(div().w(px(1.8 * k)).h(px(5.0 * k)).rounded_r(px(1.2 * k)).bg(nub_col))
        .into_any_element()
}

/// The battery button: its symbol alone, or (`dock_battery_level`) a symbol with the percentage — side-by-side in EasyBar
/// (`side_by_side = true`), or stacked in the compact island. Colour-coded across charging, AC bypass, <40% orange, and <20% red.
fn battery_button_tinted(cx: &App, pal: Palette, emperor: bool, side_by_side: bool, k: f32, hbind: &super::hover_anim::HoverBind) -> gpui::AnyElement {
    let level = cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_battery_level);
    let snap = cx.try_global::<super::sysstate::SysState>().map(|s| s.battery).unwrap_or_default();
    let color = battery_tone_color(&snap, pal, emperor);
    let (hover, pressed) = (pal.hover_fill().hsla(), pal.press_plate().hsla());
    if !level {
        return hbind
            .wire(
                div()
                    .id("dock-battery")
                    .size(px(plan::BUTTON * k))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8. * k))
                    .cursor_pointer()
                    .active(move |s| s.bg(pressed)),
                super::hover_anim::key("dock-battery"),
                None,
                hover,
            )
            .on_mouse_down(MouseButton::Middle, move |_, _, cx| {
                cx.stop_propagation();
                super::sysstate::toggle_power_mode(cx);
            })
            .child(battery_glyph(&snap, color, k * 1.05))
            .into_any_element();
    }
    if side_by_side {
        let mut b = hbind
            .wire(
                div()
                    .id("dock-battery")
                    .h(px(plan::BUTTON * k))
                    .w(px(58. * k))
                    .px(px(4. * k))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(4. * k))
                    .rounded(px(8. * k))
                    .cursor_pointer()
                    .active(move |s| s.bg(pressed)),
                super::hover_anim::key("dock-battery"),
                None,
                hover,
            )
            .on_mouse_down(MouseButton::Middle, move |_, _, cx| {
                cx.stop_propagation();
                super::sysstate::toggle_power_mode(cx);
            })
            .child(battery_glyph(&snap, color, k * 0.92));
        if let Some(p) = snap.percent {
            b = b.child(
                div().text_size(px(11. * k)).line_height(px(12. * k)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(color).child(SharedString::from(format!("{p}%"))),
            );
        }
        return b.into_any_element();
    }
    let mut b = hbind
        .wire(
            div()
                .id("dock-battery")
                .size(px(plan::BUTTON * k))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2. * k))
                .rounded(px(8. * k))
                .cursor_pointer()
                .active(move |s| s.bg(pressed)),
            super::hover_anim::key("dock-battery"),
            None,
            hover,
        )
        .child(battery_glyph(&snap, color, k * 0.85));
    if let Some(p) = snap.percent {
        b = b.child(
            div().text_size(px(9. * k)).line_height(px(10. * k)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(color).child(SharedString::from(format!("{p}%"))),
        );
    }
    b.into_any_element()
}

/// The input language as the island reads it. `RUSTYFILES_DOCK_LANG=ENG` stands in for a second keyboard layout on a PC that has one,
/// so that the button can be looked at there (a developer's switch: a click still asks the window in front, which then has nothing
/// to switch to).
fn read_language() -> rf_win::inputlang::Current {
    match std::env::var("RUSTYFILES_DOCK_LANG") {
        Ok(code) if !code.trim().is_empty() => rf_win::inputlang::Current { layouts: 2, methods: 2, code: rf_win::inputlang::short_code(&code, ""), ..Default::default() },
        _ => rf_win::inputlang::current(),
    }
}

/// The input-language button: the language's short name ("TUR", "ENG") in a button of the others' size, as Windows' taskbar writes it.
/// The IME's mode button is the same with the IME's symbol ("あ", "A", "中"), larger, as Windows' does (`id` tells them apart).
/// Before the first reading with a window in front there is no name yet: the symbol stands in.
fn lang_button(id: &'static str, code: &str, pal: Palette, emperor: bool, k: f32, hbind: &super::hover_anim::HoverBind) -> gpui::AnyElement {
    if code.is_empty() {
        return icon_button_tinted(id, L::Languages, pal, emperor, k, hbind).into_any_element();
    }
    let (hover, pressed) = (pal.hover_fill().hsla(), pal.press_plate().hsla());
    let (size, line) = if code.chars().count() == 1 { (14., 18.) } else { (11., 14.) };
    let text_col: Hsla = if emperor { rgb(0xC59B27).into() } else { pal.text().hsla() };
    hbind
        .wire(
            div()
                .id(id)
                .size(px(plan::BUTTON * k))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8. * k))
                .cursor_pointer()
                .active(move |s| s.bg(pressed)),
            super::hover_anim::key(id),
            None,
            hover,
        )
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(text_col)
        .child(div().text_size(px(size * k)).line_height(px(line * k)).child(SharedString::from(code.to_string())))
        .into_any_element()
}

/// The input language's button while the window in front types through an IME: the IME in use by its own icon, as Windows' taskbar
/// shows it (`rf_win::inputlang::active_tool`); a keyboard while the IME in use cannot be told (with "a different input method for
/// each app window" on) or its icon is not read yet.
fn ime_button(icon: Option<std::sync::Arc<RenderImage>>, pal: Palette, emperor: bool, k: f32, hbind: &super::hover_anim::HoverBind) -> gpui::AnyElement {
    let Some(icon) = icon else { return icon_button_tinted("dock-ime", L::Keyboard, pal, emperor, k, hbind).into_any_element() };
    let (hover, pressed) = (pal.hover_fill().hsla(), pal.press_plate().hsla());
    hbind
        .wire(
            div()
                .id("dock-ime")
                .size(px(plan::BUTTON * k))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8. * k))
                .cursor_pointer()
                .active(move |s| s.bg(pressed)),
            super::hover_anim::key("dock-ime"),
            None,
            hover,
        )
        .child(gpui_kit::img(icon).size(px(20. * k)))
        .into_any_element()
}

/// Whether the symbols open our own control centre (the setting "rustyfiles denetim merkezini kullan"; on by default).
fn own_control_centre(cx: &App) -> bool {
    cx.try_global::<crate::settings::Settings>().is_none_or(|s| s.dock_own_control_centre)
}

/// Whether the clock opens our own calendar (the setting "rustyfiles takvimini kullan"; on by default).
fn own_calendar(cx: &App) -> bool {
    cx.try_global::<crate::settings::Settings>().is_none_or(|s| s.dock_own_calendar)
}

/// Whether the bell opens our own notification panel (the setting "rustyfiles bildirim panelini kullan"; on by default).
fn own_notifications(cx: &App) -> bool {
    cx.try_global::<crate::settings::Settings>().is_none_or(|s| s.dock_own_notifications)
}

/// What a click on the clock does: our calendar, or Windows' notification centre and calendar (Win+N) as before.
fn open_calendar(mon: MonId, cx: &mut App) {
    if own_calendar(cx) {
        super::panel::toggle_calendar_on(mon, cx);
    } else {
        rf_win::dock::triggers::notification_center();
    }
}

/// What a click on the bell does: our notification panel, or Windows' notification centre (Win+N) as before.
fn open_notifications(mon: MonId, cx: &mut App) {
    if own_notifications(cx) {
        super::panel::toggle_notifications_on(mon, cx);
    } else {
        rf_win::dock::triggers::notification_center();
    }
}

/// The setting "Saatte saniyeleri göster".
pub fn clock_seconds_on(cx: &App) -> bool {
    cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_clock_seconds)
}

/// The setting "Masaüstünü göster şeridi" (issue 127).
fn show_desktop_on(cx: &App) -> bool {
    cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_show_desktop)
}

/// The "Show desktop" strip: a thin bar with a hairline on its left, as at the end of Windows' taskbar. A click minimizes every window
/// and shows the desktop, the next one brings them back (Win+D's own toggle, `shell::keylayer`).
fn show_desktop_strip(pal: Palette, k: f32, vertical: bool, hbind: &super::hover_anim::HoverBind) -> impl IntoElement {
    hbind
        .wire(
            div()
                .id("dock-show-desktop")
                .when(!vertical, |d| d.ml(px(plan::RIGHT_GAP * k)).w(px(plan::SHOW_DESKTOP_W * k)).h(px(plan::BUTTON * k)))
                .when(vertical, |d| d.mt(px(plan::RIGHT_GAP * k)).h(px(plan::SHOW_DESKTOP_W * k)).w(px(plan::BUTTON * k)))
                .flex_shrink_0()
                .rounded(px(3. * k))
                .border_l_1()
                .border_color(pal.separator().hsla()),
            super::hover_anim::key("dock-show-desktop"),
            None,
            pal.hover_fill().hsla(),
        )
        .on_click(|_, _, _| crate::shell::keylayer::toggle_show_desktop())
}

/// The bar's buttons that are named by a tooltip (their hover key's tag, and the name).
const BUTTON_NAMES: &[(&str, &str)] = &[
    ("easybar-net-btn", "Ağ"),
    ("easybar-ssd-btn", "Disk"),
    ("easybar-mem-btn", "Bellek"),
    ("easybar-cpu-btn", "İşlemci"),
    ("easybar-gpu-btn", "Ekran kartı"),
    ("easybar-sens-btn", "Sıcaklık ve fanlar"),
    ("easybar-bat-btn", "Pil"),
    ("top-pill-start", "Başlat"),
    ("menubar-start-btn", "Başlat"),
    ("top-pill-search", "Ara"),
    ("menubar-search-btn", "Ara"),
    ("top-pill-sysmon-btn", "EasyStats"),
    ("top-pill-idle-sysmon", "EasyStats"),
    ("easybar-privacy-btn", "Mikrofon veya kamera kullanılıyor"),
    ("easybar-power-btn", "Güç modu"),
    ("easybar-snip-btn", "Ekran alıntısı (EasySnip)"),
    ("easybar-clip-btn", "Pano geçmişi"),
    ("easybar-pocket-btn", "EasyPocket"),
    ("easybar-space-btn", "Sonraki masaüstü"),
    ("easybar-note-btn", "EasyNote"),
    ("easybar-dark-btn", "Açık veya koyu tema"),
    ("easybar-weather-btn", "Hava durumu"),
    ("easybar-media-pill", "Şimdi çalınıyor"),
    ("easybar-media-src", "Oynatıcıyı aç"),
    ("easybar-media-prev", "Önceki parça"),
    ("easybar-media-play", "Oynat veya duraklat"),
    ("easybar-media-next", "Sonraki parça"),
    ("menubar-brand-btn", "EasyShell ayarları"),
    ("menubar-fg-app", "Pencere menüsü"),
    ("menubar-snap-l", "Sola yasla"),
    ("menubar-snap-r", "Sağa yasla"),
    ("menubar-snap-t", "Üst yarıya yasla"),
    ("menubar-snap-b", "Alt yarıya yasla"),
    ("menubar-snap-c", "Ortala"),
    ("menubar-snap-m", "Ekranı kapla"),
    ("menubar-snap-pin", "Her zaman üstte"),
    ("dock-awake", "EasyAwake"),
];

/// The menu of the program named on the bar: what can be done with the window in front.
fn window_menu(hwnd: isize, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    use crate::fluent_menu::{Item, Menu, MenuIcon};
    use rf_win::dock::winops::{self, SnapSide};
    let snap = |label: &'static str, icon: L, side: SnapSide| Item::action(label, MenuIcon::Lucide(icon), move |_, _| winops::snap_window(hwnd, side));
    let items = vec![
        Item::action(t!("Simge durumuna küçült"), MenuIcon::Lucide(L::Minus), move |_, _| winops::toggle_minimize_hwnd(hwnd)),
        snap(t!("Ekranı kapla"), L::Maximize2, SnapSide::Maximize),
        snap(t!("Sola yasla"), L::PanelLeft, SnapSide::Left),
        snap(t!("Sağa yasla"), L::PanelRight, SnapSide::Right),
        snap(t!("Ortala"), L::Square, SnapSide::Center),
        Item::action(t!("Her zaman üstte"), MenuIcon::Lucide(L::Pin), move |_, cx| {
            let on = winops::toggle_always_on_top(hwnd);
            super::osd::show(super::osd::OsdKind::Toggle(L::Pin, "Always on Top", on));
            cx.refresh_windows();
        })
        .checked(winops::is_always_on_top(hwnd)),
        Item::Separator,
        Item::action(t!("Kapat"), MenuIcon::Lucide(L::X), move |_, _| {
            if let Some(w) = winops::WinRef::of(hwnd) {
                winops::close_window(w);
            }
        }),
    ];
    crate::fluent_menu::show(Menu { quick: Vec::new(), items }, at, window, cx);
}

fn button_name(id: u64) -> Option<&'static str> {
    BUTTON_NAMES.iter().find(|(tag, _)| super::hover_anim::key(tag) == id).map(|(_, name)| crate::i18n::t(name))
}

/// Where a tip for the button under the pointer stands: at the pointer, clear of the island's glass.
pub(super) fn button_anchor(mon: MonId, kind: Kind, id: u64, text: String, cx: &App) -> Option<super::tray_tip::Anchor> {
    use rf_win::dock::layout::Rect;
    let (x, y) = rf_win::dock::panel::cursor()?;
    let glass = super::host::current_glass_rect_on(mon, kind, cx)?;
    let rect = if super::host::vertical(cx) { Rect::from_xywh(glass.left, y - 8, glass.width(), 16) } else { Rect::from_xywh(x - 8, glass.top, 16, glass.height()) };
    Some(super::tray_tip::Anchor { key: id, text, rect, clear_top: glass.top.min(rect.top) })
}

/// One of the island's own controls that has a tooltip (`RightIsland::own_hover`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OwnTip {
    Status(Status),
    Clock,
    Bell,
    ShowDesktop,
    /// A button of the bar, by its hover key ([`BUTTON_NAMES`]).
    Button(u64),
}

impl OwnTip {
    /// The tip machine's key: apart from every tray icon's (theirs are hashes; the chevron's is `u64::MAX`).
    fn key(self) -> super::tray_source::IconKey {
        let n = match self {
            OwnTip::Status(s) => 4 + s as u64,
            OwnTip::Clock => 1,
            OwnTip::Bell => 2,
            OwnTip::ShowDesktop => 3,
            OwnTip::Button(id) => return id,
        };
        u64::MAX - 0x100 - n
    }
}

static DND_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn is_dnd() -> bool {
    DND_ACTIVE.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_dnd(on: bool) {
    DND_ACTIVE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The bell, wearing its badge while there are notifications (suppressed while Do Not Disturb is active).
/// Right-click toggles Do Not Disturb (`BellOff`) without interfering with Shift+Right-click island menu.
fn bell_button(pal: Palette, emperor: bool, dnd_pref: bool, badge: Option<usize>, k: f32, open: bool, hbind: &super::hover_anim::HoverBind, on_click: impl Fn(&mut App) + 'static) -> impl IntoElement {
    let (hover, pressed) = (pal.hover_fill().hsla(), pal.press_plate().hsla());
    let dnd = dnd_pref || is_dnd();
    DND_ACTIVE.store(dnd, std::sync::atomic::Ordering::Relaxed);
    let badge = if dnd { None } else { badge };
    // the accent the app wears (Settings > Appearance moves it, and the Windows accent is the default) with the colour that goes on
    // it, as the dock's panels take their pair: `Look`'s two colours.
    let look = super::panel_parts::Look::of(pal);
    let bell_col: Hsla = if emperor { rgb(0xC59B27).into() } else if open { look.accent } else if dnd { pal.text_secondary().hsla() } else { pal.text().hsla() };
    let badge_bg: Hsla = if emperor { rgb(0xC59B27).into() } else { look.accent };
    let badge_fg: Hsla = if emperor { rgb(0xFFFFFF).into() } else { look.on_accent };
    hbind
        .wire(
            div()
                .id("dock-bell")
                .relative()
                .size(px(plan::BUTTON * k))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8. * k))
                .cursor_pointer()
                .active(move |s| s.bg(pressed)),
            super::hover_anim::key("dock-bell"),
            open.then_some(Hsla { a: 0.18, ..badge_bg }),
            hover,
        )
        .child(Icon::new(if dnd { L::BellOff } else { L::Bell }).size(px(STATUS_GLYPH * k)).text_color(bell_col))
        .when_some(badge, |d, count| {
            d.child(
                div()
                    .absolute()
                    .top(px(BELL_BADGE_TOP * k))
                    .right(px(BELL_BADGE_RIGHT * k))
                    .h(px(BELL_BADGE_H * k))
                    .min_w(px(BELL_BADGE_H * k))
                    .px(px(BELL_BADGE_PAD * k))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(badge_bg)
                    .text_color(badge_fg)
                    .text_size(px(BELL_BADGE_TEXT * k))
                    .line_height(px(BELL_BADGE_TEXT * 1.2 * k))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(badge_text(count)),
            )
        })
        .on_click(move |_, _, cx| on_click(cx))
        .on_mouse_up(MouseButton::Right, |ev: &MouseUpEvent, _, cx| {
            if ev.modifiers.shift {
                return;
            }
            cx.stop_propagation();
            let next = !is_dnd();
            set_dnd(next);
            crate::settings::update(cx, |st| st.dock_dnd = next);
            super::osd::show(super::osd::OsdKind::Toggle(L::BellOff, "Do Not Disturb", next));
            cx.refresh_windows();
        })
}

/// What the bell's badge says for `count` notifications: the number, and "99+" from [`BELL_BADGE_MAX`] on (as macOS caps a dock badge
/// it cannot fit).
fn badge_text(count: usize) -> String {
    if count > BELL_BADGE_MAX { format!("{BELL_BADGE_MAX}+") } else { count.to_string() }
}

impl RightIsland {
    /// The wheel was turned over the volume symbol: the system's volume goes 2 % up or down a notch, as over Windows' own symbol (issue
    /// 136). Muting is not touched (Windows does not either).
    fn volume_scrolled(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        let lines = match ev.delta {
            ScrollDelta::Lines(p) => if p.y != 0.0 { p.y } else { p.x },
            ScrollDelta::Pixels(p) => f32::from(p.y) / 16.0,
        };
        let notches = rf_win::appvolume::take_notches(&mut self.vol_rest, rf_win::appvolume::notches_of_lines(lines, rf_win::appvolume::wheel_lines()));
        let Some(now) = rf_win::sysstatus::audio::snapshot().filter(|s| s.available) else { return };
        if notches == 0 {
            return;
        }
        let after = volume_after_notches(now.volume, notches);
        rf_win::sysstatus::audio::set_volume(after);
        cx.stop_propagation();
        // the tip above the symbol says the new level at once (the snapshot may not have it yet)
        if self.tip_on == Some(OwnTip::Status(Status::Volume))
            && let Some(mut anchor) = self.own_anchor(OwnTip::Status(Status::Volume), cx)
        {
            anchor.text = volume_tip(Some((after, now.muted)));
            // After this update, not inside it (issue 193, the dock crashed on a wheel turn over the volume): showing the tip reads
            // this island (its glass), and the toolkit stops the process for a read of an island that is being updated.
            cx.defer(move |cx| {
                super::tray_tip::update(Some(anchor.clone()), cx);
                super::tray_tip::hover(Some(anchor), cx);
            });
        }
    }
}

/// The volume symbol's tip: its name and the level ("Ses: 42 %"), or that it is muted.
fn volume_tip(level: Option<(f32, bool)>) -> String {
    let name = super::status_card::name(Status::Volume);
    match level {
        Some((_, true)) => format!("{name}: {}", crate::t!("Sessiz")),
        Some((v, false)) => format!("{name}: {} %", (v * 100.0).round() as u32),
        None => name.to_string(),
    }
}

/// The volume after `notches` wheel notches from `volume` (0.0 to 1.0): 2 % a notch, as Windows' own symbol does.
fn volume_after_notches(volume: f32, notches: i32) -> f32 {
    ((volume * 50.0).round() + notches as f32).clamp(0.0, 50.0) / 50.0
}

/// What a click on the network or the volume symbol does (the symbols are the primary monitor's).
fn open_controls(cx: &mut App) {
    if own_control_centre(cx) {
        super::panel::toggle_control_centre_on(MonId::HOME, cx);
    } else {
        rf_win::dock::triggers::quick_settings();
    }
}

/// A right click on the volume symbol: the output devices, to choose the one Windows plays to (issue 22). Our control centre opens
/// with its list of them open; with Windows' own quick settings in use, it is Windows' sound page.
fn open_output_devices(cx: &mut App) {
    if own_control_centre(cx) {
        super::panel::show_output_devices_on(MonId::HOME, cx);
    } else {
        super::panel_parts::open_uri("ms-settings:sound");
    }
}

impl Render for RightIsland {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.hwnd == 0 {
            self.hwnd = crate::look::window::hwnd_of(window);
        }
        let hwnd_me = self.hwnd;
        let hbind = super::hover_anim::HoverBind::from_hover(&self.bar_hover, {
            let me = cx.entity().downgrade();
            move |id, on, cx| {
                let _ = me.update(cx, |this, cx| {
                    this.on_bar_hover(id, on, hwnd_me, cx);
                });
            }
        });
        let (pal, fallback) = super::host::frame_palette_raw(&self.glass, window);
        // While a panel's glass has grown out of this island (grow_host.rs) the island's own glass is put away and the whole row stays on
        // the panel's glass: the island paints no fill of its own over it (nothing of the row fades, so no frames are asked for).
        let fallback = fallback && super::grow_host::island_fade(self.mon, Kind::Right, cx).is_none();
        let pal = if !super::host::menu_bar_mode(cx) && super::look::emperor() {
            super::look::Palette { mix: if super::look::emperor_dark() { 0.0 } else { 1.0 } }
        } else {
            pal
        };
        let (hover, pressed) = (pal.hover_fill().hsla(), pal.press_plate().hsla());
        // every length below is a dock unit (the default size's logical px) times the side islands' size factor
        let k = super::host::side_size_on(self.mon, cx);
        // what the layout says this island holds at this monitor's width: the width is reported again from a task, never from inside this render
        // (also when a setting changed what it holds: the "Show desktop" strip)
        if self.sync_content(cx) || (self.wanted_width(cx) - self.reported).abs() > 0.5 {
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |me, cx| {
                    let w = me.wanted_width(cx);
                    if (w - me.reported).abs() > 0.5 {
                        me.reported = w;
                        super::host::set_width(me.mon, Kind::Right, w, cx);
                    }
                });
            })
            .detach();
        }
        let (mon, home) = (self.mon, self.mon.is_home());
        let vertical = super::host::vertical(cx);

        // the bell's badge: the count of notifications, while there are any (issue 1953)
        let badge = super::notif_state::badge(cx);

        // Unified Dynamic-Island Top-Center Pill in EdgeAndTopPill mode.
        let top_pill = super::host::top_pill_anim(mon, cx);
        let top_compact = super::host::top_pill_compact(mon, cx);
        if let Some((top_open, anim)) = top_pill
            && anim <= super::split_motion::top_pill_idle_cutoff(top_open)
        {
            let idle_cutoff = super::split_motion::top_pill_idle_cutoff(top_open);
            let idle_alpha = super::split_motion::smoothstep((idle_cutoff - anim) / idle_cutoff);
            let clock_alpha = idle_alpha * (1.0 - super::split_motion::smoothstep((top_compact - 0.08) / 0.42));
            let grip_alpha = idle_alpha * super::split_motion::smoothstep((top_compact - 0.35) / 0.45);
            let tp = cx.try_global::<crate::settings::Settings>().map(|s| s.dock_top_pill).unwrap_or_default();
            let dark = pal.mix < 0.5;
            let rim: Hsla = if dark { gpui_kit::rgba(0xFFFFFF42) } else { gpui_kit::rgba(0x0000002C) }.into();
            let mut grip: Hsla = if dark { gpui_kit::rgba(0xFFFFFFB8) } else { gpui_kit::rgba(0x18181BA8) }.into();
            grip.a *= grip_alpha;
            let fg = pal.text().hsla();
            let dnd = is_dnd() || cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_dnd);
            let unread = badge.filter(|&n| n > 0 && !dnd);
            let notification_open = super::panel::is_open_on(super::panel::NOTIFICATIONS, mon, cx);
            let pill_box = super::host::glass_box_logical_on(mon, Kind::Right, cx);
            let (pill_w, pill_h) = pill_box.map_or((tp.edge_strip_width.clamp(48.0, 200.0) * k, tp.edge_strip_height.clamp(4.0, 20.0) * k), |[_, _, w, h]| (w, h));
            let grip_w = (pill_w * 0.42).clamp(18.0, 56.0).min((pill_w - 10.0).max(12.0));
            let grip_h = (pill_h * 0.32).clamp(2.0, 3.0);
            let grip_left = ((pill_w - grip_w) * 0.5).max(0.0);
            let grip_top = ((pill_h - grip_h) * 0.5).max(0.0);
            return super::host::island_box(pal, fallback, k)
                .id("top-pill-idle")
                .relative()
                .w(px(pill_w))
                .h(px(pill_h))
                .rounded_full()
                .when(fallback, |d| d.border_1().border_color(rim))
                .when(top_compact < 0.5, |d| d.px(px(14.0)))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .on_mouse_up(MouseButton::Right, cx.listener(|me, ev: &MouseUpEvent, _, cx| me.right_click(ev.position, true, cx)))
                .when(grip_alpha > 0.02, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(px(grip_left))
                            .top(px(grip_top))
                            .opacity(grip_alpha)
                            .w(px(grip_w))
                            .h(px(grip_h))
                            .rounded_full()
                            .bg(grip),
                    )
                })
                .when(tp.show_clock_in_idle && clock_alpha > 0.02, |d| {
                    d.child(div().opacity(clock_alpha).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(self.lines.time.clone()))
                })
                .when(tp.show_sysmon_in_idle && clock_alpha > 0.02, |d| {
                    d.child(
                        hbind
                            .wire(
                                div()
                                    .id("top-pill-idle-sysmon")
                                    .opacity(clock_alpha)
                                    .w(px(20.0))
                                    .h(px(20.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .active(move |s| s.bg(pressed)),
                                super::hover_anim::key("top-pill-idle-sysmon"),
                                None,
                                hover,
                            )
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                cx.stop_propagation();
                                super::sysmon_panel::toggle(mon, cx);
                            })
                            .child(Icon::new(L::Gauge).size(px(13.0)).text_color(fg)),
                    )
                })
                .when(tp.show_notif_dot_in_idle && clock_alpha > 0.02 && (unread.is_some() || dnd || notification_open), |d| {
                    let look = super::panel_parts::Look::of(pal);
                    let count = unread.map(badge_text);
                    let tip = if dnd { "Notifications ? Do Not Disturb".into() }
                        else { unread.map_or_else(|| "Notifications".into(), |n| format!("{n} notifications")) };
                    d.child(
                        h_flex().id("idle-notifications").opacity(clock_alpha).h(px(19.0)).min_w(px(19.0))
                            .flex_shrink_0().px(px(5.0)).gap(px(4.0)).rounded_full().items_center()
                            .bg(if notification_open || unread.is_some() { look.accent } else { pal.hover_fill().hsla() })
                            .text_color(if notification_open || unread.is_some() { look.on_accent } else { fg })
                            .text_size(px(10.0)).font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                cx.stop_propagation();
                                open_notifications(mon, cx);
                            })
                            .child(Icon::new(if dnd { L::BellOff } else { L::Bell }).size(px(11.0)))
                            .when_some(count.filter(|_| pill_w >= 125.0), |chip, count| chip.child(count)),
                    )
                })
                .into_any_element();
        }
        let (network_icon, volume_icon) = (super::sysstate::network_icon(cx), super::sysstate::volume_icon(cx));

        let bar_visuals = super::host::bar_visuals(cx);
        let menu_bar = bar_visuals.is_some();
        let (pal, bar_emperor, bar_emperor_dark, bar_bg_override): (super::look::Palette, bool, bool, Option<Hsla>) =
            if let Some((bar_theme, bar_op, bar_plain, emp, emp_dark, bar_adapt)) = bar_visuals {
                use crate::settings::ThemePref;
                let emp_pal = super::look::Palette { mix: if emp_dark { 0.0 } else { 1.0 } };
                let bar_pal = match bar_theme {
                    ThemePref::Emperor | ThemePref::EmperorDark => emp_pal,
                    ThemePref::Light => super::look::Palette { mix: 1.0 },
                    ThemePref::Dark | ThemePref::Black => super::look::Palette { mix: 0.0 },
                    ThemePref::System | ThemePref::Translucent | ThemePref::Acrylic => {
                        let adapt = bar_adapt.unwrap_or_else(|| {
                            cx.try_global::<crate::settings::Settings>().is_none_or(|s| s.dock_adaptive_tone)
                        });
                        if (bar_plain || fallback) && !adapt {
                            super::look::Palette { mix: if rf_win::accent::system_is_dark() { 0.0 } else { 1.0 } }
                        } else {
                            pal
                        }
                    }
                };
                let dark = bar_pal.mix < 0.5;
                let bg = if emp {
                    Some(rgb(if emp_dark { 0x09090B } else { 0xFFFFFF }).into())
                } else if bar_theme == ThemePref::Black {
                    Some(rgb(0x000000).into())
                } else if !bar_plain && !fallback {
                    super::look::glass_wash_for(dark, bar_theme, bar_op, false).map(|t| t.hsla())
                } else {
                    Some(super::look::fallback_fill_for(dark, bar_theme, bar_op, bar_plain).hsla())
                };
                (bar_pal, emp, emp_dark, bg)
            } else {
                (pal, super::look::emperor(), super::look::emperor_dark(), None)
            };
        let hover = pal.hover_fill().hsla();
        let pressed = pal.pressed_fill().hsla();

        // the island's own buttons, in the user's order (none on a secondary monitor's island, and none when the user hid them all)
        let buttons = self.status_buttons(cx);
        let clock = if menu_bar {
            // Fixed-width timestamp box so changing seconds/minutes NEVER shifts other icons on EasyBar.
            let time_w = if self.seconds { 76.0 } else { 56.0 };
            let total_w = if self.seconds { 160.0 } else { 140.0 };
            hbind
                .wire(
                    h_flex()
                        .id("dock-clock")
                        .ml(px(plan::RIGHT_SEP_GAP * k))
                        .w(px(total_w))
                        .flex_shrink_0()
                        .h(px(24.0))
                        .px(px(6.0))
                        .gap(px(6.0))
                        .items_center()
                        .justify_end()
                        .rounded(px(5.0))
                        .cursor_pointer()
                        .active(move |s| s.bg(pressed)),
                    super::hover_anim::key("dock-clock"),
                    None,
                    hover,
                )
                .child(div().flex_shrink_0().text_size(px(12.0)).text_color(pal.text_secondary().hsla()).child(self.lines.date.clone()))
                .child(
                    div()
                        .w(px(time_w))
                        .flex_shrink_0()
                        .flex()
                        .justify_end()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.text().hsla())
                        .child(self.lines.time.clone()),
                )
                .on_hover(cx.listener(|me, on: &bool, _, cx| me.own_hover(OwnTip::Clock, *on, cx)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| super::tray_tip::press(cx))
                .on_mouse_down(MouseButton::Middle, |_, _, cx| {
                    cx.stop_propagation();
                    show_clock_details_osd(cx);
                })
                .on_click(move |_, _, cx| open_calendar(mon, cx))
                .into_any_element()
        } else {
            hbind
                .wire(
                    v_flex()
                        .id("dock-clock")
                        // (the gap after the separator that follows the coffee button, and the status buttons when any are shown)
                        .when(!vertical, |d| d.ml(px(plan::RIGHT_SEP_GAP * k)).w(px(plan::clock_width(&self.lines) * k)))
                        .when(vertical, |d| d.mt(px(plan::RIGHT_SEP_GAP * k)).w_full())
                        .h(px(plan::CLOCK_H * k))
                        .px(px(plan::CLOCK_PAD / 2.0 * k))
                        .when(!vertical, |d| d.items_end()).when(vertical, |d| d.items_center())
                        .justify_center()
                        .rounded(px(8. * k))
                        .cursor_pointer()
                        .active(move |s| s.bg(pressed)),
                    super::hover_anim::key("dock-clock"),
                    None,
                    hover,
                )
                .child(div().text_size(px(13. * k)).line_height(px(16. * k)).child(self.lines.time.clone()))
                .child(div().text_size(px(12. * k)).line_height(px(15. * k)).text_color(pal.text_secondary().hsla()).child(self.lines.date.clone()))
                .on_hover(cx.listener(|me, on: &bool, _, cx| me.own_hover(OwnTip::Clock, *on, cx)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| super::tray_tip::press(cx))
                .on_mouse_down(MouseButton::Middle, |_, _, cx| {
                    cx.stop_propagation();
                    show_clock_details_osd(cx);
                })
                .on_click(move |_, _, cx| open_calendar(mon, cx))
                .into_any_element()
        };

        // The island's own buttons with a gap between two of them. One that is being dragged is faint, and a thin mark in the accent
        // colour stands where it would land (as in the tray strip beside them).
        let dragged = self.status_press.as_ref().filter(|p| p.press.dragging).map(|p| (p.which, p.target));
        let status_row = (!buttons.is_empty()).then(|| {
            let mut row = h_flex().relative().flex_shrink_0().items_center().when(vertical, |d| d.flex_col());
            for (i, which) in buttons.iter().copied().enumerate() {
                let button = match which {
                    Status::Eject => icon_button_tinted("dock-eject", L::Eject, pal, bar_emperor, k, &hbind).into_any_element(),
                    Status::Security => icon_button_tinted("dock-security", L::ShieldCheck, pal, bar_emperor, k, &hbind).into_any_element(),
                    // (as Windows' taskbar: the IME in use by its icon while the window in front types through one, else the language)
                    Status::Language if self.lang.ime_layout => ime_button(self.lang_icon(), pal, bar_emperor, k, &hbind),
                    Status::Language => lang_button("dock-language", &self.lang.code, pal, bar_emperor, k, &hbind),
                    // (nothing to type in: a cross drawn as the other symbols are, as Windows' taskbar draws its own, not the letter)
                    Status::ImeMode if self.ime_off() => icon_button_tinted("dock-ime-mode", L::X, pal, bar_emperor, k, &hbind).into_any_element(),
                    Status::ImeMode => lang_button("dock-ime-mode", &self.lang.ime, pal, bar_emperor, k, &hbind),
                    Status::Network => icon_button_tinted("dock-network", network_icon, pal, bar_emperor, k, &hbind).into_any_element(),
                    Status::Volume => icon_button_tinted("dock-volume", volume_icon, pal, bar_emperor, k, &hbind).into_any_element(),
                    Status::Battery => battery_button_tinted(cx, pal, bar_emperor, menu_bar && !vertical, k, &hbind),
                };
                row = row.child(
                    div()
                        .when(!vertical, |d| d.ml(px(if i == 0 { 0.0 } else { plan::RIGHT_GAP } * k))).when(vertical, |d| d.mt(px(if i == 0 { 0.0 } else { plan::RIGHT_GAP } * k)))
                        .when(dragged.is_some_and(|(w, _)| w == which), |d| d.opacity(0.35))
                        .id(("dock-status", i))
                        .on_hover(cx.listener(move |me, on: &bool, _, cx| me.own_hover(OwnTip::Status(which), *on, cx)))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |me, e: &MouseDownEvent, _, cx| {
                            super::tray_tip::press(cx);
                            me.status_down(which, e.click_count, cx)
                        }))
                        // a right click on the volume symbol: the output devices, to choose from (Shift+Right-click opens the dock menu instead)
                        .when(which == Status::Volume, |d| {
                            d.on_mouse_up(MouseButton::Right, |ev: &MouseUpEvent, _, cx| {
                                if !ev.modifiers.shift {
                                    open_output_devices(cx);
                                }
                            })
                        })
                        // the wheel over it: the system's volume, as over Windows' own symbol (issue 136)
                        .when(which == Status::Volume, |d| d.on_scroll(cx.listener(|me, ev: &ScrollEvent, _, cx| me.volume_scrolled(ev, cx))))
                        .child(button),
                );
            }
            if let Some((which, Some(insert))) = dragged
                && let Some(at) = buttons.iter().position(|b| *b == which)
                && status_order::drop_moves(at, insert)
            {
                let x = insert as f32 * (plan::BUTTON + plan::RIGHT_GAP) - plan::RIGHT_GAP / 2.0;
                let accent: Hsla = gpui_kit::rgb(super::look::effective_accent(cx.try_global::<super::look::Env>().map_or(0x0078D4, |e| e.accent))).into();
                row = row.child(div().absolute().when(!vertical, |d| d.left(px(x * k - 1.0)).top(px(4. * k)).w(px(2.)).h(px((plan::BUTTON - 8.) * k))).when(vertical, |d| d.top(px(x * k - 1.0)).left(px(4. * k)).h(px(2.)).w(px((plan::BUTTON - 8.) * k))).rounded_full().bg(accent));
            }
            row
        });

        // the other programs' tray icons, with a thin separator after them (nothing at all without a tray source); the primary monitor's
        let tray = if home { super::tray_strip::strip_element(pal, cx) } else { None };

        // (keys are listened to, and focus tracked, only while a strip is drawn)
        let focus = tray.is_some().then(|| self.focus.get_or_insert_with(|| cx.focus_handle()).clone());
        let dark = pal.mix < 0.5;
        let unified_left = top_pill.map(|(_, anim)| {
            let search_mode = cx.try_global::<crate::settings::Settings>().map(|s| s.dock_search).unwrap_or_default();
            let show_field = search_mode == crate::settings::DockSearch::Field;
            let show_btn = search_mode == crate::settings::DockSearch::Icon;
            let pressed_bg = pal.pressed_fill().hsla();
            let field_bg = if dark { gpui_kit::rgba(0xFFFFFF18) } else { gpui_kit::rgba(0x00000010) };
            let secondary = if dark { gpui_kit::rgba(0xFFFFFFB8) } else { gpui_kit::rgba(0x1A1A1AB0) };
            let frames = super::start_button::StartButton::default().frames(0);
            let scale_factor = window.scale_factor();
            let logo_btn = hbind
                .wire(
                    div()
                        .id("top-pill-start")
                        .size(px(plan::LOGO * k))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8. * k))
                        .cursor_pointer()
                        .active(move |s| s.bg(pressed)),
                    super::hover_anim::key("top-pill-start"),
                    None,
                    hover,
                )
                .child(super::start_button::logo(frames, k, scale_factor, pal.mix, false))
                .on_click(move |_, _, cx| super::left::press_start(mon, cx))
                .on_mouse_up(MouseButton::Right, move |ev: &MouseUpEvent, _, cx| {
                    if !ev.modifiers.shift {
                        cx.stop_propagation();
                        if cx.try_global::<crate::settings::Settings>().is_none_or(|s| s.dock_own_start) {
                            super::panel::start_system_menu_on(mon, cx);
                        } else {
                            rf_win::dock::triggers::power_user_menu();
                        }
                    }
                });
            let search_el = (show_field || show_btn).then(|| {
                hbind
                    .wire(
                        h_flex()
                            .id("top-pill-search")
                            .ml(px(plan::LOGO_GAP * k))
                            .w(px(if show_field { plan::SEARCH_W } else { plan::SEARCH_BUTTON } * k))
                            .h(px(if show_field { plan::SEARCH_H } else { plan::SEARCH_BUTTON } * k))
                            .when(show_field, |d| d.px(px(plan::FIELD_PAD_X * k)).gap(px(plan::FIELD_GAP * k)))
                            .when(show_btn, |d| d.justify_center())
                            .items_center()
                            .rounded_full()
                            .cursor_pointer(),
                        super::hover_anim::key("top-pill-search"),
                        Some(field_bg.into()),
                        pressed_bg,
                    )
                    .child(Icon::new(L::Search).size(px(plan::FIELD_ICON * k)).flex_shrink_0().text_color(secondary))
                    .when(show_field, |d| {
                        d.child(div().text_size(px(13. * k)).text_color(secondary).child(crate::t!("Ara")))
                    })
                    .on_click(move |_, _, cx| {
                        let own = cx.try_global::<crate::settings::Settings>().is_none_or(|s| s.dock_own_start);
                        if own {
                            super::panel::toggle_start_on(mon, cx);
                        } else {
                            rf_win::dock::triggers::search();
                        }
                    })
            });
            let content_alpha = {
                let u = ((anim - 0.16) / 0.72).clamp(0.0, 1.0);
                u * u * (3.0 - 2.0 * u)
            };
            h_flex()
                .items_center()
                .opacity(content_alpha)
                .pl(px(plan::SIDE_PAD * k))
                .pr(px(plan::SIDE_PAD * k))
                .child(logo_btn)
                .children(search_el)
                .child(
                    div()
                        .ml(px(8.0 * k))
                        .mr(px(7.0 * k))
                        .w(px(1.0))
                        .h(px(plan::RIGHT_SEP_HEIGHT * k))
                        .bg(pal.separator().hsla()),
                )
        });
        let row_opacity = top_pill.map_or(1.0, |(open, a)| super::split_motion::top_pill_content_opacity(a, open));

        // In Top Pill island mode: keep a single EasyStats Menus icon opening the tabbed box.
        let sysmon_btn = (top_pill.is_some() && !menu_bar).then(|| {
            let fg = pal.text().hsla();
            hbind
                .wire(
                    div()
                        .id("top-pill-sysmon-btn")
                        .mr(px(plan::RIGHT_GAP * k))
                        .w(px(plan::BUTTON * k))
                        .h(px(plan::BUTTON * k))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .active(move |s| s.bg(pressed)),
                    super::hover_anim::key("top-pill-sysmon-btn"),
                    None,
                    hover,
                )
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    super::sysmon_panel::toggle(mon, cx);
                })
                .child(Icon::new(L::Gauge).size(px(16.0 * k)).text_color(fg))
        });

        // In EasyBar mode: single-color icons (white on dark, black on light, royal gold on Emperor).
        let bar_icon_col: Hsla = if bar_emperor { rgb(0xC59B27).into() } else { pal.text().hsla() };
        let tp_cfg = cx.try_global::<crate::settings::Settings>().map(|s| s.dock_top_pill).unwrap_or_default();
        let dnd_pref = cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_dnd);
        let temp_f = cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.temp_unit_fahrenheit);
        let bar_stats = cx.try_global::<super::sysstate::SysState>().and_then(|s| s.stats);
        let bat_snap = cx.try_global::<super::sysstate::SysState>().map(|s| s.battery);
        let easybar_stats_btns = menu_bar.then(|| {
            let meter_track = Hsla { a: 0.22, ..bar_icon_col };
            let v_chars = |picture: L, frac: f32, bar_col: Hsla| {
                let f = frac.clamp(0.05, 1.0);
                h_flex()
                    .gap(px(2.5))
                    .items_center()
                    .child(Icon::new(picture).size(px(12.0)).text_color(Hsla { a: 0.85, ..bar_icon_col }))
                    .child(
                        div()
                            .w(px(5.0))
                            .h(px(16.0))
                            .rounded(px(2.5))
                            .bg(meter_track)
                            .border_1()
                            .border_color(Hsla { a: 0.28, ..bar_icon_col })
                            .flex()
                            .flex_col()
                            .justify_end()
                            .overflow_hidden()
                            .child(div().w_full().h(relative(f)).rounded(px(1.5)).bg(bar_col)),
                    )
            };
            let meter_btn = |id: &'static str, tab: super::sysmon_panel::Tab, body: gpui::AnyElement| {
                hbind
                    .wire(
                        h_flex()
                            .id(id)
                            .h(px(22.0))
                            .px(px(3.5))
                            .rounded(px(5.0))
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .active(move |s| s.bg(pressed)),
                        super::hover_anim::key(id),
                        None,
                        hover,
                    )
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                        super::sysmon_panel::open_tab(mon, tab, cx);
                    })
                    .child(body)
            };

            let up_frac = bar_stats.map_or(0.05, |s| ((s.net_up_bps as f32) / (512.0 * 1024.0)).sqrt().clamp(0.08, 1.0));
            let down_frac = bar_stats.map_or(0.05, |s| ((s.net_down_bps as f32) / (2.0 * 1024.0 * 1024.0)).sqrt().clamp(0.08, 1.0));
            let net_meter = tp_cfg.bar_show_stats_mem.then(|| {
                let net_body = h_flex()
                    .gap(px(2.5))
                    .items_center()
                    .child(Icon::new(L::Network).size(px(12.0)).text_color(Hsla { a: 0.85, ..bar_icon_col }))
                    .child(
                        v_flex()
                            .w(px(5.5))
                            .h(px(16.0))
                            .gap(px(1.5))
                            .child(
                                div().w_full().flex_1().rounded(px(2.0)).bg(meter_track).flex().flex_col().justify_end().overflow_hidden()
                                    .child(div().w_full().h(relative(up_frac)).bg(rgb(0xF43F5E))),
                            )
                            .child(
                                div().w_full().flex_1().rounded(px(2.0)).bg(meter_track).flex().flex_col().justify_end().overflow_hidden()
                                    .child(div().w_full().h(relative(down_frac)).bg(rgb(0x22D3EE))),
                            ),
                    )
                    .into_any_element();
                meter_btn("easybar-net-btn", super::sysmon_panel::Tab::Combined, net_body)
            });

            let disk_frac = bar_stats.map_or(0.25, |s| f32::from(s.disk_pct) / 100.0);
            let ssd_meter = tp_cfg.bar_show_stats_mem.then(|| {
                let io_hot = bar_stats.is_some_and(|s| s.disk_read_bps + s.disk_write_bps > 2 * 1024 * 1024);
                let col = if io_hot { rgb(0xF59E0B).into() } else { bar_icon_col };
                meter_btn("easybar-ssd-btn", super::sysmon_panel::Tab::Combined, v_chars(L::HardDrive, disk_frac, col).into_any_element())
            });
            let mem_pct = bar_stats.map_or(0, |s| s.ram_pct);
            let mem_meter = tp_cfg.bar_show_stats_mem.then(|| {
                let col = if mem_pct >= 85 { rgb(0xEF4444).into() } else { bar_icon_col };
                meter_btn(
                    "easybar-mem-btn",
                    super::sysmon_panel::Tab::Memory,
                    h_flex()
                        .gap(px(3.0))
                        .items_center()
                        .child(v_chars(L::MemoryStick, f32::from(mem_pct) / 100.0, col))
                        .when(tp_cfg.bar_show_stats_numbers, |d| {
                            d.child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(bar_icon_col).child(format!("{mem_pct}%")))
                        })
                        .into_any_element(),
                )
            });
            let cpu_pct = bar_stats.map_or(0, |s| s.cpu_pct);
            let cpu_meter = tp_cfg.bar_show_stats_cpu.then(|| {
                let col: Hsla = if cpu_pct >= 80 { rgb(0xF43F5E).into() } else if cpu_pct >= 50 { rgb(0x22D3EE).into() } else { bar_icon_col };
                meter_btn(
                    "easybar-cpu-btn",
                    super::sysmon_panel::Tab::Combined,
                    h_flex()
                        .gap(px(3.0))
                        .items_center()
                        .child(v_chars(L::Cpu, f32::from(cpu_pct) / 100.0, col))
                        .when(tp_cfg.bar_show_stats_numbers, |d| {
                            d.child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(bar_icon_col).child(format!("{cpu_pct}%")))
                        })
                        .into_any_element(),
                )
            });
            let gpu_pct = bar_stats.map_or(0, |s| s.gpu_pct);
            let gpu_meter = tp_cfg.bar_show_stats_cpu.then(|| {
                meter_btn("easybar-gpu-btn", super::sysmon_panel::Tab::Combined, v_chars(L::Gpu, f32::from(gpu_pct) / 100.0, bar_icon_col).into_any_element())
            });
            let sens_lbl = bar_stats
                .and_then(|st| st.temp_c)
                .map_or_else(|| "--°".into(), |c| if temp_f { format!("{:.0}°", c * 9.0 / 5.0 + 32.0) } else { format!("{:.0}°", c) });
            let temp_frac = bar_stats.and_then(|st| st.temp_c).map_or(0.3, |c| (c / 100.0).clamp(0.05, 1.0));
            let temp_meter = tp_cfg.bar_show_stats_sensors.then(|| {
                let body = h_flex()
                    .gap(px(4.0))
                    .items_center()
                    .child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(bar_icon_col).child(sens_lbl))
                    .child(
                        canvas(
                            move |_, _, _| {},
                            move |bounds, _, window, _| {
                                let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                                let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5 + 0.6;
                                let r = (f32::from(bounds.size.width) * 0.5 - 1.6).max(3.0);
                                let start = 2.356_194_5_f32; // 135 deg (bottom-left)
                                let sweep = 4.712_389_f32;   // 270 deg clockwise through top to bottom-right
                                let mut track_pb = PathBuilder::stroke(px(1.5));
                                for i in 0..=18 {
                                    let a = start + (i as f32 / 18.0) * sweep;
                                    let pt = point(px(cx_p + r * a.cos()), px(cy_p + r * a.sin()));
                                    if i == 0 { track_pb.move_to(pt); } else { track_pb.line_to(pt); }
                                }
                                if let Ok(p) = track_pb.build() {
                                    window.paint_path(p, Hsla { a: 0.30, ..bar_icon_col });
                                }
                                let steps = ((temp_frac * 18.0).round() as usize).max(1);
                                let mut val_pb = PathBuilder::stroke(px(1.5));
                                for i in 0..=steps {
                                    let a = start + (i as f32 / 18.0) * sweep;
                                    let pt = point(px(cx_p + r * a.cos()), px(cy_p + r * a.sin()));
                                    if i == 0 { val_pb.move_to(pt); } else { val_pb.line_to(pt); }
                                }
                                if let Ok(p) = val_pb.build() {
                                    window.paint_path(p, bar_icon_col);
                                }
                                let needle = start + temp_frac * sweep;
                                let mut np = PathBuilder::stroke(px(1.4));
                                np.move_to(point(px(cx_p), px(cy_p)));
                                np.line_to(point(px(cx_p + (r - 1.3) * needle.cos()), px(cy_p + (r - 1.3) * needle.sin())));
                                if let Ok(p) = np.build() {
                                    window.paint_path(p, bar_icon_col);
                                }
                                window.paint_quad(fill(
                                    Bounds::centered_at(point(px(cx_p), px(cy_p)), size(px(2.6), px(2.6))),
                                    bar_icon_col,
                                ).corner_radii(px(1.3)));
                            },
                        )
                        .w(px(14.0))
                        .h(px(14.0)),
                    )
                    .into_any_element();
                meter_btn("easybar-sens-btn", super::sysmon_panel::Tab::Sensors, body)
            });
            let bat_eta_meter = (tp_cfg.bar_show_stats_battery && bat_snap.is_some_and(|b| b.present)).then(|| {
                let b = bat_snap.unwrap_or_default();
                let bat_col = battery_tone_color(&b, pal, bar_emperor);
                let status_line = if b.charging {
                    "CHG".to_string()
                } else if b.on_ac {
                    "AC".to_string()
                } else if let Some(m) = b.minutes_left {
                    format!("{}:{:02}", m / 60, m % 60)
                } else {
                    bar_stats.and_then(|s| s.power_w).map_or_else(|| "BAT".into(), |w| format!("{:.0}W", w.abs()))
                };
                let pct_line = b.percent.map_or_else(|| "--%".into(), |p| format!("{p}%"));
                // Side-by-side in exact order: battery icon, %, text
                let body = h_flex()
                    .gap(px(4.5))
                    .items_center()
                    .child(battery_glyph(&b, bat_col, 0.92))
                    .child(div().text_size(px(11.0)).line_height(px(13.0)).font_weight(FontWeight::SEMIBOLD).text_color(bat_col).child(pct_line))
                    .child(div().text_size(px(11.0)).line_height(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(Hsla { a: 0.78, ..bat_col }).child(status_line))
                    .into_any_element();
                meter_btn("easybar-bat-btn", super::sysmon_panel::Tab::EasyBattery, body)
            });
            h_flex()
                .ml(px(6.0))
                .gap(px(2.0))
                .items_center()
                .children(net_meter)
                .children(ssd_meter)
                .children(mem_meter)
                .children(cpu_meter)
                .children(gpu_meter)
                .children(temp_meter)
                .children(bat_eta_meter)
        });

        let easybar_privacy_pill = (menu_bar && tp_cfg.bar_show_privacy).then(|| {
            let iu = cx.try_global::<super::sysstate::SysState>().map(|s| s.inuse.clone()).unwrap_or_default();
            iu.any().then(|| {
                let icon = if !iu.camera.is_empty() { L::Video } else { L::Mic };
                hbind
                    .wire(
                        div()
                            .id("easybar-privacy-btn")
                            .mr(px(4.0))
                            .px(px(6.0))
                            .h(px(22.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer(),
                        super::hover_anim::key("easybar-privacy-btn"),
                        None,
                        hover,
                    )
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                        super::panel::toggle_control_centre_on(mon, cx);
                    })
                    .child(div().size(px(6.0)).rounded_full().bg(rgb(if bar_emperor { 0xC59B27 } else { 0xF59E0B })))
                    .child(Icon::new(icon).size(px(13.0)).text_color(bar_icon_col))
            })
        }).flatten();

        let easybar_quick_utils = menu_bar.then(|| {
            let mut row = h_flex().gap(px(2.0)).items_center();
            let mut any = false;
            if tp_cfg.bar_show_power_cycler {
                any = true;
                use rf_win::sysstatus::toggles::PowerMode;
                let (pwr_mode, saver_on) = super::sysstate::power_mode(cx);
                let (pwr_icon, pwr_tag, pwr_col, pwr_bg): (L, &'static str, Hsla, Hsla) = match pwr_mode {
                    PowerMode::Performance => {
                        let c: Hsla = if bar_emperor { rgb(0xE0B43E).into() } else { rgb(0xF59E0B).into() };
                        (L::Zap, "Perf", c, Hsla { a: 0.0, ..c })
                    }
                    PowerMode::Efficiency => {
                        let c: Hsla = if bar_emperor {
                            rgb(0xE0B43E).into()
                        } else if pal.mix < 0.5 {
                            rgb(0x34D399).into()
                        } else {
                            rgb(0x16A34A).into()
                        };
                        (L::Leaf, "Eco", c, Hsla { a: 0.0, ..c })
                    }
                    PowerMode::Balanced => (L::Gauge, "Bal", bar_icon_col, Hsla { a: 0.0, ..bar_icon_col }),
                };
                let _ = &pwr_bg;
                let _ = (pwr_mode, saver_on);
                row = row.child(
                    hbind
                        .wire(
                            h_flex()
                                .id("easybar-power-btn")
                                .h(px(22.0))
                                .px(px(6.0))
                                .gap(px(3.5))
                                .rounded(px(5.0))
                                .items_center()
                                .cursor_pointer()
                                .active(move |s| s.bg(pressed)),
                            super::hover_anim::key("easybar-power-btn"),
                            None,
                            hover,
                        )
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            super::sysstate::toggle_power_mode(cx);
                        })
                        .on_mouse_up(MouseButton::Right, move |_, _, cx| {
                            cx.stop_propagation();
                            super::panel_parts::open_uri("ms-settings:powersleep");
                        })
                        .child(Icon::new(pwr_icon).size(px(13.0)).text_color(pwr_col))
                        .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(pwr_col).child(pwr_tag))
                        .when(saver_on, |d| d.child(div().size(px(5.0)).rounded_full().bg(rgb(0x3fb950)))),
                );
            }
            if tp_cfg.bar_show_quick_snip {
                any = true;
                row = row.child(
                    hbind
                        .wire(
                            div()
                                .id("easybar-snip-btn")
                                .w(px(26.0))
                                .h(px(22.0))
                                .rounded(px(5.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer(),
                            super::hover_anim::key("easybar-snip-btn"),
                            None,
                            hover,
                        )
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            super::snip::launch(cx);
                        })
                        .child(Icon::new(L::Scissors).size(px(14.0)).text_color(bar_icon_col)),
                );
            }
            if tp_cfg.bar_show_quick_clip {
                any = true;
                row = row.child(
                    hbind
                        .wire(
                            div()
                                .id("easybar-clip-btn")
                                .w(px(26.0))
                                .h(px(22.0))
                                .rounded(px(5.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer(),
                            super::hover_anim::key("easybar-clip-btn"),
                            None,
                            hover,
                        )
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            super::clipboard::toggle(mon, cx);
                        })
                        .child(Icon::new(L::Copy).size(px(13.5)).text_color(bar_icon_col)),
                );
            }
            let card_accent: Hsla = if bar_emperor {
                rgb(super::look::EMPEROR_GOLD).into()
            } else {
                rgb(if bar_icon_col.l > 0.5 { 0x93C5FD } else { 0x1D4ED8 }).into()
            };
            let card_active = Hsla { a: 0.18, ..card_accent };
            if tp_cfg.bar_show_quick_pocket {
                any = true;
                let pocket_open = super::drop_pocket::is_open_on(mon, cx);
                row = row.child(
                    hbind
                        .wire(
                            div()
                                .id("easybar-pocket-btn")
                                .w(px(26.0))
                                .h(px(22.0))
                                .rounded(px(5.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer(),
                            super::hover_anim::key("easybar-pocket-btn"),
                            pocket_open.then_some(card_active),
                            hover,
                        )
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            super::drop_pocket::toggle(mon, cx);
                        })
                        // files dragged onto the button are staged without opening the card
                        .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(hover))
                        .on_drop(|paths: &ExternalPaths, _, cx: &mut App| {
                            if super::drop_pocket::stage(paths.paths(), cx) {
                                super::osd::show(super::osd::OsdKind::Done(L::FolderOpen, crate::t!("EasyPocket'e eklendi"), true));
                            }
                        })
                        .child(Icon::new(L::FolderOpen).size(px(13.5)).text_color(if pocket_open {
                            card_accent
                        } else {
                            bar_icon_col
                        })),
                );
            }
            if tp_cfg.bar_show_quick_spaces {
                let space = rf_win::dock::spaces::current();
                if space.total > 1 {
                    any = true;
                    row = row.child(
                        hbind
                            .wire(
                                div()
                                    .id("easybar-space-btn")
                                    .px(px(6.0))
                                    .h(px(22.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer(),
                                super::hover_anim::key("easybar-space-btn"),
                                None,
                                hover,
                            )
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                                rf_win::dock::spaces::step(1);
                                super::osd::show(super::osd::OsdKind::Done(L::Monitor, "Next Space", true));
                            })
                            .on_mouse_down(MouseButton::Middle, |_, _, cx| {
                                cx.stop_propagation();
                                rf_win::dock::spaces::step(-1);
                            })
                            .on_mouse_up(MouseButton::Right, |_, _, cx| {
                                cx.stop_propagation();
                                if cx.try_global::<crate::settings::Settings>().is_none_or(|s| s.mission_settings.win_tab_replace) {
                                    super::mission_panel::toggle_home(cx);
                                } else {
                                    rf_win::dock::spaces::open_task_view();
                                }
                            })
                            .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(bar_icon_col).child(space.name)),
                    );
                }
            }
            if tp_cfg.bar_show_quick_note {
                any = true;
                let note_open = super::quick_note::is_open_on(mon, cx);
                row = row.child(
                    hbind
                        .wire(
                            div()
                                .id("easybar-note-btn")
                                .w(px(26.0))
                                .h(px(22.0))
                                .rounded(px(5.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer(),
                            super::hover_anim::key("easybar-note-btn"),
                            note_open.then_some(card_active),
                            hover,
                        )
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            super::quick_note::toggle(mon, cx);
                        })
                        .child(Icon::new(L::StickyNote).size(px(13.5)).text_color(if note_open { card_accent } else { bar_icon_col })),
                );
            }
            if tp_cfg.bar_show_quick_dark {
                any = true;
                let sys_dark = rf_win::sysstatus::toggles::is_dark();
                row = row.child(
                    hbind
                        .wire(
                            div()
                                .id("easybar-dark-btn")
                                .w(px(26.0))
                                .h(px(22.0))
                                .rounded(px(5.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer(),
                            super::hover_anim::key("easybar-dark-btn"),
                            None,
                            hover,
                        )
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            rf_win::sysstatus::toggles::set_dark(!sys_dark);
                            cx.refresh_windows();
                        })
                        .child(Icon::new(if sys_dark { L::Sun } else { L::Moon }).size(px(14.0)).text_color(bar_icon_col)),
                );
            }
            any.then_some(row.mr(px(4.0)))
        }).flatten();

        let easybar_weather_chip = (menu_bar && tp_cfg.bar_show_weather).then(|| {
            super::weather_state::current(cx).map(|obs| {
                let t = if temp_f { obs.temp_c * 9.0 / 5.0 + 32.0 } else { obs.temp_c };
                let icon = match super::plan::weather_picture(obs.code, obs.is_day) {
                    super::plan::WeatherPicture::Sun => L::Sun,
                    super::plan::WeatherPicture::Moon => L::Moon,
                    super::plan::WeatherPicture::CloudSun => L::CloudSun,
                    super::plan::WeatherPicture::CloudMoon => L::CloudMoon,
                    super::plan::WeatherPicture::Cloud => L::Cloud,
                    super::plan::WeatherPicture::Fog => L::CloudFog,
                    super::plan::WeatherPicture::Drizzle => L::CloudDrizzle,
                    super::plan::WeatherPicture::Rain => L::CloudRain,
                    super::plan::WeatherPicture::Snow => L::CloudSnow,
                    super::plan::WeatherPicture::Thunder => L::CloudLightning,
                    super::plan::WeatherPicture::Hail => L::CloudHail,
                };
                hbind
                    .wire(
                        div()
                            .id("easybar-weather-btn")
                            .mr(px(4.0))
                            .px(px(6.0))
                            .h(px(22.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer(),
                        super::hover_anim::key("easybar-weather-btn"),
                        None,
                        hover,
                    )
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                        super::weather_view::toggle(mon, cx);
                    })
                    .child(Icon::new(icon).size(px(13.5)).text_color(bar_icon_col))
                    .child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(bar_icon_col).child(format!("{t:.0}°")))
            })
        }).flatten();

        let easybar_center_media = (menu_bar && tp_cfg.bar_show_media)
            .then(|| {
                let live_media = cx.try_global::<super::sysstate::SysState>().and_then(|s| s.media.clone());
                let media_snap = select_active_media_pill(live_media.as_ref(), self.media_grace.as_ref(), std::time::Instant::now())?;
                let m = media_snap.session?;
                let timeline = media_snap.timeline;
                let sources = media_snap.sources;
                let playing = m.playing;
                let can_prev = m.can_previous;
                let label = if m.artist.trim().is_empty() {
                    m.title
                } else {
                    format!("{} — {}", m.title, m.artist)
                };
                let track_frac = timeline.map_or(0.0, |tl| tl.fraction_at(std::time::Instant::now(), playing)).clamp(0.0, 1.0);
                let pill_bg = if bar_emperor {
                    Hsla::transparent_black()
                } else {
                    pal.field_fill().hsla()
                };
                let pill_border: Hsla = if bar_emperor {
                    rgb(super::look::EMPEROR_GOLD).into()
                } else {
                    pal.separator().hsla()
                };
                let pill_border = Hsla { a: (pill_border.a * 0.65).max(0.14), ..pill_border };
                let pill_accent: Hsla = if bar_emperor { rgb(super::look::EMPEROR_GOLD).into() } else { bar_icon_col };
                Some(
                    hbind
                        .wire(
                            div()
                                .id("easybar-media-pill")
                                .relative()
                                .overflow_hidden()
                                .w(px(super::now_playing::PILL_W))
                                .h(px(22.0))
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(pill_border)
                                .cursor_pointer(),
                            super::hover_anim::key("easybar-media-pill"),
                            Some(pill_bg),
                            hover,
                        )
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            super::now_playing::toggle(mon, cx);
                        })
                        .child(
                            h_flex()
                                .size_full()
                                .px(px(6.0))
                                .gap(px(4.0))
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .size(px(5.5))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .bg(if playing { pill_accent } else { Hsla { a: 0.45, ..pill_accent } }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(bar_icon_col)
                                        .child(label),
                                )
                                .when(sources > 1, |d| {
                                    d.child(
                                        hbind
                                            .wire(
                                                div()
                                                    .id("easybar-media-src")
                                                    .px(px(4.0))
                                                    .py(px(1.0))
                                                    .rounded(px(3.5))
                                                    .text_size(px(11.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(pill_accent),
                                                super::hover_anim::key("easybar-media-src"),
                                                Some(hover),
                                                pressed,
                                            )
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                                super::sysstate::media_next_source(cx);
                                            })
                                            .child(format!("{}/{}", media_snap.source + 1, sources)),
                                    )
                                })
                                .when(can_prev, |d| {
                                    d.child(
                                        hbind
                                            .wire(
                                                div()
                                                    .id("easybar-media-prev")
                                                    .w(px(18.0))
                                                    .h(px(18.0))
                                                    .flex_shrink_0()
                                                    .rounded(px(4.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer(),
                                                super::hover_anim::key("easybar-media-prev"),
                                                None,
                                                pressed,
                                            )
                                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                                cx.stop_propagation();
                                                super::sysstate::media_transport(rf_win::sysstatus::media::Transport::Previous, cx);
                                            })
                                            .child(Icon::new(L::SkipBack).size(px(10.5)).text_color(pill_accent)),
                                    )
                                })
                                .child(
                                    hbind
                                        .wire(
                                            div()
                                                .id("easybar-media-play")
                                                .w(px(19.0))
                                                .h(px(18.0))
                                                .flex_shrink_0()
                                                .rounded(px(4.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer(),
                                            super::hover_anim::key("easybar-media-play"),
                                            None,
                                            pressed,
                                        )
                                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                            cx.stop_propagation();
                                            super::sysstate::media_transport(rf_win::sysstatus::media::Transport::PlayPause, cx);
                                        })
                                        .child(Icon::new(if playing { L::Pause } else { L::Play }).size(px(11.0)).text_color(pill_accent)),
                                )
                                .child(
                                    hbind
                                        .wire(
                                            div()
                                                .id("easybar-media-next")
                                                .w(px(18.0))
                                                .h(px(18.0))
                                                .flex_shrink_0()
                                                .rounded(px(4.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer(),
                                            super::hover_anim::key("easybar-media-next"),
                                            None,
                                            pressed,
                                        )
                                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                            cx.stop_propagation();
                                            super::sysstate::media_transport(rf_win::sysstatus::media::Transport::Next, cx);
                                        })
                                        .child(Icon::new(L::SkipForward).size(px(10.5)).text_color(pill_accent)),
                                ),
                        )
                        .when(track_frac > 0.0, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .bottom(px(0.0))
                                    .left(px(0.0))
                                    .h(px(2.0))
                                    .w(relative(track_frac))
                                    .bg(Hsla { a: 0.78, ..pill_accent }),
                            )
                        }),
                )
            })
            .flatten();
        let bar_logical_w = f32::from(window.viewport_size().width);

        let menu_bar_left = menu_bar.then(|| {
            let fg = if bar_emperor { rgb(0xC59B27).into() } else { pal.text().hsla() };
            let brand_fg = pal.text().hsla();
            let fg_app = tp_cfg.bar_show_app_name.then(|| {
                let hwnd = rf_win::dock::foreground_root();
                if hwnd == 0 {
                    return None;
                }
                let title = rf_win::dock::winops::window_title(hwnd);
                let t = title.trim();
                if t.is_empty() || t == "EasyShell" || t == "EasyShell Hub" {
                    None
                } else {
                    Some((hwnd, t.to_string()))
                }
            }).flatten();
            h_flex()
                .h_full()
                .pl(px(10.0))
                .gap(px(4.0))
                .items_center()
                .children(tp_cfg.bar_show_start.then(|| {
                    hbind
                        .wire(
                            div()
                                .id("menubar-start-btn")
                                .w(px(26.0))
                                .h(px(22.0))
                                .rounded(px(5.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer(),
                            super::hover_anim::key("menubar-start-btn"),
                            None,
                            hover,
                        )
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            super::left::press_start(mon, cx);
                        })
                        .child(Icon::new(L::LayoutGrid).size(px(14.0)).text_color(fg))
                }))
                .children(tp_cfg.bar_show_brand.then(|| {
                    hbind
                        .wire(
                            div()
                                .id("menubar-brand-btn")
                                .px(px(8.0))
                                .h(px(22.0))
                                .rounded(px(5.0))
                                .flex()
                                .items_center()
                                .cursor_pointer(),
                            super::hover_anim::key("menubar-brand-btn"),
                            None,
                            hover,
                        )
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(brand_fg)
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            super::actions::open_dock_settings_app(cx);
                        })
                        .child("EasyShell")
                }))
                .when_some(fg_app, |d, (hwnd, title)| {
                    d.child(
                        hbind
                            .wire(
                                div()
                                    .id("menubar-fg-app")
                                    .flex_shrink(1.0)
                                    .min_w_0()
                                    .max_w(px(150.0))
                                    .px(px(7.0))
                                    .h(px(22.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer(),
                                super::hover_anim::key("menubar-fg-app"),
                                None,
                                hover,
                            )
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(brand_fg)
                            .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                window_menu(hwnd, ev.position, window, cx);
                            })
                            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(title)),
                    )
                    .when(
                        cx.try_global::<crate::settings::Settings>().is_none_or(|st| st.dock_win_snap_actions),
                        |d| {
                            let snap_btn = |id: &'static str, label: &'static str, side: rf_win::dock::winops::SnapSide| {
                                hbind
                                    .wire(
                                        div()
                                            .id(id)
                                            .px(px(4.0))
                                            .h(px(18.0))
                                            .rounded(px(4.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer(),
                                        super::hover_anim::key(id),
                                        None,
                                        hover,
                                    )
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(Hsla { a: 0.72, ..brand_fg })
                                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                        cx.stop_propagation();
                                        rf_win::dock::winops::snap_window(hwnd, side);
                                    })
                                    .child(label)
                            };
                            let pinned_top = rf_win::dock::winops::is_always_on_top(hwnd);
                            d.child(
                                h_flex()
                                    .flex_shrink_0()
                                    .gap(px(1.5))
                                    .items_center()
                                    .child(snap_btn("menubar-snap-l", "◧", rf_win::dock::winops::SnapSide::Left))
                                    .child(snap_btn("menubar-snap-r", "◨", rf_win::dock::winops::SnapSide::Right))
                                    .child(snap_btn("menubar-snap-t", "⬒", rf_win::dock::winops::SnapSide::TopHalf))
                                    .child(snap_btn("menubar-snap-b", "⬓", rf_win::dock::winops::SnapSide::BottomHalf))
                                    .child(snap_btn("menubar-snap-c", "◈", rf_win::dock::winops::SnapSide::Center))
                                    .child(snap_btn("menubar-snap-m", "□", rf_win::dock::winops::SnapSide::Maximize))
                                    .child(
                                        hbind
                                            .wire(
                                                div()
                                                    .id("menubar-snap-pin")
                                                    .px(px(4.0))
                                                    .h(px(18.0))
                                                    .rounded(px(4.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer(),
                                                super::hover_anim::key("menubar-snap-pin"),
                                                pinned_top.then_some(hover),
                                                hover,
                                            )
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if pinned_top {
                                                if bar_emperor { rgb(super::look::EMPEROR_GOLD).into() } else { rgb(0x38BDF8).into() }
                                            } else {
                                                Hsla { a: 0.72, ..brand_fg }
                                            })
                                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                                cx.stop_propagation();
                                                let now_top = rf_win::dock::winops::toggle_always_on_top(hwnd);
                                                super::osd::show(super::osd::OsdKind::Toggle(L::Pin, "Always on Top", now_top));
                                                cx.refresh_windows();
                                            })
                                            .child(Icon::new(L::Pin).size(px(10.5))),
                                    ),
                            )
                        },
                    )
                })
                .children(tp_cfg.bar_show_search.then(|| {
                    hbind
                        .wire(
                            div()
                                .id("menubar-search-btn")
                                .px(px(7.0))
                                .h(px(22.0))
                                .gap(px(4.0))
                                .rounded(px(5.0))
                                .flex()
                                .items_center()
                                .cursor_pointer(),
                            super::hover_anim::key("menubar-search-btn"),
                            None,
                            hover,
                        )
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            super::left::press_start(mon, cx);
                        })
                        .child(Icon::new(L::Search).size(px(13.0)).text_color(fg))
                        .child(div().text_size(px(11.5)).text_color(if bar_emperor { fg } else { Hsla { a: 0.80, ..brand_fg } }).child("Search"))
                }))
                .children(easybar_stats_btns)
        });

        // the New Year's snow on the island's glass (seasonal.rs; the box is exactly the glass), none while the merged bar has it
        let snow = (top_pill.is_none() && crate::seasonal::on(cx) && !self.glass.borrow().merged() && !super::snow_strip::covers(self.mon, cx)).then(|| crate::seasonal::snow_cap(None, rf_win::dock::layout::radius() * k, pal.mix < 0.5));
        let awake_btn = if !menu_bar || tp_cfg.bar_show_awake {
            Some(awake_button(pal, bar_emperor, tp_cfg.bar_show_awake_timer, k, vertical, mon, self.glass.clone(), &hbind, cx).into_any_element())
        } else {
            None
        };
        let widgets_open = super::panel::is_open_on(super::panel::WIDGETS, mon, cx);
        let notifications_open = super::panel::is_open_on(super::panel::NOTIFICATIONS, mon, cx);
        let widgets_accent = super::panel_parts::Look::of(pal).accent;
        let widgets_tile = (home && tp_cfg.bar_show_widgets).then(|| {
            div().id("dock-widgets").flex().items_center().justify_center()
                .size(px(23.0 * k)).rounded(px(6.0)).cursor_pointer()
                .when(widgets_open, |d| d.bg(Hsla { a: 0.18, ..widgets_accent }))
                .hover(move |d| d.bg(pal.hover_fill().hsla()))
                .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new("Widgets").build(w, cx))
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    super::panel::toggle_widgets_on(mon, cx);
                })
                .child(Icon::new(L::LayoutGrid).size(px(14.0 * k)).text_color(if widgets_open { widgets_accent } else { pal.text().hsla() }))
        });
        let bell_tile = if self.content.bell && (!menu_bar || tp_cfg.bar_show_bell) {
            Some(
                div()
                    .id("dock-bell-tip")
                    .when(!vertical, |d| d.ml(px(plan::RIGHT_GAP * k))).when(vertical, |d| d.mt(px(plan::RIGHT_GAP * k)))
                    .on_hover(cx.listener(|me, on: &bool, _, cx| me.own_hover(OwnTip::Bell, *on, cx)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| super::tray_tip::press(cx))
                    .child(bell_button(pal, bar_emperor, dnd_pref, badge, k, notifications_open, &hbind, move |cx| open_notifications(mon, cx))),
            )
        } else {
            None
        };
        let show_desktop_tile = if home && show_desktop_on(cx) {
            Some(
                div()
                    .id("dock-show-desktop-tip")
                    .on_hover(cx.listener(|me, on: &bool, _, cx| me.own_hover(OwnTip::ShowDesktop, *on, cx)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| super::tray_tip::press(cx))
                    .child(show_desktop_strip(pal, k, vertical, &hbind)),
            )
        } else {
            None
        };

        let append_right = |d: Div| -> Div {
            d.children(easybar_weather_chip)
                .children(easybar_privacy_pill)
                .children(easybar_quick_utils)
                .children(sysmon_btn)
                .children(tray.filter(|_| !menu_bar || tp_cfg.bar_show_tray))
                .children(awake_btn)
                .children(status_row.filter(|_| !menu_bar || tp_cfg.bar_show_status_icons))
                .child(div().when(!vertical, |d| d.ml(px(plan::RIGHT_SEP_GAP * k)).w(px(rf_win::dock::layout::SEPARATOR_WIDTH * k)).h(px(plan::RIGHT_SEP_HEIGHT * k))).when(vertical, |d| d.mt(px(plan::RIGHT_SEP_GAP * k)).h(px(rf_win::dock::layout::SEPARATOR_WIDTH * k)).w(px(plan::RIGHT_SEP_HEIGHT * k))).bg(pal.separator().hsla()))
                .when(!menu_bar || tp_cfg.bar_show_clock, |d| d.child(clock))
                .children(widgets_tile)
                .children(bell_tile)
                .children(show_desktop_tile)
        };

        let _ = (bar_logical_w, bar_emperor_dark);
        let root_box = if menu_bar {
            div().size_full().text_size(px(13. * k)).text_color(pal.text().hsla())
        } else {
            super::host::island_box(pal, fallback, k)
        };
        root_box
            .relative()
            .when(top_pill.is_some() && !menu_bar, |d| d.rounded_full())
            .when(menu_bar, |d| {
                let border_col: Hsla = if bar_emperor {
                    rgb(super::look::EMPEROR_GOLD).into()
                } else {
                    pal.separator().hsla()
                };
                d.rounded_none()
                    .border_0()
                    .when_some(bar_bg_override, |el, col| el.bg(col))
                    .border_b_1()
                    .border_color(border_col)
            })
            .children(snow)
            .on_mouse_up(MouseButton::Right, cx.listener(|me, ev: &MouseUpEvent, _, cx| me.right_click(ev.position, ev.modifiers.shift, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|me, ev: &MouseDownEvent, _, cx| me.left_down(ev.position, ev.click_count, cx)))
            // (a click closes the tip, on whatever button it lands)
            .capture_any_mouse_down(|_, _, cx| super::tray_tip::press(cx))
            .when_some(focus, |d, focus| {
                d.track_focus(&focus).on_key_down(cx.listener(|_, ev: &KeyDownEvent, _, cx| {
                    if super::tray_strip::key_down(ev, cx) {
                        cx.stop_propagation();
                    }
                }))
            })
            .child(if let Some(center_pill) = easybar_center_media {
                // 3-zone symmetric flex layout: equal `flex_1` flanks center Now Playing strictly and prevent telemetry collision.
                h_flex()
                    .size_full()
                    .opacity(row_opacity)
                    .px(px(plan::SIDE_PAD * k))
                    .items_center()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .items_center()
                            .justify_start()
                            .children(menu_bar_left),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .mx(px(6.0))
                            .items_center()
                            .justify_center()
                            .child(center_pill),
                    )
                    .child(append_right(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .items_center()
                            .justify_end(),
                    ))
                    .into_any_element()
            } else {
                append_right(
                    h_flex()
                        .size_full()
                        .opacity(row_opacity)
                        .when(!vertical && unified_left.is_none(), |d| d.px(px(plan::SIDE_PAD * k)))
                        .when(!vertical && unified_left.is_some(), |d| d.pr(px(plan::SIDE_PAD * k)))
                        .when(vertical, |d| d.flex_col().py(px(plan::SIDE_PAD * k)))
                        .items_center()
                        .when(!menu_bar, |d| d.children(unified_left))
                        .children(menu_bar_left)
                        .when(menu_bar, |d| d.child(div().flex_1())),
                )
                .into_any_element()
            })
        .into_any_element()
    }
}

/// Returns `Some(snapshot)` for the EasyBar Now Playing pill ONLY when media is actively playing
/// (or briefly within a 1.5s pause grace window across track changes); returns `None` when idle.
pub(crate) fn select_active_media_pill(
    live: Option<&rf_win::sysstatus::media::MediaSnapshot>,
    grace: Option<&(std::time::Instant, rf_win::sysstatus::media::MediaSnapshot)>,
    now: std::time::Instant,
) -> Option<rf_win::sysstatus::media::MediaSnapshot> {
    // paused counts too: the button is how the music is resumed
    let is_active = |m: &rf_win::sysstatus::media::MediaSnapshot| m.session.as_ref().is_some_and(|s| !s.title.trim().is_empty());
    if let Some(m) = live.filter(|m| is_active(m)) {
        return Some(m.clone());
    }
    grace.and_then(|(until, snap)| (now < *until && snap.session.as_ref().is_some_and(|s| !s.title.trim().is_empty())).then(|| snap.clone()))
}

impl RightIsland {
    fn on_bar_hover(&mut self, id: u64, on: bool, hwnd: isize, cx: &mut Context<Self>) {
        if on && self.hwnd == 0 {
            self.hwnd = hwnd;
        }
        if button_name(id).is_some() {
            self.own_hover(OwnTip::Button(id), on, cx);
        }
        if self.bar_hover.set_hover(id, on, std::time::Instant::now()) {
            self.bar_hover.ensure_loop(
                self.hwnd,
                cx,
                |v| &mut v.bar_hover,
                |v, cx| {
                    if v.tip_on.take().is_some() {
                        super::tray_tip::hover(None, cx);
                    }
                },
            );
            cx.notify();
        }
    }

    fn on_sysstate_changed(&mut self, cx: &mut Context<Self>) {
        let live = cx.try_global::<super::sysstate::SysState>().and_then(|s| s.media.clone());
        let active = live.as_ref().filter(|m| m.session.as_ref().is_some_and(|s| !s.title.trim().is_empty()));
        if let Some(m) = active {
            self.media_last_playing = Some(m.clone());
            self.media_grace = None;
            self.media_grace_task = None;
        } else if let Some(prev) = self.media_last_playing.take() {
            let until = std::time::Instant::now() + Duration::from_millis(1_500);
            self.media_grace = Some((until, prev));
            self.media_grace_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(1_520)).await;
                let _ = this.update(cx, |me, cx| {
                    me.media_grace = None;
                    me.media_grace_task = None;
                    super::now_playing::dismiss_if_idle(cx);
                    cx.notify();
                });
            }));
        }
    }
}

/// What the bar says of the event that runs or starts within the hour: "14:30 Standup", short enough for the clock's place.
fn next_event(events: &[rf_core::ical::Occurrence], now: chrono::NaiveDateTime) -> Option<String> {
    let (start, event) = events
        .iter()
        .filter_map(|e| Some((e.day.and_time(e.time?), e)))
        .filter(|(start, _)| (-10..=60).contains(&(*start - now).num_minutes()))
        .min_by_key(|(start, _)| *start)?;
    let mut name: String = event.summary.trim().chars().take(18).collect();
    if name.len() < event.summary.trim().len() {
        name.push('…');
    }
    Some(format!("{} {name}", start.format("%H:%M")))
}

/// Classifies a hit control index on the home right island into its menu spot.
/// The tray overflow chevron opens the full glass menu on right-click (`for_menu = true`) since it has no right-click action of its
/// own, while returning `None` for left double-clicks (`for_menu = false`) so rapidly toggling the overflow panel never triggers Show desktop.
fn classify_home_hit(hit: usize, visible_tray: usize, has_chevron: bool, buttons: &[Status], for_menu: bool) -> Option<super::island_menu::Spot> {
    use super::island_menu::Spot;
    let cells = visible_tray + usize::from(has_chevron);
    match hit.checked_sub(cells) {
        None => (for_menu && has_chevron && hit == visible_tray).then_some(Spot::Glass),
        Some(i) if i < buttons.len() => Some(Spot::Status(buttons[i])),
        Some(i) if i == buttons.len() => Some(Spot::Clock),
        Some(i) if i == buttons.len() + 1 => Some(Spot::Bell),
        // (the "Show desktop" strip)
        Some(_) => Some(Spot::Glass),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_bar_names_the_event_within_the_hour() {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
        let at = |h, m| chrono::NaiveTime::from_hms_opt(h, m, 0).unwrap();
        let event = |time, summary: &str| rf_core::ical::Occurrence { day, time, summary: summary.into(), location: String::new() };
        let list = [event(None, "Holiday"), event(Some(at(17, 0)), "Later"), event(Some(at(14, 30)), "Standup")];
        assert_eq!(super::next_event(&list, day.and_time(at(14, 0))).as_deref(), Some("14:30 Standup"));
        assert_eq!(super::next_event(&list, day.and_time(at(12, 0))), None);
    }

    #[test]
    fn a_wheel_notch_over_the_volume_symbol_is_two_percent() {
        assert_eq!(super::volume_after_notches(0.40, 1), 0.42);
        assert_eq!(super::volume_after_notches(0.40, -3), 0.34);
        assert_eq!(super::volume_after_notches(0.99, 2), 1.0);
        assert_eq!(super::volume_after_notches(0.01, -1), 0.0);
        // a level between steps comes to the nearest step first
        assert_eq!(super::volume_after_notches(0.411, 1), 0.44, "0.411 is taken as the step 0.42, one notch up");
    }

    #[test]
    fn tray_chevron_opens_glass_menu_on_right_click_but_not_double_click_show_desktop() {
        use super::Status;
        use super::super::island_menu::Spot;
        let buttons = [Status::Network, Status::Volume];
        // 2 visible tray icons (indices 0, 1) + chevron (index 2)
        assert_eq!(super::classify_home_hit(0, 2, true, &buttons, true), None, "tray icon keeps its own app menu");
        assert_eq!(super::classify_home_hit(1, 2, true, &buttons, true), None, "tray icon keeps its own app menu");
        assert_eq!(super::classify_home_hit(2, 2, true, &buttons, true), Some(Spot::Glass), "chevron right-click opens full dock menu");
        assert_eq!(super::classify_home_hit(2, 2, true, &buttons, false), None, "chevron double-click must not toggle show desktop");
        assert_eq!(super::classify_home_hit(3, 2, true, &buttons, true), Some(Spot::Status(Status::Network)));
        assert_eq!(super::classify_home_hit(4, 2, true, &buttons, true), Some(Spot::Status(Status::Volume)));
        assert_eq!(super::classify_home_hit(5, 2, true, &buttons, true), Some(Spot::Clock));
        assert_eq!(super::classify_home_hit(6, 2, true, &buttons, true), Some(Spot::Bell));
        assert_eq!(super::classify_home_hit(7, 2, true, &buttons, true), Some(Spot::Glass), "show desktop strip");
    }

    #[test]
    fn status_glyphs_fit_within_buttons_and_separator_height() {
        use super::{BELL_BADGE_H, BELL_BADGE_RIGHT, BELL_BADGE_TEXT, BELL_BADGE_TOP, STATUS_GLYPH, plan};
        use rf_win::dock::tray_strip as ts;

        assert!(STATUS_GLYPH >= ts::ICON);
        assert!(STATUS_GLYPH <= plan::RIGHT_SEP_HEIGHT, "status icons should not exceed the separator height");
        assert!(STATUS_GLYPH <= plan::BUTTON - 8.0, "status icons keep breathing room inside the 32-unit button");

        // The bell's badge stays inside the button and sits over the glyph's top-right corner, as macOS' dock badge does (issue 1953).
        let glyph_left = (plan::BUTTON - STATUS_GLYPH) / 2.0;
        let badge_right = plan::BUTTON - BELL_BADGE_RIGHT;
        assert!(badge_right <= plan::BUTTON, "the badge stays inside the button");
        assert!(BELL_BADGE_TOP >= 0.0 && BELL_BADGE_TOP + BELL_BADGE_H <= plan::BUTTON, "the badge stays inside the button");
        assert!(BELL_BADGE_TOP + BELL_BADGE_H > glyph_left, "the badge reaches the bell's own corner");
        assert!(badge_right > glyph_left + STATUS_GLYPH / 2.0, "the badge sits over the glyph's right half, not beside it");
        assert!(BELL_BADGE_H > 8.0, "taller than the dot it replaces");
        assert!(BELL_BADGE_TEXT + 2.0 <= BELL_BADGE_H, "the digits have room inside the pill");
    }

    #[test]
    fn the_bell_badge_shows_the_count_and_99_plus_beyond_it() {
        assert_eq!(super::badge_text(0), "0");
        assert_eq!(super::badge_text(1), "1");
        assert_eq!(super::badge_text(42), "42");
        assert_eq!(super::badge_text(99), "99");
        assert_eq!(super::badge_text(100), "99+");
        assert_eq!(super::badge_text(4000), "99+");
    }

    #[test]
    fn now_playing_pill_hides_when_idle_or_paused_past_grace() {
        use rf_win::sysstatus::media::{MediaSession, MediaSnapshot};
        let now = std::time::Instant::now();
        let make = |title: &str, playing: bool| MediaSnapshot {
            available: true,
            session: Some(MediaSession {
                title: title.into(),
                artist: "Artist".into(),
                app: "Spotify".into(),
                playing,
                can_previous: true,
                can_next: true,
                can_toggle: true,
                ..Default::default()
            }),
            timeline: None,
            source: 0,
            sources: 1,
            ..Default::default()
        };
        assert!(super::select_active_media_pill(None, None, now).is_none());
        let paused = make("Track", false);
        assert!(super::select_active_media_pill(Some(&paused), None, now).is_some(), "a paused track keeps the button");
        let empty = make("   ", true);
        assert!(super::select_active_media_pill(Some(&empty), None, now).is_none(), "blank title must hide");
        let playing = make("Song", true);
        assert!(super::select_active_media_pill(Some(&playing), None, now).is_some());
        let grace = (now + std::time::Duration::from_millis(800), make("Song", false));
        assert!(super::select_active_media_pill(Some(&empty), Some(&grace), now).is_some(), "grace holds pill briefly across track switches");
        let expired = (now - std::time::Duration::from_millis(10), make("Song", false));
        assert!(super::select_active_media_pill(None, Some(&expired), now).is_none(), "expired grace must hide");
    }
}
