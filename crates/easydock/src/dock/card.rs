//! The one frame of the cards that open above the right island (PLAN.md 6.1): EasyClip, EasyPocket, EasyNote and the weather.
//! It places a card by the island on the monitor that was clicked, makes its window once, shows and hides it, and gives the
//! window back when it is unused (`popup_win`). It also gives them one opening movement and one pair of button colours. What is
//! inside a card, with its Esc, its X and its outside click, is the card's own.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::*;
use rf_win::dock::layout::{DockEdge, Rect};

use super::backdrop::IslandGlass;
use super::host::{self, Kind, MonId};
use super::popup_win;

pub trait Card: Render + Sized + 'static {
    /// Logical size.
    const SIZE: (f32, f32);
    /// It takes the keyboard when shown.
    const TYPES: bool;
    fn make(hwnd: isize, island: Rc<RefCell<IslandGlass>>, window: &mut Window, cx: &mut Context<Self>) -> Self;
    fn opened(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>);
    fn closed(&mut self, cx: &mut Context<Self>);
    /// Optional saved screen origin `(x, y)` in device pixels (clamped to the virtual desktop).
    fn saved_pos(_cx: &App) -> Option<(i32, i32)> {
        None
    }
}

struct Host<V> {
    handle: WindowHandle<V>,
    shown: bool,
    monitor: MonId,
    /// Openings so far: each one plays the movement anew.
    opens: usize,
}

/// A card's button, resting and under the pointer (PLAN.md 6.5: one set for all the cards).
pub fn buttons(dark: bool) -> (Hsla, Hsla) {
    let (rest, over) = if dark { (0xFFFFFF18, 0xFFFFFF2C) } else { (0x0000000E, 0x00000018) };
    (rgba(rest).into(), rgba(over).into())
}

/// The opening movement (6.1): critically damped Apple-design settle — the contents rise gently
/// and fade in once per opening. With animations off they appear instantaneously.
pub fn appear<V: Card>(content: impl Styled + IntoElement + 'static, cx: &App) -> AnyElement {
    if !crate::settings::animations() {
        return content.into_any_element();
    }
    let n = cx.try_global::<Host<V>>().map_or(0, |h| h.opens);
    let rise = Animation::new(Duration::from_millis(200)).with_easing(ease_out_quint());
    content
        .with_animation(("card-appear", n), rise, |el, t| {
            el.relative().top(px((1.0 - t) * 8.0)).opacity(0.25 + 0.75 * t)
        })
        .into_any_element()
}

impl<V: 'static> Global for Host<V> {}

pub fn shown<V: Card>(cx: &App) -> bool {
    cx.try_global::<Host<V>>().is_some_and(|h| h.shown)
}

pub fn shown_on<V: Card>(mon: MonId, cx: &App) -> bool {
    cx.try_global::<Host<V>>().is_some_and(|h| h.shown && h.monitor == mon)
}

pub fn handle<V: Card>(cx: &App) -> Option<WindowHandle<V>> {
    cx.try_global::<Host<V>>().map(|h| h.handle)
}

/// Where a card of `size` logical px stands: its right end on the island's, over it (under it for a bar at the top), inside the
/// work area.
fn place(island: Rect, work: Rect, scale: f32, edge: DockEdge, size: (f32, f32)) -> Rect {
    let w = (size.0 * scale).round() as i32;
    let h = (size.1 * scale).round() as i32;
    let gap = (8.0 * scale).round() as i32;
    let left = (island.right - w).clamp(work.left + gap, (work.right - gap - w).max(work.left));
    let top = match edge {
        DockEdge::Top => (island.bottom + gap).min((work.bottom - gap - h).max(work.top)),
        _ => (island.top - gap - h).clamp(work.top + gap, (work.bottom - gap - h).max(work.top)),
    };
    Rect::from_xywh(left, top, w.max(1), h.max(1))
}

pub fn toggle<V: Card>(mon: MonId, cx: &mut App) {
    if shown_on::<V>(mon, cx) {
        dismiss::<V>(cx);
        return;
    }
    dismiss::<V>(cx);
    let Some(near) = host::visible_glass_rect_on(mon, Kind::Right, cx) else { return };
    let Some((scale, work)) = host::work_on(mon, cx) else { return };
    let dark = host::is_dark(cx);
    let mut r = place(near, work, scale, host::dock_edge(cx), V::SIZE);
    if let Some((sx, sy)) = V::saved_pos(cx) {
        let displays = rf_win::dock::monitors::displays();
        let (mut min_l, mut min_t, mut max_r, mut max_b) = (work.left, work.top, work.right, work.bottom);
        for d in displays {
            min_l = min_l.min(d.info.work.left);
            min_t = min_t.min(d.info.work.top);
            max_r = max_r.max(d.info.work.right);
            max_b = max_b.max(d.info.work.bottom);
        }
        let w = r.width();
        let h = r.height();
        let cx_x = sx.clamp(min_l, (max_r - w).max(min_l));
        let cx_y = sy.clamp(min_t, (max_b - h).max(min_t));
        r = Rect::from_xywh(cx_x, cx_y, w, h);
    }
    if !cx.has_global::<Host<V>>() {
        let Some(island) = host::island_glass(Kind::Right, cx) else { return };
        let Some(handle) = popup_win::open_hidden(
            V::SIZE,
            cx.primary_display().map(|d| d.id()),
            r,
            scale,
            dismiss::<V>,
            free::<V>,
            move |window, cx| V::make(crate::look::window::hwnd_of(window), island, window, cx),
            cx,
        ) else {
            return;
        };
        cx.set_global(Host { handle, shown: false, monitor: mon, opens: 0 });
    }
    let handle = cx.global::<Host<V>>().handle;
    let _ = handle.update(cx, |v, window, cx| v.opened(dark, window, cx));
    let host = cx.global_mut::<Host<V>>();
    host.shown = true;
    host.monitor = mon;
    host.opens += 1;
    cx.refresh_windows();
    let hwnd = handle.update(cx, |_, window, _| crate::look::window::hwnd_of(window)).unwrap_or(0);
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            let _ = rf_win::dock::island::place(hwnd, r);
            rf_win::dock::island::set_visible(hwnd, true);
            // (without the keyboard a search box or a note takes no typing)
            if V::TYPES {
                rf_win::dock::launch::activate(hwnd);
            }
        });
    }
}

pub fn dismiss<V: Card>(cx: &mut App) {
    if !shown::<V>(cx) {
        return;
    }
    let handle = cx.global::<Host<V>>().handle;
    let _ = handle.update(cx, |v, _, cx| v.closed(cx));
    cx.global_mut::<Host<V>>().shown = false;
    cx.refresh_windows();
    let hwnd = handle.update(cx, |_, window, _| crate::look::window::hwnd_of(window)).unwrap_or(0);
    if hwnd != 0 {
        host::on_message_loop(cx, move || rf_win::dock::island::set_visible(hwnd, false));
    }
}

/// The card's window goes: the dock ends, or nobody has seen it for a while.
pub fn stop<V: Card>(cx: &mut App) {
    if cx.has_global::<Host<V>>() {
        let h = cx.remove_global::<Host<V>>();
        let _ = h.handle.update(cx, |_, window, _| window.remove_window());
    }
}

fn free<V: Card>(_: isize, cx: &mut App) {
    if !shown::<V>(cx) {
        stop::<V>(cx);
    }
}

pub fn window_ids<V: Card>(cx: &App) -> Vec<WindowId> {
    cx.try_global::<Host<V>>().map(|h| vec![h.handle.window_id()]).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{DockEdge, Rect, place};

    #[test]
    fn a_card_stands_by_the_islands_end_and_stays_on_its_screen() {
        let work = Rect { left: 1920, top: 0, right: 3840, bottom: 1040 };
        let island = Rect { left: 3500, top: 980, right: 3830, bottom: 1030 };
        let r = place(island, work, 1.5, DockEdge::Bottom, (300.0, 400.0));
        assert_eq!((r.right, r.bottom, r.width()), (3828, 968, 450));
        // a bar at the top: the card hangs under it
        let bar = Rect { left: 1920, top: 0, right: 3840, bottom: 40 };
        assert_eq!(place(bar, work, 1.0, DockEdge::Top, (300.0, 400.0)).top, 48);
    }
}
