//! Turning a GPUI window into a dock island and placing it. Everything takes the window's `HWND` as an `isize`, like the rest of
//! rf-win, and none of it needs a message loop of its own: call it from the UI thread after the window exists.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_EXCLUDED_FROM_PEEK, DWMWA_NCRENDERING_POLICY,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, GA_ROOT, GCL_STYLE, GWL_EXSTYLE, GWLP_WNDPROC, GW_HWNDPREV, GetAncestor, GetClassLongPtrW,
    GetCursorPos, GetShellWindow, GetWindow, GetWindowLongPtrW, HWND_BOTTOM, HWND_NOTOPMOST, HWND_TOPMOST, IsWindowVisible, MINMAXINFO,
    SW_HIDE, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSENDCHANGING, SWP_NOSIZE,
    SWP_NOZORDER, SET_WINDOW_POS_FLAGS, SetClassLongPtrW, SetWindowLongPtrW, SetWindowPos, ShowWindow, WINDOWPOS, WM_DPICHANGED, WM_GETMINMAXINFO,
    WM_MOUSEACTIVATE, WM_NCCALCSIZE, WM_NCDESTROY, WM_WINDOWPOSCHANGING, WNDPROC, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WindowFromPoint,
};

use super::layout::Rect;

/// `CS_DROPSHADOW`: the window class asks for a shadow around its windows.
const CS_DROPSHADOW: usize = 0x0002_0000;

fn hwnd_of(h: isize) -> HWND {
    HWND(h as *mut _)
}

/// The extended style an island has: a tool window (no taskbar button, not in Alt+Tab) that a click never activates.
pub const ISLAND_EX_ADD: u32 = WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0;

/// The extended style after the change: the island bits on, the "give me a taskbar button" bit off.
pub fn island_ex_style(ex: u32) -> u32 {
    (ex | ISLAND_EX_ADD) & !WS_EX_APPWINDOW.0
}

/// `MA_NOACTIVATE`: the reply to `WM_MOUSEACTIVATE` that keeps the click from activating the window but still delivers it.
const MA_NOACTIVATE: isize = 3;

/// The reply an island gives to a message itself, before its window's own procedure sees it. GPUI answers `WM_MOUSEACTIVATE` with
/// `MA_ACTIVATE` for every window, and an explicit reply like that is not something `WS_EX_NOACTIVATE` is known to override: the
/// island answers it first, so a click on it never takes the keyboard from the app the user was typing in.
pub fn island_reply(msg: u32) -> Option<isize> {
    (msg == WM_MOUSEACTIVATE).then_some(MA_NOACTIVATE)
}

/// The procedures the island windows had before [`make_island`] put its own in front: `(window, procedure)`.
static PREVIOUS: std::sync::Mutex<Vec<(isize, isize)>> = std::sync::Mutex::new(Vec::new());

fn previous_proc(hwnd: isize) -> Option<isize> {
    PREVIOUS.lock().unwrap_or_else(|p| p.into_inner()).iter().find(|(h, _)| *h == hwnd).map(|(_, p)| *p)
}

/// The island-styled windows whose frame was put away ([`make_popup`]): the client area of each is its whole window.
static FRAMELESS: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(Vec::new());
/// Interactive frameless popups (`make_frameless_popup`) that still keep normal mouse/keyboard activation.
static INTERACTIVE: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(Vec::new());

fn is_frameless(hwnd: isize) -> bool {
    FRAMELESS.lock().unwrap_or_else(|p| p.into_inner()).contains(&hwnd)
}

fn is_interactive(hwnd: isize) -> bool {
    INTERACTIVE.lock().unwrap_or_else(|p| p.into_inner()).contains(&hwnd)
}

/// The rectangle each dock window's CLIENT area was last placed at (device px, screen coordinates, `right` and `bottom` exclusive):
/// what the dock worked out, and what a window keeps when the display it is on changes its scale (see `island_proc`).
static PLACED: std::sync::Mutex<Vec<(isize, Rect)>> = std::sync::Mutex::new(Vec::new());

fn placed() -> std::sync::MutexGuard<'static, Vec<(isize, Rect)>> {
    PLACED.lock().unwrap_or_else(|p| p.into_inner())
}

/// Remembers `client` as where `hwnd`'s client area goes. Everything that places a dock window says so first ([`place`], and the
/// panels' `show_at`), so that a window that lands on a display with another scale keeps that rectangle instead of the one the system
/// suggests for the move.
pub fn remember(hwnd: isize, client: Rect) {
    let mut list = placed();
    match list.iter_mut().find(|(h, _)| *h == hwnd) {
        Some(slot) => slot.1 = client,
        None => list.push((hwnd, client)),
    }
}

/// Where the dock last placed `hwnd`'s client area, `None` for a window it never placed.
pub fn remembered(hwnd: isize) -> Option<Rect> {
    placed().iter().find(|(h, _)| *h == hwnd).map(|(_, r)| *r)
}

/// The window is going: a handle may be reused by another window later.
fn forget(hwnd: isize) {
    placed().retain(|(h, _)| *h != hwnd);
}

/// The reply of a window with no frame to "how big is your client area" (`WM_NCCALCSIZE`): 0 with the rectangle left as it came, which
/// is "all of the window". GPUI's own answer takes the system's resize frame off on three sides (8 px at 100 %).
pub fn frameless_reply(msg: u32, frameless: bool) -> Option<isize> {
    (frameless && msg == WM_NCCALCSIZE).then_some(0)
}

unsafe extern "system" fn island_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if !is_interactive(hwnd.0 as isize)
        && let Some(reply) = island_reply(msg)
    {
        return LRESULT(reply);
    }
    if msg == WM_GETMINMAXINFO && lp.0 != 0 {
        // Islands can shrink below Windows' default SM_CXMINTRACK / SM_CYMINTRACK (e.g. side islands at 50 % dock size are
        // shorter than the ~39 px system floor at 100 % DPI): without this, SetWindowPos clamps the window taller than its
        // glass and shifts centered contents downward into the bottom clip edge.
        // SAFETY: `WM_GETMINMAXINFO` delivers a valid mutable `MINMAXINFO` pointer in `lParam`.
        let info = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
        info.ptMinTrackSize.x = 1;
        info.ptMinTrackSize.y = 1;
        return LRESULT(0);
    }
    if msg == WM_WINDOWPOSCHANGING {
        if lp.0 != 0 && is_desktop_widget(hwnd.0 as isize) {
            let pos = unsafe { &mut *(lp.0 as *mut WINDOWPOS) };
            if (pos.flags & SWP_NOZORDER) == SWP_NOZORDER {
                // Keep z-order untouched when only moving/resizing.
            } else {
                match desktop_insert_after(hwnd) {
                    Some(after) => pos.hwndInsertAfter = after,
                    None => pos.flags |= SWP_NOZORDER,
                }
            }
        }
        // `DefWindowProcW` clamps windows that still carry `WS_CAPTION` to `SM_CYMIN` (~39 px at 100 % DPI) even when
        // `WM_GETMINMAXINFO` allows 1 x 1; handling `WM_WINDOWPOSCHANGING` keeps small islands at their exact planned height.
        return LRESULT(0);
    }
    if let Some(reply) = frameless_reply(msg, msg == WM_NCCALCSIZE && is_frameless(hwnd.0 as isize)) {
        return LRESULT(reply);
    }
    // an island is not minimized: its own menu's command is refused, and one that another program minimized comes back (`stayup.rs`)
    if crate::stayup::is_minimize_command(msg, wp.0) {
        return LRESULT(0);
    }
    if crate::stayup::was_minimized(msg, wp.0) {
        crate::stayup::bring_back(hwnd.0 as isize);
    }
    let Some(prev) = previous_proc(hwnd.0 as isize) else { return unsafe { DefWindowProcW(hwnd, msg, wp, lp) } };
    // the window is going: forget it (a handle may be reused by another window later)
    if msg == WM_NCDESTROY {
        PREVIOUS.lock().unwrap_or_else(|p| p.into_inner()).retain(|(h, _)| *h != hwnd.0 as isize);
        FRAMELESS.lock().unwrap_or_else(|p| p.into_inner()).retain(|h| *h != hwnd.0 as isize);
        INTERACTIVE.lock().unwrap_or_else(|p| p.into_inner()).retain(|h| *h != hwnd.0 as isize);
        DESKTOP_WIDGETS.lock().unwrap_or_else(|p| p.into_inner()).retain(|h| *h != hwnd.0 as isize);
        forget(hwnd.0 as isize);
        crate::stayup::forget(hwnd.0 as isize);
    }
    // A display that a window is moved onto may have another scale, and the rectangle Windows suggests for the move is the old one
    // scaled by the ratio of the two DPIs. That is not a rectangle the dock asked for: a calendar of 340 x 584 design px opened on a
    // 100 % display after the 125 % one came out 272 x 467 and cut off its last day column and its agenda (issue 1842). The window
    // keeps where the dock placed it, told again once the new scale is taken (so its size is read again in this display's pixels).
    if msg == WM_DPICHANGED {
        // SAFETY: `prev` is the procedure `SetWindowLongPtrW(GWLP_WNDPROC)` returned for this very window
        let told = unsafe { CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(prev), hwnd, msg, wp, lp) };
        if let Some(client) = remembered(hwnd.0 as isize) {
            // (`place` is for islands, which stay on top: a desktop widget put there would cover the programs' windows)
            if is_desktop_widget(hwnd.0 as isize) {
                place_desktop(hwnd.0 as isize, client);
            } else {
                place(hwnd.0 as isize, client);
            }
        }
        return told;
    }
    // SAFETY: `prev` is the procedure `SetWindowLongPtrW(GWLP_WNDPROC)` returned for this very window
    unsafe { CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(prev), hwnd, msg, wp, lp) }
}

/// Puts the island's own procedure in front of the window's (once per window). Must run on the thread that owns the window.
fn answer_mouse_activation(h: HWND) {
    let key = h.0 as isize;
    if previous_proc(key).is_some() {
        return;
    }
    let old = unsafe { SetWindowLongPtrW(h, GWLP_WNDPROC, island_proc as *const () as usize as isize) };
    if old == 0 {
        log::warn!("dock: the mouse activation of {key:#x} could not be answered");
        return;
    }
    PREVIOUS.lock().unwrap_or_else(|p| p.into_inner()).push((key, old));
}

fn configure_island(hwnd: isize, topmost: bool, frameless: bool) -> anyhow::Result<()> {
    configure_island_opts(hwnd, topmost, frameless, false)
}

fn configure_island_opts(hwnd: isize, topmost: bool, frameless: bool, allow_activate: bool) -> anyhow::Result<()> {
    let h = hwnd_of(hwnd);
    if !crate::window::exists(hwnd) {
        anyhow::bail!("{hwnd:#x} is not a window");
    }
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let new = if allow_activate {
            (ex & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0
        } else {
            island_ex_style(ex)
        };
        if new != ex {
            // Windows only takes a changed TOOLWINDOW / APPWINDOW into account for the taskbar when the window is hidden and shown again
            let was_visible = IsWindowVisible(h).as_bool();
            if was_visible {
                let _ = ShowWindow(h, SW_HIDE);
            }
            SetWindowLongPtrW(h, GWL_EXSTYLE, new as isize);
            let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            if was_visible {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
        }
        // the shadow: no drop-shadow class style, and no non-client rendering (DWM draws the frame shadow as part of it)
        let class_style = GetClassLongPtrW(h, GCL_STYLE);
        if class_style & CS_DROPSHADOW != 0 {
            SetClassLongPtrW(h, GCL_STYLE, (class_style & !CS_DROPSHADOW) as isize);
        }
        let set = |attr, value: u32| {
            if let Err(e) = DwmSetWindowAttribute(h, attr, &value as *const u32 as *const _, size_of::<u32>() as u32) {
                log::debug!("dock: DWM attribute {attr:?} not set on {hwnd:#x}: {e}");
            }
        };
        set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0 as u32);
        set(DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
        set(DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED.0 as u32);
        set(DWMWA_EXCLUDED_FROM_PEEK, 1);
        if allow_activate {
            let mut list = INTERACTIVE.lock().unwrap_or_else(|p| p.into_inner());
            if !list.contains(&hwnd) {
                list.push(hwnd);
            }
        }
        answer_mouse_activation(h);
        let mut flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        if frameless {
            if previous_proc(hwnd).is_none() {
                anyhow::bail!("{hwnd:#x} has no island procedure to answer for its frame");
            }
            {
                let mut list = FRAMELESS.lock().unwrap_or_else(|p| p.into_inner());
                if !list.contains(&hwnd) {
                    list.push(hwnd);
                }
            }
            flags |= SWP_FRAMECHANGED;
        }
        if !topmost {
            flags |= SWP_NOZORDER;
        }
        let _ = SetWindowPos(h, topmost.then_some(HWND_TOPMOST), 0, 0, 0, 0, flags);
    }
    Ok(())
}

/// Makes the window an island: always on top, never activated by a click, no taskbar button, not in Alt+Tab, no system corner
/// rounding, no border colour, no shadow, and left out of Aero Peek. Does not move or resize it, does not activate it, and can be
/// called again (it changes nothing the second time). Errors are for the window itself (not a window); the DWM attributes only exist
/// on newer Windows and are ignored where the system does not know them.
pub fn make_island(hwnd: isize) -> anyhow::Result<()> {
    configure_island(hwnd, true, false)
}

/// True iff the physical cursor currently lands directly on top of `hwnd` (no popup/menu/desktop covers it and the pointer is inside).
/// Used by bar hover watchdogs to prevent stuck highlights when `WS_EX_NOACTIVATE` windows miss `WM_MOUSELEAVE`.
pub fn is_cursor_over_hwnd(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_err() {
            return false;
        }
        let hit = WindowFromPoint(pt);
        !hit.0.is_null() && GetAncestor(hit, GA_ROOT).0 as isize == hwnd
    }
}

/// [`make_island`] for a POP-UP that belongs to an island and has the system's round corners (the hover preview, the tray's tip): the
/// window also loses its frame, so that its client area is the whole window.
///
/// WHY: an island's window keeps the system's invisible resize frame (8 px left, right and below at 100 %), and `make_island` switches
/// DWM's non-client rendering off. With that off DWM takes the WHOLE window for the frame, invisible part included (read from a running
/// dock: its "extended frame bounds" are the window's rectangle, where a panel that still has non-client rendering reports its client
/// area and one pixel). An island asks for no rounding and no shadow, so nothing of that is seen. A pop-up that asks for round corners
/// got them, and its shadow, around the outer rectangle: the picture the app draws stood square-cornered inside a see-through band
/// with a rounded shadow around the band (seen on a user's screen over a light map, 2026-11-13). With no frame there is one rectangle:
/// what the app draws, what the glass covers, what DWM rounds and shadows and what a DWM thumbnail's destination is measured from.
pub fn make_popup(hwnd: isize) -> anyhow::Result<()> {
    configure_island(hwnd, true, true)
}

/// Like [`make_popup`] (strips the invisible non-client resize frame, system borders, and `CS_DROPSHADOW`),
/// while preserving standard activation/focus behavior for interactive glass popups.
pub fn make_frameless_popup(hwnd: isize) -> anyhow::Result<()> {
    configure_island_opts(hwnd, true, true, true)
}

/// Moves and sizes the island so that its CLIENT AREA is `r` (device px, screen coordinates) and keeps it on top, without activating
/// it and without changing whether it is shown. Returns false when Windows refused.
///
/// The client area, not the window: the islands' windows keep the system's invisible resize frame (8 px left, right and below at
/// 100 %), and everything the dock works out (where the glass is, where a panel opens, the window's region) is in the area the app
/// draws in. Placed by the outer rectangle, the client area came out 16 px narrower and 8 px shorter than the layout's window: the
/// glass, laid out for the full size, lost its right end and its bottom edge (measured on a running dock: a 278 x 50 glass in a
/// 268 x 48 client area).
static DESKTOP_WIDGETS: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(Vec::new());

fn is_desktop_widget(hwnd: isize) -> bool {
    DESKTOP_WIDGETS.lock().unwrap_or_else(|p| p.into_inner()).contains(&hwnd)
}

/// The window a desktop widget goes behind: the one just above the desktop, else the bottom. `None` when `hwnd` is that window
/// already. WHY: a window told to go behind itself is not touched at all (Windows answers "ok" and leaves its place and size), so a
/// widget that sat directly above the desktop could no longer be moved or sized.
fn desktop_insert_after(hwnd: HWND) -> Option<HWND> {
    // SAFETY: reads of the shell window and its neighbour
    let after = unsafe {
        let shell = GetShellWindow();
        let prev = if shell.0.is_null() { None } else { GetWindow(shell, GW_HWNDPREV).ok() };
        match prev {
            Some(prev) if !prev.0.is_null() && prev != shell => {
                let topmost = GetWindowLongPtrW(prev, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
                if topmost { HWND_NOTOPMOST } else { prev }
            }
            _ => HWND_BOTTOM,
        }
    };
    (after != hwnd).then_some(after)
}

/// `SetWindowPos` of a desktop widget into the desktop layer, with `flags`.
///
/// # Safety
/// `h` is a window of this process.
unsafe fn put_on_desktop_layer(h: HWND, r: Option<Rect>, mut flags: SET_WINDOW_POS_FLAGS) -> bool {
    let after = desktop_insert_after(h);
    if after.is_none() {
        flags |= SWP_NOZORDER;
    }
    let (x, y, w, hgt) = r.map_or((0, 0, 0, 0), |r| (r.left, r.top, r.width().max(1), r.height().max(1)));
    // SAFETY: the caller's window
    unsafe { SetWindowPos(h, after, x, y, w, hgt, flags).is_ok() }
}

pub fn make_desktop_widget(hwnd: isize) -> anyhow::Result<()> {
    make_popup(hwnd)?;
    {
        let mut list = DESKTOP_WIDGETS.lock().unwrap_or_else(|p| p.into_inner());
        if !list.contains(&hwnd) {
            list.push(hwnd);
        }
    }
    unsafe {
        let h = hwnd_of(hwnd);
        let _ = SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
        put_on_desktop_layer(h, None, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
    Ok(())
}

/// Moves and sizes a desktop widget without altering its desktop-layer z-order or stealing focus.
pub fn place_desktop(hwnd: isize, r: Rect) -> bool {
    remember(hwnd, r);
    // SAFETY: an island or widget window of this process
    unsafe { put_on_desktop_layer(hwnd_of(hwnd), Some(r), SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING) }
}

/// Moves a desktop widget to `(left, top)` in screen pixels without querying or changing Z-order or size.
/// Used during interactive dragging so motion stays jitter-free at display refresh rate.
pub fn move_desktop(hwnd: isize, left: i32, top: i32) -> bool {
    if hwnd == 0 {
        return false;
    }
    if let Some(slot) = placed().iter_mut().find(|(h, _)| *h == hwnd) {
        let w = slot.1.width().max(1);
        let h = slot.1.height().max(1);
        slot.1 = Rect::from_xywh(left, top, w, h);
    }
    unsafe {
        SetWindowPos(
            hwnd_of(hwnd),
            None,
            left,
            top,
            0,
            0,
            SWP_NOZORDER | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING,
        )
        .is_ok()
    }
}

/// Re-anchors a desktop widget to the desktop layer (e.g. after Show Desktop / Win+D).
pub fn restack_desktop(hwnd: isize) {
    unsafe {
        put_on_desktop_layer(hwnd_of(hwnd), None, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
}

/// First-time reveal of a widget created hidden (`show: false`): attaches the desktop-layer framing, positions it
/// under normal windows, and shows it without activating or ever entering `HWND_TOPMOST`.
pub fn show_desktop(hwnd: isize, r: Rect) {
    let _ = make_desktop_widget(hwnd);
    place_desktop(hwnd, r);
    unsafe {
        let _ = ShowWindow(hwnd_of(hwnd), SW_SHOWNOACTIVATE);
    }
    place_desktop(hwnd, r);
}

pub fn place(hwnd: isize, r: Rect) -> bool {
    remember(hwnd, r);
    let o = super::panel::outer_for_client(r, super::panel::frame_insets(hwnd));
    unsafe { SetWindowPos(hwnd_of(hwnd), Some(HWND_TOPMOST), o.left, o.top, o.width().max(1), o.height().max(1), SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING).is_ok() }
}

/// Puts the island back above the other topmost windows (a full-screen application or another always-on-top window may have taken
/// the place) without moving it or activating it.
pub fn raise(hwnd: isize) {
    unsafe {
        let _ = SetWindowPos(hwnd_of(hwnd), Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Whether `above` is higher in the z order than `below` (among the top-level windows). A read-only look, no message is sent: what a
/// panel that covers an island asks before it puts the island back on top (the activation of a topmost window raises it over the other
/// topmost windows, the islands included). `false` when either window is gone.
pub fn is_above(above: isize, below: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GW_HWNDPREV, GetWindow, IsWindow};
    if above == 0 || below == 0 || above == below {
        return false;
    }
    unsafe {
        if !IsWindow(Some(hwnd_of(above))).as_bool() || !IsWindow(Some(hwnd_of(below))).as_bool() {
            return false;
        }
        // from `below` up to the top: `above` is among the windows in front of it. A bound on the walk, in case the list changes under us.
        let mut cur = hwnd_of(below);
        for _ in 0..4096 {
            match GetWindow(cur, GW_HWNDPREV) {
                Ok(prev) if !prev.0.is_null() => {
                    if prev == hwnd_of(above) {
                        return true;
                    }
                    cur = prev;
                }
                _ => return false,
            }
        }
    }
    false
}

/// Shows or hides the island without activating anything (a full-screen application is in front: hide; it left: show).
pub fn set_visible(hwnd: isize, visible: bool) {
    unsafe {
        let _ = ShowWindow(hwnd_of(hwnd), if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
    if visible {
        raise(hwnd);
    }
}

/// The window's rectangle now, device px (to see where an island really is).
pub fn rect(hwnd: isize) -> Option<Rect> {
    crate::window::rect(hwnd).map(|(r, _)| Rect::new(r[0], r[1], r[2], r[3]))
}

/// Configures `hwnd` as a frameless click-through overlay (`WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`)
/// without DWM non-client borders or corner outlines, and places it behind `behind_hwnd` via [`place_behind`].
pub fn make_clickthrough(hwnd: isize) -> windows::core::Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::{
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };
    if hwnd == 0 || configure_island(hwnd, false, true).is_err() {
        return Err(windows::core::Error::empty());
    }
    let h = hwnd_of(hwnd);
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let next = (ex | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) & !WS_EX_APPWINDOW.0;
        if next != ex {
            SetWindowLongPtrW(h, GWL_EXSTYLE, next as isize);
        }
        SetWindowPos(h, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED)
    }
}

/// Places a click-through overlay at `r` just behind `behind_hwnd` (`0` = `HWND_TOPMOST`).
pub fn place_behind(hwnd: isize, r: Rect, behind_hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSENDCHANGING, SetWindowPos};
    if hwnd == 0 {
        return false;
    }
    remember(hwnd, r);
    let after = if behind_hwnd != 0 { hwnd_of(behind_hwnd) } else { HWND_TOPMOST };
    unsafe {
        SetWindowPos(
            hwnd_of(hwnd),
            Some(after),
            r.left,
            r.top,
            r.width().max(1),
            r.height().max(1),
            SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING,
        )
        .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_style_adds_tool_window_and_no_activate_and_drops_app_window() {
        let ex = WS_EX_APPWINDOW.0 | 0x0000_0008 /* WS_EX_TOPMOST */ | 0x0020_0000 /* WS_EX_NOREDIRECTIONBITMAP */;
        let new = island_ex_style(ex);
        assert_ne!(new & WS_EX_TOOLWINDOW.0, 0);
        assert_ne!(new & WS_EX_NOACTIVATE.0, 0);
        assert_eq!(new & WS_EX_APPWINDOW.0, 0, "no taskbar button");
        assert_ne!(new & 0x0000_0008, 0, "unrelated bits stay");
        assert_ne!(new & 0x0020_0000, 0, "unrelated bits stay");
        assert_eq!(island_ex_style(new), new, "idempotent");
    }

    #[test]
    fn a_click_never_activates_an_island_and_nothing_else_is_answered_early() {
        assert_eq!(island_reply(WM_MOUSEACTIVATE), Some(3));
        assert_eq!(island_reply(0x0200 /* WM_MOUSEMOVE */), None);
        assert_eq!(island_reply(0x0201 /* WM_LBUTTONDOWN */), None);
        assert_eq!(island_reply(0), None);
    }

    #[test]
    fn only_a_frameless_window_answers_for_its_frame_and_only_that_message() {
        assert_eq!(frameless_reply(WM_NCCALCSIZE, true), Some(0), "all of the window is client area");
        assert_eq!(frameless_reply(WM_NCCALCSIZE, false), None, "an island keeps the frame its window gives it");
        assert_eq!(frameless_reply(WM_MOUSEACTIVATE, true), None);
        assert_eq!(frameless_reply(0x0005 /* WM_SIZE */, true), None);
        assert!(!is_frameless(0) && !is_frameless(0x1234));
        assert!(make_popup(0).is_err());
    }

    /// A REAL WINDOW, never shown: a pop-up with a title bar's style (what the toolkit makes) has a frame, and after `make_popup` its
    /// client area is its whole window, wherever it is moved and whatever size it is given, and DWM's frame is that rectangle too.
    #[test]
    fn a_popup_made_from_a_framed_window_has_no_frame_left() {
        use crate::dock::panel::{frame_insets, outer_for_client};
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_CAPTION, WS_CLIPCHILDREN};
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
        use windows::core::w;
        // The window is made as the dock's are, in a per-monitor-aware thread. The test program itself is not DPI aware, and DWM's
        // frame bounds are not virtualised for such a window: on a display at 150 % they came 1.5 times the rectangle, the rest
        // of the test's coordinates did not, and the last check failed on that PC (and only there).
        let before_dpi = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let h = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_CAPTION | WS_CLIPCHILDREN, 300, 200, 220, 174, None, None, None, None) }.expect("a hidden window");
        let key = h.0 as isize;
        let before = frame_insets(key);
        assert!(before.iter().any(|i| *i > 0), "a window with a title bar's style has a frame: {before:?}");
        make_popup(key).expect("the window exists");
        assert!(is_frameless(key));
        assert_eq!(frame_insets(key), [0; 4], "no frame left");
        // placed by its client area, as the pop-ups are: the window is that rectangle
        let want = Rect::from_xywh(640, 480, 204, 164);
        let o = outer_for_client(want, frame_insets(key));
        assert_eq!(o, want);
        unsafe { SetWindowPos(h, None, o.left, o.top, o.width(), o.height(), SWP_NOZORDER | SWP_NOACTIVATE) }.expect("moved");
        assert_eq!(frame_insets(key), [0; 4], "and none after a move and a new size");
        assert_eq!(rect(key), Some(want));
        assert_eq!(crate::dock::panel::client_origin_in_window(key), (0, 0), "a DWM picture's destination needs no shift");
        let mut f = RECT::default();
        if unsafe { DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut f as *mut RECT as *mut _, size_of::<RECT>() as u32) }.is_ok() {
            assert_eq!((f.left, f.top, f.right, f.bottom), (want.left, want.top, want.right, want.bottom), "what DWM rounds and shadows is the client area");
        }
        // a second call changes nothing; the window's going forgets it
        make_popup(key).expect("again");
        assert_eq!(frame_insets(key), [0; 4]);
        unsafe { DestroyWindow(h) }.expect("destroyed");
        assert!(!is_frameless(key), "forgotten with the window");
        unsafe { SetThreadDpiAwarenessContext(before_dpi) };
    }

    #[test]
    fn an_island_can_be_placed_smaller_than_windows_min_track_size() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_CAPTION, WS_CLIPCHILDREN};
        use windows::core::w;
        let h = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_CAPTION | WS_CLIPCHILDREN, 300, 200, 220, 60, None, None, None, None) }.expect("a hidden window");
        let key = h.0 as isize;
        make_popup(key).expect("the window exists");
        // Smaller than Windows' default SM_CXMINTRACK (~136 px) and SM_CYMINTRACK (~39 px) at 100 % DPI, matching a 50 % side island.
        let want = Rect::from_xywh(120, 480, 48, 28);
        assert!(place(key, want));
        assert_eq!(rect(key), Some(want), "window must not be clamped up to SM_CXMINTRACK / SM_CYMINTRACK");
        // A later SetWindowPos without SWP_NOSENDCHANGING (e.g. frame/z-order update) must not re-clamp height to SM_CYMIN.
        unsafe { SetWindowPos(h, None, want.left, want.top, want.width(), want.height(), SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED) }.expect("resized");
        assert_eq!(rect(key), Some(want), "WM_WINDOWPOSCHANGING must not re-clamp height to SM_CYMIN");
        unsafe { DestroyWindow(h) }.expect("destroyed");
    }

    /// A REAL WINDOW, never shown, whose toolkit procedure takes the rectangle Windows suggests when a window lands on a display at
    /// another scale (the old rectangle scaled by the ratio of the two DPIs, as the toolkit's own does): what the dock placed stays
    /// where it placed it, and the size the app draws in follows the new display's pixels. A calendar of 340 x 584 design px opened on a
    /// 100 % display after the 125 % one came out 272 x 467 and lost its last day column and its agenda (issue 1842).
    #[test]
    fn a_change_of_display_keeps_the_rectangle_the_dock_placed() {
        use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_WNDPROC, SendMessageW, SetWindowLongPtrW, WINDOW_EX_STYLE, WS_CAPTION, WS_CLIPCHILDREN,
        };
        use windows::core::w;

        /// What a window's own procedure does with `WM_DPICHANGED`: take the suggested rectangle.
        unsafe extern "system" fn takes_the_suggestion(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
            if msg == WM_DPICHANGED {
                let suggested = unsafe { *(lp.0 as *const RECT) };
                unsafe { SetWindowPos(hwnd, None, suggested.left, suggested.top, suggested.right - suggested.left, suggested.bottom - suggested.top, SWP_NOZORDER | SWP_NOACTIVATE) }
                    .expect("taken");
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }

        let h = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_CAPTION | WS_CLIPCHILDREN, 300, 200, 220, 174, None, None, None, None) }.expect("a hidden window");
        let key = h.0 as isize;
        let before = unsafe { SetWindowLongPtrW(h, GWLP_WNDPROC, takes_the_suggestion as *const () as isize) };
        assert_ne!(before, 0, "the window had a procedure of its own to ask");
        make_popup(key).expect("the window exists");
        // the calendar's size on a 100 % display, placed there from a 125 % one: the dock asked for 340 x 584 and got the window it placed
        let want = Rect::from_xywh(1200, 300, 340, 584);
        assert!(place(key, want));
        assert_eq!(rect(key), Some(want));
        // the same move again, this time with the system's suggestion for it in hand
        let mut suggested = RECT { left: 1200, top: 300, right: 1200 + 272, bottom: 300 + 467 };
        let dpi = 96 | 96 << 16;
        unsafe { SendMessageW(h, WM_DPICHANGED, Some(WPARAM(dpi)), Some(LPARAM(&mut suggested as *mut RECT as isize))) };
        assert_eq!(rect(key), Some(want), "the calendar keeps the rectangle its columns were laid out for");
        assert_eq!(remembered(key), Some(want));
        unsafe { DestroyWindow(h) }.expect("destroyed");
        assert_eq!(remembered(key), None, "forgotten with the window");
    }

    /// A widget lives under the programs' windows: a new screen scale must not put it on top of them.
    #[test]
    fn a_change_of_display_leaves_a_desktop_widget_off_the_top() {
        use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, GWL_EXSTYLE, GetWindowLongPtrW, SendMessageW, WINDOW_EX_STYLE, WS_CAPTION, WS_EX_TOPMOST};
        use windows::core::w;
        let h = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_CAPTION, 300, 200, 220, 174, None, None, None, None) }.expect("a hidden window");
        let key = h.0 as isize;
        make_desktop_widget(key).expect("the window exists");
        let want = Rect::from_xywh(120, 480, 164, 164);
        assert!(place_desktop(key, want));
        let mut suggested = RECT { left: 120, top: 480, right: 120 + 205, bottom: 480 + 205 };
        unsafe { SendMessageW(h, WM_DPICHANGED, Some(WPARAM(120 | 120 << 16)), Some(LPARAM(&mut suggested as *mut RECT as isize))) };
        assert_eq!(unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0, 0, "not on top of everything");
        assert_eq!(rect(key), Some(want));
        unsafe { DestroyWindow(h) }.expect("destroyed");
    }

    #[test]
    fn a_non_window_is_an_error_not_a_crash() {
        assert!(make_island(0).is_err());
        assert!(!place(0, Rect::from_xywh(0, 0, 10, 10)));
        assert!(rect(0).is_none());
        assert!(make_clickthrough(0).is_err());
        assert!(!place_behind(0, Rect::from_xywh(0, 0, 10, 10), 0));
    }

    #[test]
    fn clickthrough_overlay_lets_window_from_point_pass_through() {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
            WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE, WindowFromPoint,
        };
        use windows::core::w;
        // Layered + Transparent overlay (native UpdateLayeredWindow style) always passes WindowFromPoint through:
        let h_layered = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("STATIC"),
                w!(""),
                WS_POPUP | WS_VISIBLE,
                10,
                10,
                40,
                40,
                None,
                None,
                None,
                None,
            )
        }
        .expect("layered test window");
        let under_layered = unsafe { WindowFromPoint(POINT { x: 25, y: 25 }) };
        let passed_layered = under_layered != h_layered;
        unsafe { DestroyWindow(h_layered) }.ok();
        assert!(passed_layered, "WS_EX_LAYERED | WS_EX_TRANSPARENT must pass WindowFromPoint through");

        // Noreredirect + Transparent without WS_EX_LAYERED: let's observe Windows 11's actual kernel rule!
        let h_dcomp = unsafe {
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("STATIC"),
                w!(""),
                WS_POPUP | WS_VISIBLE,
                10,
                10,
                40,
                40,
                None,
                None,
                None,
                None,
            )
        }
        .expect("dcomp test window");
        let under_dcomp = unsafe { WindowFromPoint(POINT { x: 25, y: 25 }) };
        let passed_dcomp = under_dcomp != h_dcomp;
        unsafe { DestroyWindow(h_dcomp) }.ok();
        eprintln!("WindowFromPoint passed_layered={passed_layered} passed_dcomp={passed_dcomp}");
    }
}
