//! macOS-style Hot Corners watcher (`hot_corners.rs`): detects when the cursor enters one of
//! the four corners of a monitor (optionally holding Shift / Ctrl / Alt to prevent
//! accidental triggers) and runs the configured action after a short dwell delay.

use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::settings::{HotCornerAction, HotCornerModifier};

const CORNER_PX: i32 = 8;
const POLL_MS: u64 = 120;
const COOLDOWN: Duration = Duration::from_millis(1200);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WhichCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

struct HotCornersWatch {
    _task: Task<()>,
}

impl Global for HotCornersWatch {}

fn detect_corner(x: i32, y: i32, left: i32, top: i32, right: i32, bottom: i32) -> Option<WhichCorner> {
    let at_left = x <= left + CORNER_PX && x >= left - CORNER_PX;
    let at_right = x >= right - CORNER_PX && x <= right + CORNER_PX;
    let at_top = y <= top + CORNER_PX && y >= top - CORNER_PX;
    let at_bottom = y >= bottom - CORNER_PX && y <= bottom + CORNER_PX;
    if at_left && at_top {
        Some(WhichCorner::TopLeft)
    } else if at_right && at_top {
        Some(WhichCorner::TopRight)
    } else if at_left && at_bottom {
        Some(WhichCorner::BottomLeft)
    } else if at_right && at_bottom {
        Some(WhichCorner::BottomRight)
    } else {
        None
    }
}

#[cfg(windows)]
fn cursor_pos() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt).ok()? };
    Some((pt.x, pt.y))
}

#[cfg(windows)]
fn modifier_ok(m: HotCornerModifier) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
    let down = |vk: i32| unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 };
    match m {
        HotCornerModifier::None => true,
        HotCornerModifier::Shift => down(VK_SHIFT.0 as i32),
        HotCornerModifier::Ctrl => down(VK_CONTROL.0 as i32),
        HotCornerModifier::Alt => down(VK_MENU.0 as i32),
    }
}

#[cfg(windows)]
fn lock_screen() {
    unsafe {
        let _ = windows::Win32::System::Shutdown::LockWorkStation();
    }
}

#[cfg(windows)]
fn sleep_display() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, PostMessageW, SC_MONITORPOWER, WM_SYSCOMMAND};
    unsafe {
        let _ = PostMessageW(Some(HWND_BROADCAST), WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), LPARAM(2));
    }
}

fn run_action(action: HotCornerAction, cx: &mut App) {
    let mon = super::host::MonId::HOME;
    match action {
        HotCornerAction::None => {}
        HotCornerAction::ShowDesktop => crate::shell::keylayer::toggle_show_desktop(),
        HotCornerAction::EasySwitcher => {
            if cx.try_global::<crate::settings::Settings>().is_none_or(|s| s.mission_settings.win_tab_replace) {
                super::mission_panel::toggle_home(cx);
            } else {
                rf_win::dock::spaces::open_task_view();
            }
        }
        HotCornerAction::EasyStart => {
            super::host::bring_up(mon, cx);
            super::left::press_start(mon, cx);
        }
        HotCornerAction::EasySnip => super::snip::launch(cx),
        HotCornerAction::EasyPocket => super::drop_pocket::toggle(mon, cx),
        HotCornerAction::EasyNote => super::quick_note::toggle(mon, cx),
        HotCornerAction::EasyClip => super::clipboard::toggle(mon, cx),
        HotCornerAction::Notifications => {
            rf_win::dock::triggers::notification_center();
        }
        HotCornerAction::QuickSettings => {
            rf_win::dock::triggers::quick_settings();
        }
        HotCornerAction::TaskManager => super::panel_parts::open_uri("taskmgr.exe"),
        HotCornerAction::LockScreen => {
            #[cfg(windows)]
            lock_screen();
        }
        HotCornerAction::SleepDisplay => {
            #[cfg(windows)]
            sleep_display();
        }
    }
}

/// The switch being followed (see [`sync`]).
struct HotCornersFollow {
    _settings: Subscription,
}

impl Global for HotCornersFollow {}

/// Watches the corners while the feature is on. Off (as it is by default) there is no loop at all.
pub(super) fn start(cx: &mut App) {
    if !cx.has_global::<HotCornersFollow>() {
        let settings = cx.observe_global::<crate::settings::Settings>(sync);
        cx.set_global(HotCornersFollow { _settings: settings });
    }
    sync(cx);
}

/// Starts or ends the loop, as the switch says now.
fn sync(cx: &mut App) {
    let on = cx.try_global::<crate::settings::Settings>().is_some_and(|s| s.dock_hot_corners.enabled);
    if !on {
        if cx.has_global::<HotCornersWatch>() {
            drop(cx.remove_global::<HotCornersWatch>());
        }
        return;
    }
    if cx.has_global::<HotCornersWatch>() {
        return;
    }
    let task = cx.spawn(async move |cx| {
        let mut active: Option<(WhichCorner, Instant)> = None;
        let mut last_fire: Option<Instant> = None;
        loop {
            cx.background_executor().timer(Duration::from_millis(POLL_MS)).await;
            if rf_win::power_lifecycle::is_suspended() {
                rf_win::power_lifecycle::resumed().await;
                active = None;
                continue;
            }
            let cfg = cx.update(|cx| {
                cx.try_global::<crate::settings::Settings>().map(|s| s.dock_hot_corners)
            });
            let Some(cfg) = cfg.filter(|c| c.enabled) else {
                active = None;
                continue;
            };
            #[cfg(windows)]
            {
                let Some((x, y)) = cursor_pos() else { continue };
                // the real corners of the screen the pointer is on (not of the work area, which ends above a taskbar or the dock)
                let Some(screen) = rf_win::switcher::source::monitor_at_cursor().map(|m| m.rect) else { continue };
                let corner = detect_corner(x, y, screen.left, screen.top, screen.right, screen.bottom);
                let Some(c) = corner else {
                    active = None;
                    continue;
                };
                if !modifier_ok(cfg.modifier) {
                    active = None;
                    continue;
                }
                let action = match c {
                    WhichCorner::TopLeft => cfg.top_left,
                    WhichCorner::TopRight => cfg.top_right,
                    WhichCorner::BottomLeft => cfg.bottom_left,
                    WhichCorner::BottomRight => cfg.bottom_right,
                };
                if action == HotCornerAction::None {
                    active = None;
                    continue;
                }
                let now = Instant::now();
                if last_fire.is_some_and(|t| now.duration_since(t) < COOLDOWN) {
                    continue;
                }
                match active {
                    Some((prev, started)) if prev == c => {
                        if now.duration_since(started) >= Duration::from_millis(cfg.dwell_ms.into()) {
                            last_fire = Some(now);
                            active = None;
                            // a game or a video that fills the screen keeps its corners (asked only when about to act)
                            if !rf_win::dock::fullscreen::on_monitor(screen) {
                                cx.update(|cx| run_action(action, cx));
                            }
                        }
                    }
                    _ => {
                        active = Some((c, now));
                    }
                }
            }
        }
    });
    cx.set_global(HotCornersWatch { _task: task });
}

pub(super) fn stop(cx: &mut App) {
    if cx.has_global::<HotCornersFollow>() {
        drop(cx.remove_global::<HotCornersFollow>());
    }
    if cx.has_global::<HotCornersWatch>() {
        drop(cx.remove_global::<HotCornersWatch>());
    }
}

#[cfg(test)]
mod tests {
    use super::{WhichCorner, detect_corner};

    #[test]
    fn detects_all_four_corners_only_inside_threshold() {
        assert_eq!(detect_corner(2, 2, 0, 0, 1920, 1080), Some(WhichCorner::TopLeft));
        assert_eq!(detect_corner(1918, 3, 0, 0, 1920, 1080), Some(WhichCorner::TopRight));
        assert_eq!(detect_corner(1, 1079, 0, 0, 1920, 1080), Some(WhichCorner::BottomLeft));
        assert_eq!(detect_corner(1919, 1078, 0, 0, 1920, 1080), Some(WhichCorner::BottomRight));
        assert_eq!(detect_corner(500, 500, 0, 0, 1920, 1080), None);
        assert_eq!(detect_corner(500, 0, 0, 0, 1920, 1080), None);
    }
}
