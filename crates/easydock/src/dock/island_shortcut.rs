use std::sync::{Arc, Mutex};

use futures::StreamExt as _;
use gpui_kit::*;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey, VK_F12,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_HOTKEY, WM_QUIT,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shortcut {
    #[default]
    Off,
    CtrlAltI,
    CtrlShiftF12,
}

struct Worker(Arc<Mutex<Option<u32>>>);

impl Drop for Worker {
    fn drop(&mut self) {
        let mut thread = self.0.lock().unwrap_or_else(|err| err.into_inner());
        if let Some(id) = thread.take().filter(|id| *id != 0) {
            let _ = unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
    }
}

struct Registered {
    shortcut: Shortcut,
    _task: Task<()>,
}

impl Global for Registered {}

pub(super) fn sync(cx: &mut App) {
    use crate::settings::Settings;
    let shortcut = cx.try_global::<Settings>()
        .filter(|settings| settings.dock_top_pill.menu_bar_mode)
        .map_or(Shortcut::Off, |settings| settings.dock_top_pill.island_shortcut);
    let shortcut = if std::env::args().any(|arg| arg == "--try") { Shortcut::Off } else { shortcut };
    if cx.try_global::<Registered>().is_some_and(|state| state.shortcut == shortcut) {
        return;
    }
    stop(cx);
    let (modifiers, key) = match shortcut {
        Shortcut::Off => return,
        Shortcut::CtrlAltI => (MOD_CONTROL | MOD_ALT, b'I' as u32),
        Shortcut::CtrlShiftF12 => (MOD_CONTROL | MOD_SHIFT, VK_F12.0.into()),
    };
    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    let lifecycle = Arc::new(Mutex::new(Some(0)));
    let worker = Worker(lifecycle.clone());
    let thread = std::thread::Builder::new().name("easyisland-shortcut".into()).spawn(move || {
        let mut message = MSG::default();
        {
            let mut thread = lifecycle.lock().unwrap_or_else(|err| err.into_inner());
            if thread.is_none() { return }
            unsafe {
                let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
                if let Err(err) = RegisterHotKey(None, 1, modifiers | MOD_NOREPEAT, key) {
                    log::warn!("EasyIsland shortcut could not be registered: {err}");
                    return;
                }
                *thread = Some(GetCurrentThreadId());
            }
        }
        unsafe {
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                if message.message == WM_HOTKEY && tx.unbounded_send(()).is_err() {
                    break;
                }
            }
            let _ = UnregisterHotKey(None, 1);
        }
        *lifecycle.lock().unwrap_or_else(|err| err.into_inner()) = None;
    });
    if let Err(err) = thread {
        log::warn!("EasyIsland shortcut worker could not be started: {err}");
        return;
    }
    let task = cx.spawn(async move |cx| {
        let _worker = worker;
        while rx.next().await.is_some() {
            cx.update(|cx| {
                if !super::host::is_fullscreen(cx) && !rf_win::power_lifecycle::is_suspended() {
                    super::easy_island::toggle(super::host::monitor_at_pointer(cx), cx);
                }
            });
        }
    });
    cx.set_global(Registered { shortcut, _task: task });
}

pub(super) fn stop(cx: &mut App) {
    if cx.has_global::<Registered>() {
        let _ = cx.remove_global::<Registered>();
    }
}
