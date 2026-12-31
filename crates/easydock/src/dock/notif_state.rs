//! Shares Windows notification snapshots between the bell and Island previews.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;
use futures::StreamExt;
use gpui_kit::*;
use rf_win::toasts::hint::{Dot, DotCount};
use rf_win::toasts::{self, Access, Snapshot, Toast};

use super::right::RightIsland;

pub fn open_windows_settings() {
    super::panel_parts::open_uri("ms-settings:notifications");
}

struct RequestedApp(String);
impl Global for RequestedApp {}

pub(super) fn show_app(app: String, cx: &mut App) {
    cx.set_global(RequestedApp(app));
}

pub(super) fn take_requested_app(cx: &mut App) -> Option<String> {
    cx.has_global::<RequestedApp>().then(|| cx.remove_global::<RequestedApp>().0)
}

pub struct NotifState {
    pub access: Access,
    pub count: usize,
    dot: Option<Dot>,
    /// The bell's panel is open (it reads the list itself, so the worker's hint reads are paused).
    panel_open: bool,
    right: Entity<RightIsland>,
    /// The channel the worker's thread tells through (kept so that a worker started later uses the same task).
    tx: futures::channel::mpsc::UnboundedSender<(Instant, Snapshot)>,
    last_read: Option<Instant>,
    seen: Option<HashMap<u32, u64>>,
}

impl Global for NotifState {}

/// Sets the state up (nothing runs yet): called once, when the right island exists.
pub fn init(right: Entity<RightIsland>, cx: &mut App) {
    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    cx.set_global(NotifState { access: Access::NotAsked, count: 0, dot: None, panel_open: false, right, tx, last_read: None, seen: None });
    cx.spawn(async move |cx| {
        while let Some((at, snapshot)) = rx.next().await {
            cx.update(|cx| apply(at, &snapshot, cx));
        }
    })
    .detach();
    sync(cx);
}

fn toast_signature(toast: &Toast) -> u64 {
    let mut hasher = DefaultHasher::new();
    (&toast.app_id, toast.created, &toast.title, &toast.body).hash(&mut hasher);
    hasher.finish()
}

fn wants_banner(toast: &Toast, previous: &HashMap<u32, u64>, settings: &crate::settings::Settings, recent_since: i64) -> bool {
    settings.island_notification_apps.contains_key(&toast.app_id)
        && !settings.island_muted_notification_apps.contains(&toast.app_id)
        && (toast.created == 0 || toast.created >= recent_since)
        && previous.get(&toast.id) != Some(&toast_signature(toast))
}

fn apply(at: Instant, snapshot: &Snapshot, cx: &mut App) {
    if !cx.has_global::<NotifState>() { return }
    let signatures = snapshot.toasts.iter().map(|t| (t.id, toast_signature(t))).collect();
    let (right, changed, previous, panel_open) = {
        let s = cx.global_mut::<NotifState>();
        if s.dot.is_none() || s.last_read.is_some_and(|last| last >= at) {
            return;
        }
        s.last_read = Some(at);
        let changed = s.access != snapshot.access || s.count != snapshot.toasts.len();
        s.access = snapshot.access;
        s.count = snapshot.toasts.len();
        let previous = std::mem::replace(&mut s.seen, snapshot.access.may_read().then_some(signatures));
        (s.right.clone(), changed, previous, s.panel_open)
    };
    if changed {
        redraw_bells(right, cx);
    }
    let Some(previous) = previous else { return };
    if panel_open || rf_win::power_lifecycle::is_suspended() { return }
    let Some(settings) = cx.try_global::<crate::settings::Settings>() else { return };
    if !settings.dock_top_pill.menu_bar_mode || !settings.dock_top_pill.island_notifications || settings.dock_dnd || super::right::is_dnd() {
        return;
    }
    let max_age = toasts::now_unix().saturating_sub(30);
    let arrivals: Vec<_> = snapshot.toasts.iter()
        .filter(|toast| wants_banner(toast, &previous, settings, max_age))
        .cloned().collect();
    for group in toasts::group(&arrivals) {
        let toast = &arrivals[group.items[0]];
        super::easy_island::push_notification(toast, group.items.len(), cx);
    }
}

/// Every dock's bell draws again (the badge is read from here by the right island of each monitor's dock, not only by the home one's).
fn redraw_bells(home: Entity<RightIsland>, cx: &mut App) {
    let id = home.entity_id();
    home.update(cx, |_, cx| cx.notify());
    for other in super::host::right_islands(cx) {
        if other.entity_id() != id {
            other.update(cx, |_, cx| cx.notify());
        }
    }
}

/// Starts or stops the worker to match the setting.
pub fn sync(cx: &mut App) {
    if !cx.has_global::<NotifState>() {
        return;
    }
    let on = cx.try_global::<crate::settings::Settings>().is_none_or(|s| s.dock_own_notifications);
    let running = cx.global::<NotifState>().dot.is_some();
    if on == running {
        return;
    }
    if on {
        let tx = cx.global::<NotifState>().tx.clone();
        let mut previous = (Access::NotAsked, HashMap::new());
        let dot = toasts::hint::start_snapshots(move |at, snapshot| {
            let next = (snapshot.access, snapshot.toasts.iter().map(|t| (t.id, toast_signature(t))).collect());
            let changed = previous != next;
            previous = next;
            let _ = tx.unbounded_send((at, snapshot));
            changed
        });
        log::debug!("notifications: the badge's count is followed (the folder is watched: {})", dot.hinted());
        let s = cx.global_mut::<NotifState>();
        // (switched on while the panel is open: the worker starts paused)
        dot.pause(s.panel_open);
        s.dot = Some(dot);
    } else {
        let right = {
            let s = cx.global_mut::<NotifState>();
            s.dot = None;
            s.count = 0;
            s.access = Access::NotAsked;
            s.seen = None;
            s.last_read = None;
            s.right.clone()
        };
        redraw_bells(right, cx);
    }
}

/// The bell's panel opened or went away. While it is open the worker reads nothing for the folder's changes (the panel polls the list
/// every 2 s); when it goes away the worker makes one read for what changed meanwhile.
pub fn panel_open(open: bool, cx: &mut App) {
    if !cx.has_global::<NotifState>() {
        return;
    }
    let s = cx.global_mut::<NotifState>();
    s.panel_open = open;
    if let Some(dot) = s.dot.as_ref() {
        dot.pause(open);
    }
}

/// The number on the bell's badge (issue 1953): the count of notifications, while the badge is worn.
pub fn badge(cx: &App) -> Option<usize> {
    cx.try_global::<NotifState>().filter(|s| s.dot.is_some() && toasts::dot_visible(s.access, s.count)).map(|s| s.count)
}

/// The open panel found this: the badge follows at once, and the worker takes it as the count.
pub fn told_by_panel(snapshot: &Snapshot, cx: &mut App) {
    if !cx.has_global::<NotifState>() {
        return;
    }
    let c = DotCount { access: snapshot.access, count: snapshot.toasts.len() };
    if let Some(dot) = cx.global::<NotifState>().dot.as_ref() {
        dot.set(c);
    }
    apply(Instant::now(), snapshot, cx);
}

/// The last count (for the panel's first guess at its height before the list has been read).
pub fn last_count(cx: &App) -> usize {
    cx.try_global::<NotifState>().map_or(0, |s| s.count)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use rf_win::toasts::Toast;
    use super::{toast_signature, wants_banner};

    #[test]
    fn banner_routing_requires_opt_in_and_deduplicates_by_notification() {
        let toast = Toast {
            id: 7, app_id: "App.Id".into(), app: "App".into(),
            title: "Message".into(), body: "First".into(), created: 100,
        };
        let mut settings = crate::settings::Settings::default();
        let previous = HashMap::from([(toast.id, toast_signature(&toast))]);
        assert!(!wants_banner(&toast, &HashMap::new(), &settings, 90));

        settings.island_notification_apps.insert(toast.app_id.clone(), toast.app.clone());
        assert!(wants_banner(&toast, &HashMap::new(), &settings, 90));
        assert!(!wants_banner(&toast, &previous, &settings, 90));
        assert!(!wants_banner(&toast, &HashMap::new(), &settings, 101));

        let replacement = Toast { body: "Second".into(), ..toast };
        assert!(wants_banner(&replacement, &previous, &settings, 90));
        settings.island_muted_notification_apps.insert(replacement.app_id.clone());
        assert!(!wants_banner(&replacement, &previous, &settings, 90));
    }
}
