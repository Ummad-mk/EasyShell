//! The window both of the dock's icon pop-ups (the app menu and the hover preview) are shown in: a transparent GPUI pop-up made hidden,
//! kept after its first use and shown, moved and hidden by `rf_win::dock::panel::{show_at, hide}`. It is made WHEN FIRST NEEDED (a
//! right click, a pointer that has rested on an icon), never at the dock's start: a hidden window costs memory and a swap chain for
//! nothing until someone asks for it. One that nobody has seen for [`FREE_AFTER`] minutes is destroyed again (PLAN.md 5.7): its
//! owner forgets it, and the next use makes it as the first one did.

use std::time::Duration;

use gpui_kit::*;
use rf_win::dock::layout::Rect;

/// Minutes in a row a pop-up must be found hidden before its window is given back.
const FREE_AFTER: u32 = 5;

/// How a pop-up's owner destroys the window it was given (and does nothing if the pop-up is in use).
pub type Free = fn(isize, &mut App);

struct Kept {
    hwnd: isize,
    /// Looks in a row that found it hidden.
    unseen: u32,
    free: Free,
}

#[derive(Default)]
struct Keeper {
    kept: Vec<Kept>,
    looking: Option<Task<()>>,
}

impl Global for Keeper {}

fn keep(hwnd: isize, free: Free, cx: &mut App) {
    if !cx.has_global::<Keeper>() {
        cx.set_global(Keeper::default());
    }
    let keeper = cx.global_mut::<Keeper>();
    keeper.kept.retain(|k| k.hwnd != hwnd);
    keeper.kept.push(Kept { hwnd, unseen: 0, free });
    if keeper.looking.is_some() {
        return;
    }
    let task = cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(60)).await;
            // (nothing wakes while the PC is locked or the screen is off)
            rf_win::power_lifecycle::resumed().await;
            cx.update(|cx| {
                let due = look(&mut cx.global_mut::<Keeper>().kept, rf_win::dock::panel::exists, rf_win::dock::panel::is_visible);
                for (hwnd, free) in due {
                    log::debug!("dock: an unused pop-up window is given back");
                    free(hwnd, cx);
                }
            });
        }
    });
    cx.global_mut::<Keeper>().looking = Some(task);
}

/// One look a minute: windows that are gone are forgotten, those unseen long enough are returned.
fn look(kept: &mut Vec<Kept>, exists: impl Fn(isize) -> bool, visible: impl Fn(isize) -> bool) -> Vec<(isize, Free)> {
    kept.retain(|k| exists(k.hwnd));
    let mut due = Vec::new();
    for k in kept {
        k.unseen = if visible(k.hwnd) { 0 } else { k.unseen + 1 };
        if k.unseen >= FREE_AFTER {
            k.unseen = 0;
            due.push((k.hwnd, k.free));
        }
    }
    due
}

/// Makes a hidden pop-up window of `initial` logical px near `near` (device px; the real place is set by `show_at`). `on_close` is
/// what Alt+F4 does in it: the window is never destroyed by the user (a destroyed window is never opened again), only put away.
pub fn open_hidden<V: Render + 'static>(
    initial: (f32, f32),
    display: Option<DisplayId>,
    near: Rect,
    scale: f32,
    on_close: fn(&mut App),
    free: Free,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
    cx: &mut App,
) -> Option<WindowHandle<V>> {
    let (x, y, _, _) = super::plan::logical(near, scale);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(x), px(y)), size(px(initial.0), px(initial.1))))),
        display_id: display,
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
    match cx.open_window(opts, move |window, cx| cx.new(|cx| build(window, cx))) {
        Ok(h) => {
            let hwnd = h.update(cx, |_, window, cx| {
                window.on_window_should_close(cx, move |_, cx| {
                    cx.defer(on_close);
                    false
                });
                crate::look::window::hwnd_of(window)
            });
            if let Ok(hwnd) = hwnd
                && hwnd != 0
            {
                keep(hwnd, free, cx);
            }
            Some(h)
        }
        Err(e) => {
            log::error!("dock: cannot make a pop-up window: {e:#}");
            None
        }
    }
}

/// The primary monitor's scale, its work area and the dock's middle glass (device px): what a pop-up above an icon is placed from.
/// `None` before the dock has a layout.
pub fn anchor_basis(cx: &App) -> Option<(f32, Rect, Rect)> {
    let (scale, work) = super::host::monitor_work(cx)?;
    let glass = super::host::visible_glass_rect(super::host::Kind::Middle, cx)?;
    Some((scale, work, glass))
}

#[cfg(test)]
mod tests {
    use super::{FREE_AFTER, Kept, look};

    #[test]
    fn a_window_is_given_back_after_it_was_unseen_in_a_row_and_a_gone_one_is_forgotten() {
        let mut kept = vec![Kept { hwnd: 1, unseen: 0, free: |_, _| {} }, Kept { hwnd: 2, unseen: 0, free: |_, _| {} }];
        for _ in 1..FREE_AFTER {
            assert!(look(&mut kept, |_| true, |h| h == 2).is_empty());
        }
        let due: Vec<isize> = look(&mut kept, |_| true, |h| h == 2).into_iter().map(|d| d.0).collect();
        assert_eq!(due, [1], "the one in view stays");
        // seen again: the count starts over
        assert!(look(&mut kept, |_| true, |_| true).is_empty());
        assert!(look(&mut kept, |h| h == 2, |_| false).is_empty());
        assert_eq!(kept.len(), 1);
    }
}
