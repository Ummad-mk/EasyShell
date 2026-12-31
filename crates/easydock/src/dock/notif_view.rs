//! The bell's panel: what opens above the right island when its bell is clicked (`panel.rs` opens, places and closes it; this is what
//! is inside). About 380 logical px wide, on HyperGlass, in the look of the control centre's.
//!
//! WHAT IT SHOWS. The notifications other programs have posted, as Windows lists them (`rf_win::toasts`, read through the WinRT
//! `UserNotificationListener`, which works for a program with no package identity): grouped by program, the program with the newest
//! notification first, newest first inside a program. A program's heading has its icon (the dock's icon code, on the shell thread)
//! and its name; each notification its title, up to three lines of text and its age ("şimdi", "5 dk", "2 sa", "dün", or the date). A
//! click on a notification starts its program (by its AppUserModelID, as the Start panel does). A small x removes that one from
//! Windows' list and "Tümünü temizle" clears it, while `rf_win::toasts::RemoveWatch` has not caught Windows ignoring them (see there).
//! With no notification: "Bildirim yok". Without the user's permission for notification access: one line and a button to Windows'
//! privacy page; the panel never asks for the permission itself.
//!
//! WHAT RUNS, AND WHEN. Opening the panel starts one reader thread (`rf_win::toasts::listener::watch`) that reads the list at once and
//! every 2 s (Windows' push event needs package identity: it is not available), and closing it ends the thread. The panel keeps the
//! notifications' TEXTS only while it is open: hiding the window drops them, the pictures of the lists, and the keyboard cursor; what
//! stays is the COUNT (`notif_state.rs`, for the bell's dot). Nothing here is logged or written to a file.
//!
//! NO FLICKER. A poll that finds the same list (`rf_win::toasts::diff` is empty) redraws nothing; one that finds a different list
//! keeps the keyboard cursor on its notification (`rf_win::toasts::keep_cursor`) and the scroll where it was.
//!
//! WHAT MOVES. A notification that is removed slides to the side and fades before Windows is asked to remove it; with "Tümünü
//! temizle" they go one after the other (`notif_model::leave_delay`). The panel then has less to show and its glass goes to the new
//! size on a spring (`rf_win::dock::grow::Resize`, in `grow_host.rs`), as it does when a notification arrives. With animations off
//! (the app's setting, or Windows') both happen at once, as before.
//!
//! THE KEYBOARD. Up and Down walk the notifications, Enter starts the program of the one under the cursor, Delete removes it (when
//! removing is offered), Escape closes, Tab visits the buttons.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::settings::MacWidgetId;

use futures::StreamExt;
use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::apps::App as AppEntry;
use rf_win::dock::IconSource;
use rf_win::dock::clock;
use rf_win::dock::panel::{self as geo, CloseCause};
use rf_win::dock::startapps;
use rf_win::toasts::listener::{self, Watch};
use rf_win::toasts::{self, Access, Group, Snapshot, Toast};

use super::backdrop::IslandGlass;
use super::cc_model::Words;
use super::icons::{self, IconCache};
use super::look::Env;
use super::notif_model::{self, Content, GROUP_H};
use super::notif_state;
use super::panel_parts::{self, Look};
use crate::glass_watch::{self, PopupGlass};
use crate::t;

/// The panel's width, logical px.
pub const WIDTH: f32 = notif_model::WIDTH;
/// A group's heading shows its program's icon at this size, logical px.
const ICON: f32 = 22.0;
/// How often the ages ("5 dk") are written again while the panel is open (they change at most once a minute).
const AGE_EVERY: Duration = Duration::from_secs(20);

pub struct NotifView {
    island: Rc<RefCell<IslandGlass>>,
    hwnd: isize,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    /// On the screen or easing out (false while hidden: nothing is built, nothing is kept).
    shown: bool,
    closing: bool,
    anim: Option<(Instant, bool)>,
    focus: FocusHandle,
    stops: RefCell<HashMap<(&'static str, usize), FocusHandle>>,

    /// The reader; it exists only while the panel is open.
    live: Option<Watch>,
    _tasks: Vec<Task<()>>,
    /// What the last reading found (the user's texts: dropped when the panel is hidden).
    snapshot: Option<Snapshot>,
    groups: Vec<Group>,
    confirm_island_route: Option<String>,
    /// The ids in the order they are drawn.
    order: Vec<u32>,
    /// The notification the keyboard is on.
    cursor: Option<u32>,
    /// The notifications whose whole text is shown.
    expanded: std::collections::HashSet<u32>,
    scroll: ScrollHandle,
    icons: IconCache,
    /// The user's date pattern and AM / PM words, for the date of an old notification.
    date_pattern: String,
    am: String,
    pm: String,
    /// The height last given to the window (logical px).
    reported: f32,
    /// The notifications on their way out, each with the moment its own leaving starts (see `leave`). One stays here, out of sight,
    /// until Windows' list no longer has it.
    leaving: Vec<(u32, Instant)>,
    widgets_only: bool,
    edit_widgets: bool,
    widget_feed: Option<super::mac_widgets::MacWidgetFeed>,
}

/// What is removed when a leaving has been shown.
#[derive(Clone, Copy)]
enum Gone {
    /// The leaving ones, one by one: a single notification, or a program's.
    Each,
    All,
}

/// The text has more to it than the panel's three lines show.
fn is_long(body: &str) -> bool {
    toasts::clamp_text(body, 3, 120) != toasts::clamp_text(body, 40, 2000)
}

/// The drawer's "Pin" and "Desktop" buttons: the setting, and the desktop itself (the reload that follows a save finds the settings
/// this process already holds, so it changes nothing on screen).
fn set_on_desktop(id: MacWidgetId, on: bool, cx: &mut App) {
    cx.defer(move |cx| {
        crate::settings::update(cx, |st| st.dock_widgets.set_desktop(id, on));
        super::weather_state::sync(cx);
        super::widgets::on_settings(cx);
    });
}

impl NotifView {
    pub fn new(island: Rc<RefCell<IslandGlass>>, widgets_only: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        NotifView {
            island,
            hwnd: crate::look::window::hwnd_of(window),
            popup: None,
            _watch: None,
            shown: false,
            closing: false,
            anim: None,
            focus: cx.focus_handle(),
            stops: RefCell::new(HashMap::new()),
            live: None,
            _tasks: Vec::new(),
            snapshot: None,
            groups: Vec::new(),
            confirm_island_route: None,
            order: Vec::new(),
            cursor: None,
            expanded: Default::default(),
            scroll: ScrollHandle::new(),
            icons: IconCache::default(),
            date_pattern: "dd.MM.yyyy".into(),
            am: "AM".into(),
            pm: "PM".into(),
            reported: 0.0,
            leaving: Vec::new(),
            widgets_only,
            edit_widgets: false,
            widget_feed: None,
        }
    }

    fn stop(&self, key: &'static str, i: usize, cx: &mut Context<Self>) -> FocusHandle {
        self.stops.borrow_mut().entry((key, i)).or_insert_with(|| cx.focus_handle().tab_stop(true)).clone()
    }

    // ------------------------------------------------------------------ what is shown

    fn content(&self, cx: &App) -> Content {
        match &self.snapshot {
            None => Content::Loading { items: notif_state::last_count(cx) },
            Some(s) if !s.access.may_read() => Content::NoAccess,
            Some(s) if s.toasts.is_empty() => Content::Empty,
            Some(s) => Content::List { groups: self.groups.len(), items: s.toasts.len() },
        }
    }

    fn panel_id(&self) -> rf_win::dock::panel::PanelId {
        if self.widgets_only { super::panel::WIDGETS } else { super::panel::NOTIFICATIONS }
    }

    /// The window's height now, logical px.
    pub fn height(&self, cx: &App) -> f32 {
        if self.widgets_only { 500.0 } else { notif_model::height_for(self.content(cx), false) }
    }

    fn refit(&mut self, cx: &mut Context<Self>) {
        if !self.shown {
            return;
        }
        let h = self.height(cx);
        if (h - self.reported).abs() > 0.5 {
            self.reported = h;
            super::panel::relayout_sized(super::panel::NOTIFICATIONS, (WIDTH, h), cx);
        }
    }

    /// Whether the x and "clear all" are offered (for the keyboard and clicks, outside drawing: `render` has its own answer from the
    /// snapshot it draws).
    fn can_remove(&self) -> bool {
        self.snapshot.as_ref().is_some_and(Snapshot::removal_offered)
    }

    // ------------------------------------------------------------------ opening and closing (called by panel.rs)

    /// About to be shown: start the reader and begin easing in.
    pub fn on_open(&mut self, _dark: bool, _window: &mut Window, cx: &mut Context<Self>) {
        self.shown = true;
        self.closing = false;
        self.anim = Some((Instant::now(), true));
        self.snapshot = None;
        self.groups.clear();
        self.order.clear();
        self.cursor = None;
        self.expanded.clear();
        let f = clock::system_formats();
        (self.date_pattern, self.am, self.pm) = (f.date, f.am, f.pm);
        self.reported = self.height(cx);
        self.start_live(cx);
        if !self.widgets_only { notif_state::panel_open(true, cx); }
        cx.notify();
    }

    /// The button was pressed again while the panel was shrinking back into its island (`grow_host.rs`): the motion turns round and the
    /// panel is open again as it was (its reader never stopped).
    pub fn on_reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = true;
        self.closing = false;
        self.anim = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn on_shown(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_none() && self.shown {
            // an island growing into this panel: its glass is a shape in the window that the growth moves (grow_host.rs)
            self.popup = Some(match super::grow_host::shape_for_attach(self.panel_id(), cx) {
                Some((shape, radius)) => PopupGlass::start_dock_panel_shaped(self.hwnd, dark, shape, radius),
                None => PopupGlass::start_dock_panel(self.hwnd, dark),
            });
            self._watch = Some(glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn on_close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.closing = true;
        self.anim = Some((Instant::now(), false));
        cx.notify();
    }

    /// Hidden: the glass comes off, the reader ends and the user's texts are dropped. The count was told to the dot at each reading.
    pub fn on_hidden(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.shown = false;
        self.anim = None;
        self.popup = None;
        self._watch = None;
        self.live = None;
        self._tasks.clear();
        self.snapshot = None;
        self.groups = Vec::new();
        self.order = Vec::new();
        self.cursor = None;
        self.leaving.clear();
        // (the programs' pictures are small and kept, but not for ever)
        self.icons.retain(|k| k.starts_with("n:"));
        self.widget_feed = None;
        if !self.widgets_only { notif_state::panel_open(false, cx); }
        cx.notify();
    }

    fn start_live(&mut self, cx: &mut Context<Self>) {
        if !self.widgets_only {
            let (tx, mut rx) = futures::channel::mpsc::unbounded::<Snapshot>();
            self.live = Some(listener::watch(toasts::POLL_EVERY, move |s| {
                let _ = tx.unbounded_send(s.clone());
            }));
            let events = cx.spawn(async move |this, cx| {
                while let Some(s) = rx.next().await {
                    if this.update(cx, |me, cx| me.apply(s, cx)).is_err() {
                        break;
                    }
                }
            });
            let ages = cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(AGE_EVERY).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            });
            self._tasks = vec![events, ages];
            return;
        }
        // the ages are written again now and then (a reading that finds the same list tells nobody)
        let ages = cx.spawn(async move |this, cx| {
            let mut tick = 0u32;
            loop {
                if rf_win::power_lifecycle::is_suspended() {
                    rf_win::power_lifecycle::resumed().await;
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    continue;
                }
                let req = this
                    .update(cx, |me, cx| {
                        if !me.shown {
                            return None;
                        }
                        let emp_dark = super::host::effective_panel_emperor(cx).1;
                        let w = cx
                            .try_global::<crate::settings::Settings>()
                            .map(|st| st.dock_widgets)
                            .unwrap_or_default();
                        let need_sec = w.in_drawer(crate::settings::MacWidgetId::DigitalClock)
                            || w.in_drawer(crate::settings::MacWidgetId::WorldClock)
                            || w.in_drawer(crate::settings::MacWidgetId::FocusTimer)
                            || w.in_drawer(crate::settings::MacWidgetId::NowPlaying);
                        let photo = cx.try_global::<crate::settings::Settings>().map_or("", |st| st.dock_widget_photo.as_str());
                        let need = super::mac_widgets::NeedBgFeeds::for_drawer(&w, photo);
                        Some((emp_dark, w.world_cities, need_sec, need))
                    })
                    .ok()
                    .flatten();
                let Some((emp_dark, cities, need_sec, need)) = req else {
                    break;
                };
                if (!need_sec || tick % 3 == 0) && !rf_win::power_lifecycle::in_wake_window(rf_win::power_lifecycle::Wake::Widgets.ms()) {
                    let (dark, bg) = cx
                        .background_executor()
                        .spawn(async move {
                            let dark = emp_dark || rf_win::accent::system_is_dark();
                            let bg = super::mac_widgets::read_bg_snapshot_for(cities, need);
                            (dark, bg)
                        })
                        .await;
                    let keep = this
                        .update(cx, |me, cx| {
                            if !me.shown {
                                return false;
                            }
                            me.widget_feed = Some(super::mac_widgets::assemble_feed(dark, bg, cx));
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if !keep {
                        break;
                    }
                } else {
                    let keep = this
                        .update(cx, |me, cx| {
                            if !me.shown {
                                return false;
                            }
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if !keep {
                        break;
                    }
                }
                tick = tick.wrapping_add(1);
                let step = if need_sec { Duration::from_secs(1) } else { AGE_EVERY };
                cx.background_executor().timer(step).await;
            }
        });
        self._tasks = vec![ages];
    }

    /// A reading arrived. A list that differs in nothing from the one shown redraws nothing.
    fn apply(&mut self, snap: Snapshot, cx: &mut Context<Self>) {
        if !self.shown {
            return;
        }
        let same = self.snapshot.as_ref().is_some_and(|old| old.access == snap.access && old.remove_refused == snap.remove_refused && toasts::diff(&old.toasts, &snap.toasts).is_empty());
        if same {
            return;
        }
        let groups = toasts::group(&snap.toasts);
        let order = toasts::draw_order(&snap.toasts, &groups);
        self.cursor = toasts::keep_cursor(&self.order, self.cursor, &order);
        notif_state::told_by_panel(&snap, cx);
        // (a notification that left and is no longer listed is done with)
        self.leaving.retain(|(id, _)| snap.toasts.iter().any(|t| t.id == *id));
        self.groups = groups;
        self.order = order;
        self.snapshot = Some(snap);
        if let Some(app) = notif_state::take_requested_app(cx)
            && let Some(group) = self.groups.iter().find(|g| g.app_id == app)
            && let Some(snapshot) = &self.snapshot
            && let Some(item) = group.items.first()
        {
            let id = snapshot.toasts[*item].id;
            self.cursor = Some(id);
            if let Some(child) = notif_model::child_index(&self.groups, &snapshot.toasts, id) {
                self.scroll.scroll_to_item(child);
            }
        }
        self.refit(cx);
        cx.notify();
    }

    // ------------------------------------------------------------------ doing things (each is the user's own click or key)

    fn live_now(&self) -> bool {
        self.shown && !self.closing
    }

    /// Starts the program of a notification and puts the panel away.
    fn open_app(&mut self, id: u32, cx: &mut Context<Self>) {
        if !self.live_now() {
            return;
        }
        // (one that is on its way out is not there to be clicked)
        if self.is_leaving(id) {
            return;
        }
        let Some(t) = self.snapshot.as_ref().and_then(|s| s.toasts.iter().find(|t| t.id == id)) else { return };
        if t.app_id.trim().is_empty() {
            return;
        }
        let app = AppEntry { name: t.app.clone(), id: t.app_id.clone() };
        self.closing = true;
        cx.background_executor()
            .spawn(async move {
                if let Err(e) = startapps::launch(&app) {
                    log::debug!("notifications: a program could not be started: {e:#}");
                }
            })
            .detach();
        cx.defer(|cx| super::panel::close(CloseCause::Chosen, cx));
    }

    fn remove(&mut self, id: u32, cx: &mut Context<Self>) {
        if self.live_now() && self.can_remove() && !self.is_leaving(id) {
            self.leave(vec![id], Gone::Each, cx);
        }
    }

    /// Every notification of one program.
    fn remove_many(&mut self, ids: Vec<u32>, cx: &mut Context<Self>) {
        if self.live_now() && self.can_remove() {
            let ids = ids.into_iter().filter(|id| !self.is_leaving(*id)).collect();
            self.leave(ids, Gone::Each, cx);
        }
    }

    fn clear_all(&mut self, cx: &mut Context<Self>) {
        if self.live_now() && self.can_remove() {
            // (in the order they are drawn: from the top down)
            let ids: Vec<u32> = self.order.iter().copied().filter(|id| !self.is_leaving(*id)).collect();
            self.leave(ids, Gone::All, cx);
        }
    }

    fn is_leaving(&self, id: u32) -> bool {
        self.leaving.iter().any(|(l, _)| *l == id)
    }

    /// `ids` leave, one after the other, and when the last has gone Windows is asked to remove them (`what`). A notification Windows
    /// keeps all the same (it refused, or the call failed) is shown again after `LEAVE_HOLD_MS`. With animations off the removal is
    /// asked for at once and nothing moves.
    fn leave(&mut self, ids: Vec<u32>, what: Gone, cx: &mut Context<Self>) {
        let asked = ids.clone();
        let ask = move |me: &Self| {
            if let Some(l) = &me.live {
                match what {
                    Gone::Each => asked.iter().for_each(|&id| l.remove(id)),
                    Gone::All => l.clear(),
                }
            }
        };
        if !crate::settings::animations() || ids.is_empty() {
            ask(self);
            return;
        }
        let (now, n) = (Instant::now(), ids.len());
        for (i, id) in ids.iter().enumerate() {
            self.leaving.push((*id, now + Duration::from_millis(u64::from(notif_model::leave_delay(i, n)))));
        }
        let total = Duration::from_millis(u64::from(notif_model::leave_total(n)));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(total).await;
            if this.update(cx, |me, _| if me.shown { ask(me) }).is_err() {
                return;
            }
            cx.background_executor().timer(Duration::from_millis(u64::from(notif_model::LEAVE_HOLD_MS))).await;
            // (still listed: it was not removed, so it is shown again)
            let _ = this.update(cx, |me, cx| {
                let before = me.leaving.len();
                me.leaving.retain(|(id, _)| !ids.contains(id));
                if me.leaving.len() != before {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// How a notification is drawn at this moment: its opacity and how far it has slid (whole and in its place unless it is leaving),
    /// and whether its leaving is still moving.
    fn leave_state(&self, id: u32, now: Instant) -> (f32, f32, bool) {
        let Some((_, start)) = self.leaving.iter().find(|(l, _)| *l == id) else { return (1.0, 0.0, false) };
        let since = if now >= *start { now.duration_since(*start).as_millis() as i64 } else { -(start.duration_since(now).as_millis() as i64) };
        let (alpha, slide) = notif_model::leave_frame(since);
        (alpha, slide, since < i64::from(notif_model::LEAVE_MS))
    }

    fn open_privacy(&mut self, cx: &mut Context<Self>) {
        if !self.live_now() {
            return;
        }
        self.closing = true;
        panel_parts::open_uri(toasts::PRIVACY_PAGE);
        cx.defer(|cx| super::panel::close(CloseCause::Chosen, cx));
    }

    fn move_cursor(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(next) = notif_model::step_cursor(&self.order, self.cursor, down) else { return };
        self.cursor = Some(next);
        if let Some(s) = &self.snapshot
            && let Some(child) = notif_model::child_index(&self.groups, &s.toasts, next)
        {
            self.scroll.scroll_to_item(child);
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ drawing the parts

    /// A program's picture at `logical` px, a first-letter box until it has arrived.
    fn picture(&mut self, app_id: &str, name: &str, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let scale = cx.try_global::<Env>().map_or(1.0, |e| e.scale);
        let px_size = (ICON * scale.max(1.0)).ceil() as u32;
        let key = format!("n:{app_id}@{px_size}");
        if !app_id.is_empty() {
            if let Some(img) = self.icons.get(&key) {
                return gpui_kit::img(img).size(px(ICON)).into_any_element();
            }
            if self.icons.start_loading(&key, Instant::now()) {
                let (k, src) = (key.clone(), IconSource::Packaged(app_id.to_string()));
                cx.spawn(async move |this, cx| {
                    let srcs = vec![src];
                    let bgra = cx.background_executor().spawn(async move { icons::load_bgra(&srcs, px_size) }).await;
                    let retry = this.update(cx, |me, cx| {
                        let retry = me.icons.finish(&k, bgra.and_then(icons::to_image), Instant::now());
                        cx.notify();
                        retry
                    });
                    if matches!(retry, Ok(true)) {
                        cx.background_executor().timer(icons::RETRY_AFTER).await;
                        let _ = this.update(cx, |_, cx| cx.notify());
                    }
                })
                .detach();
            }
        }
        div()
            .size(px(ICON))
            .flex_shrink_0()
            .rounded(px(ICON * 0.24))
            .bg(look.pal.placeholder_fill().hsla())
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(ICON * 0.5))
            .child(super::plan::initial(name))
            .into_any_element()
    }

    /// The date of an old notification in the user's own format.
    fn date_text(&self, created: i64) -> String {
        toasts::local_clock(created).map(|t| clock::format_pattern(&self.date_pattern, &t, &self.am, &self.pm)).unwrap_or_default()
    }

    /// `removable` comes from the snapshot being drawn (which `render` has taken out of `self` for the drawing: asking `self` here would
    /// always say no and the x would never be drawn).
    fn render_item(&self, t: &Toast, removable: bool, (now, today): (i64, i64), look: &Look, words: Words, cx: &mut Context<Self>) -> AnyElement {
        let id = t.id;
        let selected = self.cursor == Some(id);
        let (hover, pressed, ring) = (look.pal.hover_fill().hsla(), look.pal.pressed_fill().hsla(), look.accent);
        let secondary = look.pal.text_secondary().hsla();
        // (a notification Windows gave no time has no age; it is not "1 January 1970")
        let when = toasts::age_of(t.created, now, today, || toasts::local_day(t.created)).map(|age| notif_model::time_text(age, &self.date_text(t.created), words)).unwrap_or_default();
        let x = panel_parts::round_button(("notif-x", id as usize), L::X, 24.0, look, None, Some(t!("Bu bildirimi kaldır")), true)
            .on_click(cx.listener(move |this, _, _, cx| {
                // (the click is the x's: the row under it must not start the program)
                cx.stop_propagation();
                this.remove(id, cx);
            }));
        let long = is_long(&t.body);
        let open = long && self.expanded.contains(&id);
        let body = if open { toasts::clamp_text(&t.body, 40, 2000) } else { toasts::body_lines(&t.body) };
        let accent = look.accent;
        let (alpha, slide, _) = self.leave_state(id, Instant::now());
        h_flex()
            .id(("notif", id as usize))
            .group("notif-row")
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .flex_shrink_0()
            // (on its way out: it slides to the side and fades)
            .when(alpha < 1.0 || slide > 0.0, |d| d.relative().left(px(slide)).opacity(alpha))
            .px(px(10.))
            .py(px(8.))
            .gap(px(8.))
            .items_start()
            .rounded(px(10.))
            .border_2()
            .border_color(if selected { ring } else { transparent_black() })
            .bg(look.pal.field_fill().hsla())
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(pressed))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .items_baseline()
                            .child(div().flex_1().min_w_0().truncate().text_sm().font_weight(FontWeight::SEMIBOLD).child(t.title.clone()))
                            .child(div().flex_shrink_0().text_xs().text_color(secondary).child(when)),
                    )
                    .when(!body.is_empty(), |d| d.child(div().w_full().when(!open, |d| d.line_clamp(3).text_ellipsis()).text_xs().text_color(secondary).child(body)))
                    .when(long, |d| {
                        d.child(
                            div()
                                .id(("notif-more", id as usize))
                                .text_xs()
                                .text_color(accent)
                                .cursor_pointer()
                                .child(if open { t!("Daha az") } else { t!("Daha fazla") })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if !this.expanded.remove(&id) {
                                        this.expanded.insert(id);
                                    }
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(removable, |d| d.child(div().flex_shrink_0().opacity(if selected { 1.0 } else { 0.0 }).group_hover("notif-row", |s| s.opacity(1.0)).child(x)))
            .on_click(cx.listener(move |this, _, _, cx| this.open_app(id, cx)))
            .into_any_element()
    }

    fn render_list(&mut self, snap: &Snapshot, removable: bool, look: &Look, words: Words, cx: &mut Context<Self>) -> AnyElement {
        let (now, secondary) = (toasts::now_unix(), look.pal.text_secondary().hsla());
        let today = toasts::local_day(now);
        let groups = self.groups.clone();
        let mut column = v_flex().id("notif-list").w_full().min_w_0().flex_1().min_h_0().gap(px(notif_model::GAP)).overflow_y_scroll().overflow_x_hidden().track_scroll(&self.scroll);
        let at = Instant::now();
        for (gi, g) in groups.iter().enumerate() {
            let name = if g.app.trim().is_empty() { notif_model::unknown_app(words).to_string() } else { g.app.clone() };
            let picture = self.picture(&g.app_id, &name, look, cx);
            let app_id = g.app_id.clone();
            let app_name = name.clone();
            let island_banner = cx.try_global::<crate::settings::Settings>()
                .is_some_and(|s| s.island_notification_apps.contains_key(&app_id));
            let confirming = self.confirm_island_route.as_deref() == Some(&app_id);
            let muted = cx.try_global::<crate::settings::Settings>()
                .is_some_and(|s| s.island_muted_notification_apps.contains(&app_id));
            let mute_id = app_id.clone();
            // (a program's heading goes with the last of its notifications)
            let heading = g.items.iter().map(|&i| self.leave_state(snap.toasts[i].id, at).0).fold(0.0f32, f32::max);
            column = column.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .h(px(GROUP_H))
                    .flex_shrink_0()
                    .when(heading < 1.0, |d| d.opacity(heading))
                    .px(px(6.))
                    .gap(px(8.))
                    .items_center()
                    .group("notif-app")
                    .child(picture)
                    .child(div().flex_1().min_w_0().truncate().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(secondary).child(name))
                    .child(div().flex_shrink_0().text_xs().text_color(secondary).child(g.items.len().to_string()))
                    .when(island_banner, |d| d.child(
                        div().id(("notif-island-mute", gi)).text_xs().text_color(secondary).cursor_pointer()
                            .child(if muted { "Unmute Island" } else { "Mute Island" })
                            .on_click(cx.listener(move |_, _, _, cx| {
                                crate::settings::update(cx, |s| {
                                    if muted {
                                        s.island_muted_notification_apps.remove(&mute_id);
                                    } else {
                                        s.island_muted_notification_apps.insert(mute_id.clone());
                                    }
                                });
                                cx.notify();
                            }))
                    ))
                    .when(!app_id.is_empty(), |d| d.child(
                        div().id(("notif-island-route", gi)).text_xs().text_color(secondary).cursor_pointer()
                            .child(if island_banner { "Use Windows banners" } else if confirming { "Confirm Windows banners are off" } else { "Set up Island banners" })
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if island_banner {
                                    crate::settings::update(cx, |s| { s.island_notification_apps.remove(&app_id); });
                                    super::notif_state::open_windows_settings();
                                } else if confirming {
                                    crate::settings::update(cx, |s| {
                                        s.dock_top_pill.island_notifications = true;
                                        s.island_notification_apps.insert(app_id.clone(), app_name.clone());
                                    });
                                    view.confirm_island_route = None;
                                } else {
                                    view.confirm_island_route = Some(app_id.clone());
                                    super::notif_state::open_windows_settings();
                                }
                                cx.notify();
                            }))
                    ))
                    .when(removable, |d| {
                        let ids: Vec<u32> = g.items.iter().map(|&i| snap.toasts[i].id).collect();
                        let x = panel_parts::round_button(("notif-app-x", gi), L::X, 22.0, look, None, Some(t!("Bu programın bildirimlerini kaldır")), true)
                            .on_click(cx.listener(move |this, _, _, cx| this.remove_many(ids.clone(), cx)));
                        d.child(div().flex_shrink_0().opacity(0.0).group_hover("notif-app", |s| s.opacity(1.0)).child(x))
                    }),
            );
            for &i in &g.items {
                column = column.child(self.render_item(&snap.toasts[i], removable, (now, today), look, words, cx));
            }
        }
        column.into_any_element()
    }

    fn render_header(&self, look: &Look, show_clear: bool, cx: &mut Context<Self>) -> AnyElement {
        let focus = self.stop("notif-clear", 0, cx);
        let dnd = cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_dnd) || super::right::is_dnd();
        let (hover, pressed, ring) = (look.pal.hover_fill().hsla(), look.pal.pressed_fill().hsla(), look.accent);
        h_flex()
            .h(px(notif_model::HEADER_H))
            .flex_shrink_0()
            .items_center()
            .gap(px(6.))
            .px(px(4.))
            .child(div().flex_1().min_w_0().truncate().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(t!("Bildirimler")))
            .child(
                div()
                    .id("notif-dnd")
                    .h(px(28.))
                    .px(px(8.))
                    .gap(px(5.))
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .when(dnd, |d| d.bg(look.accent).text_color(look.on_accent))
                    .when(!dnd, |d| d.hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed)))
                    .child(Icon::new(if dnd { L::BellOff } else { L::Bell }).size(px(13.)).text_color(if dnd { look.on_accent } else { look.pal.text().hsla() }))
                    .child("DND")
                    .on_click(move |_, _, cx| {
                        let next = !dnd;
                        super::right::set_dnd(next);
                        crate::settings::update(cx, |st| st.dock_dnd = next);
                        cx.refresh_windows();
                    }),
            )
            .when(show_clear, |d| {
                d.child(
                    div()
                        .id("notif-clear")
                        .h(px(30.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .rounded(px(8.))
                        .border_2()
                        .border_color(transparent_black())
                        .cursor_pointer()
                        .text_sm()
                        .track_focus(&focus)
                        .focus_visible(move |s| s.border_color(ring))
                        .hover(move |s| s.bg(hover))
                        .active(move |s| s.bg(pressed))
                        .child(t!("Tümünü temizle"))
                        .on_click(cx.listener(|this, _, _, cx| this.clear_all(cx))),
                )
            })
            .into_any_element()
    }

    fn render_message(&self, look: &Look, words: Words, access: Option<Access>, cx: &mut Context<Self>) -> AnyElement {
        let secondary = look.pal.text_secondary().hsla();
        let Some(a) = access else {
            // no notification
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(Icon::new(L::Bell).size(px(28.)).text_color(secondary))
                .child(div().text_sm().text_color(secondary).child(t!("Bildirim yok")))
                .into_any_element();
        };
        let focus = self.stop("notif-privacy", 0, cx);
        let (hover, pressed, ring) = (look.pal.hover_fill().hsla(), look.pal.pressed_fill().hsla(), look.accent);
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .px(px(12.))
            .child(div().text_sm().text_center().text_color(secondary).child(notif_model::access_line(a, words)))
            .child(
                div()
                    .id("notif-privacy")
                    .h(px(34.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .rounded(px(10.))
                    .border_2()
                    .border_color(transparent_black())
                    .bg(look.pal.field_fill().hsla())
                    .cursor_pointer()
                    .text_sm()
                    .track_focus(&focus)
                    .focus_visible(move |s| s.border_color(ring))
                    .hover(move |s| s.bg(hover))
                    .active(move |s| s.bg(pressed))
                    .child(t!("Bildirim ayarlarını aç"))
                    .on_click(cx.listener(|this, _, _, cx| this.open_privacy(cx))),
            )
            .into_any_element()
    }
}

impl Render for NotifView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // hidden: nothing to build, nothing of the user's is held
        if !self.shown {
            return div().size_full().into_any_element();
        }
        let (pal, _) = super::host::frame_palette(&self.island, window);
        let look = Look::of(pal);
        let words = Words::current();
        // The island's glass is growing into this panel (`grow_host.rs`): the motion decides what is seen, the 120 ms easing stays out of it.
        let grown = super::grow_host::view_frame(self.panel_id(), cx);
        let fill = glass_watch::dock_panel_fill(look.dark, grown.map_or_else(|| self.popup.as_ref().is_none_or(|g| g.fallback()), |g| g.plain));
        let frame = match (self.anim, grown) {
            (_, Some(_)) | (None, None) => geo::Frame { opacity: 1.0, drop_px: 0.0, done: true },
            (Some((t, opening)), None) => geo::frame(t.elapsed().as_millis() as u32, opening, crate::settings::animations()),
        };
        let now = Instant::now();
        let leaving = self.leaving.iter().any(|(id, _)| self.leave_state(*id, now).2);
        if !frame.done || grown.is_some_and(|g| g.moving) || leaving {
            window.request_animation_frame();
        }

        let wd_cfg = cx.try_global::<crate::settings::Settings>().map(|s| s.dock_widgets).unwrap_or_default();
        let has_widgets = self.edit_widgets || MacWidgetId::ALL.into_iter().any(|id| wd_cfg.in_drawer(id));
        // (the snapshot is taken out for the drawing, which needs `self` for the pictures, and put back)
        let snap = self.snapshot.take();
        // (one answer for the header's "clear all" and every row's x, from the snapshot in hand)
        let removable = snap.as_ref().is_some_and(Snapshot::removal_offered);
        let header = if self.widgets_only {
            h_flex().gap(px(8.0)).items_center()
                .child(Icon::new(L::LayoutGrid).size(px(18.0)).text_color(look.accent))
                .child(div().font_weight(FontWeight::SEMIBOLD).child("Widgets"))
                .into_any_element()
        } else {
            self.render_header(&look, removable, cx)
        };
        let notif_section = if self.widgets_only { div().into_any_element() } else { match &snap {
            None => div().h(px(40.0)).into_any_element(),
            Some(s) if !s.access.may_read() => self.render_message(&look, words, Some(s.access), cx),
            Some(s) if s.toasts.is_empty() => h_flex()
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(14.0))
                .bg(look.pal.field_fill().hsla())
                .gap(px(8.0))
                .items_center()
                .child(Icon::new(L::Bell).size(px(15.0)).text_color(look.pal.text_secondary().hsla()))
                .child(div().text_xs().text_color(look.pal.text_secondary().hsla()).child(t!("Bildirim yok")))
                .into_any_element(),
            Some(s) => div()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(self.render_list(s, removable, &look, words, cx))
                .into_any_element(),
        }};
        self.snapshot = snap;

        let widgets_stack = if self.widgets_only {
            let mut feed = self
                .widget_feed
                .clone()
                .unwrap_or_else(|| super::mac_widgets::cached_fallback_feed(look.dark, cx));
            feed.local = rf_win::dock::clock::local_time();
            feed.dark = look.dark;
            super::more_widgets::live(&mut feed.more, cx);

            let show_clk = wd_cfg.in_drawer(MacWidgetId::DigitalClock);
            let show_cal = wd_cfg.in_drawer(MacWidgetId::MonthCalendar);
            if self.edit_widgets {
                v_flex()
                    .w_full()
                    .gap(px(8.0))
                    .p(px(10.0))
                    .rounded(px(16.0))
                    .bg(look.pal.field_fill().hsla())
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child("EDIT EASYWIDGETS"))
                    .children(MacWidgetId::ALL.into_iter().map(|id| {
                        let in_d = wd_cfg.in_drawer(id);
                        let on_d = wd_cfg.on_desktop(id);
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .py(px(4.0))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(id.title()))
                                    .child(div().text_xs().text_color(look.pal.text_secondary().hsla()).truncate().child(id.subtitle())),
                            )
                            .child(
                                div()
                                    .id(("nc-ed-dr", id.index()))
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(7.0))
                                    .bg(if in_d { look.accent } else { look.pal.hover_fill().hsla() })
                                    .text_xs()
                                    .text_color(if in_d { look.on_accent } else { look.pal.text().hsla() })
                                    .cursor_pointer()
                                    .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                        cx.stop_propagation();
                                        crate::settings::update(cx, |st| st.dock_widgets.set_drawer(id, !in_d));
                                    })
                                    .child(if in_d { "In Drawer" } else { "Add Drawer" }),
                            )
                            .child(
                                div()
                                    .id(("nc-ed-dk", id.index()))
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(7.0))
                                    .bg(if on_d { look.accent } else { look.pal.hover_fill().hsla() })
                                    .text_xs()
                                    .text_color(if on_d { look.on_accent } else { look.pal.text().hsla() })
                                    .cursor_pointer()
                                    .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                        cx.stop_propagation();
                                        set_on_desktop(id, !on_d, cx);
                                    })
                                    .child(if on_d { "Desktop On" } else { "Pin Desktop" }),
                            )
                    }))
                    .into_any_element()
            } else if has_widgets {
                v_flex()
                    .w_full()
                    .min_w_0()
                    .overflow_x_hidden()
                    .gap(px(10.0))
                    .items_center()
                    .when(show_clk || show_cal, |d| {
                        d.child(
                            h_flex()
                                .w_full()
                                .max_w(px(340.0))
                                .gap(px(12.0))
                                .justify_center()
                                .when(show_clk, |r| r.child(super::mac_widgets::render_widget(MacWidgetId::DigitalClock, wd_cfg.size_of(MacWidgetId::DigitalClock), &feed)))
                                .when(show_cal, |r| r.child(super::mac_widgets::render_widget(MacWidgetId::MonthCalendar, wd_cfg.size_of(MacWidgetId::MonthCalendar), &feed))),
                        )
                    })
                    .when(wd_cfg.in_drawer(MacWidgetId::Batteries), |d| {
                        d.child(super::mac_widgets::render_widget(MacWidgetId::Batteries, wd_cfg.size_of(MacWidgetId::Batteries), &feed))
                    })
                    .when(wd_cfg.in_drawer(MacWidgetId::WorldClock), |d| {
                        d.child(super::mac_widgets::render_widget(MacWidgetId::WorldClock, wd_cfg.size_of(MacWidgetId::WorldClock), &feed))
                    })
                    .when(wd_cfg.in_drawer(MacWidgetId::ScreenTime), |d| {
                        d.child(super::mac_widgets::render_widget(MacWidgetId::ScreenTime, wd_cfg.size_of(MacWidgetId::ScreenTime), &feed))
                    })
                    .when(wd_cfg.in_drawer(MacWidgetId::Weather), |d| {
                        d.child(super::mac_widgets::render_widget(MacWidgetId::Weather, wd_cfg.size_of(MacWidgetId::Weather), &feed))
                    })
                    // (the later widgets, in their own order; two small ones share a row)
                    .when(MacWidgetId::ALL.into_iter().skip(6).any(|id| wd_cfg.in_drawer(id)), |d| {
                        d.child(
                            h_flex().w_full().max_w(px(340.0)).flex_wrap().gap(px(12.0)).children(
                                MacWidgetId::ALL
                                    .into_iter()
                                    .skip(6)
                                    .filter(|&id| wd_cfg.in_drawer(id))
                                    .map(|id| super::mac_widgets::render_widget(id, wd_cfg.size_of(id), &feed)),
                            ),
                        )
                    })
                    .into_any_element()
            } else {
                div().p(px(12.0)).child("No widgets yet").into_any_element()
            }
        } else { div().into_any_element() };

        let scroll_area = div()
            .id("nc-drawer-scroll")
            .w_full()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .overflow_x_hidden()
            .child(if self.widgets_only {
                super::motion::enter_tab(widgets_stack, SharedString::from(format!("nc-wd-mode-{}", self.edit_widgets as u8)), 5.0)
            } else {
                notif_section
            });

        let edit_btn_bg = if self.edit_widgets { look.accent } else { look.pal.field_fill().hsla() };
        let edit_btn_fg = if self.edit_widgets { look.on_accent } else { look.pal.text().hsla() };
        let footer = h_flex()
            .w_full()
            .flex_shrink_0()
            .pt(px(4.0))
            .justify_center()
            .gap(px(8.0))
            .when(self.widgets_only, |d| d.child(
                div()
                    .id("nc-edit-widgets-btn")
                    .px(px(14.0))
                    .py(px(5.0))
                    .rounded_full()
                    .bg(edit_btn_bg)
                    .cursor_pointer()
                    .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(edit_btn_fg)
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        this.edit_widgets = !this.edit_widgets;
                        cx.notify();
                    }))
                    .child(if self.edit_widgets { "Done" } else if has_widgets { "Edit Widgets" } else { "Add Widgets" }),
            ))
            .child(
                div()
                    .id("nc-close-btn")
                    .size(px(26.0))
                    .rounded_full()
                    .bg(look.pal.field_fill().hsla())
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.defer(|cx| super::panel::close(CloseCause::Escape, cx));
                    })
                    .child(Icon::new(L::X).size(px(13.0)).text_color(look.pal.text().hsla())),
            );

        let body = v_flex()
            .size_full()
            .p(px(notif_model::PAD))
            .gap(px(notif_model::GAP))
            .opacity(frame.opacity)
            .mt(px(frame.drop_px))
            .child(header)
            .child(scroll_area)
            .child(footer);
        div()
            .id(if self.widgets_only { "widgets-panel" } else { "notifications-panel" })
            .relative()
            .size_full()
            .when(grown.is_none(), |d| d.bg(fill))
            .when(super::look::emperor(), |d| d.border_1().border_color(rgb(super::look::EMPEROR_GOLD)).rounded(crate::theme::RADIUS))
            .children(grown.map(|g| super::grow_view::wash(&g, fill)))
            .children(grown.and_then(|g| super::grow_view::hairline(&g, look.pal)))
            .text_color(look.pal.text().hsla())
            .text_size(px(13.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| match ev.keystroke.key.as_str() {
                "escape" => {
                    cx.stop_propagation();
                    cx.defer(|cx| super::panel::close(CloseCause::Escape, cx));
                }
                "tab" => {
                    cx.stop_propagation();
                    if ev.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                }
                "down" | "up" => {
                    cx.stop_propagation();
                    this.move_cursor(ev.keystroke.key == "down", cx);
                }
                // the whole text of the notification under the cursor
                "right" | "left" => {
                    if let Some(id) = this.cursor {
                        cx.stop_propagation();
                        if ev.keystroke.key == "right" {
                            this.expanded.insert(id);
                        } else {
                            this.expanded.remove(&id);
                        }
                        cx.notify();
                    }
                }
                "enter" => {
                    if let Some(id) = this.cursor {
                        cx.stop_propagation();
                        this.open_app(id, cx);
                    }
                }
                "delete" | "backspace" => {
                    if let Some(id) = this.cursor {
                        cx.stop_propagation();
                        this.remove(id, cx);
                    }
                }
                _ => {}
            }))
            .child(match grown {
                Some(g) => super::grow_view::body(&g, body).into_any_element(),
                None => body.into_any_element(),
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::is_long;

    #[test]
    fn only_a_long_text_is_offered_whole() {
        assert!(!is_long(""));
        assert!(!is_long("Two short\nlines"));
        assert!(is_long("one\ntwo\nthree\nfour"));
        assert!(is_long(&"word ".repeat(40)));
    }
}
