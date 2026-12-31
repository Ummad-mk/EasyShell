//! Suppresses Windows 10/11's native `NativeHWNDHost` volume & brightness flyout
//! while EasyIsland renders system OSDs, restoring it cleanly when disabled or on exit.
//!
//! Windows draws those flyouts in a `NativeHWNDHost` window residing at undocumented
//! Z-band `18` (`GetWindowBand` in `user32.dll`). Because media/brightness keys are
//! handled directly by the OS shell, the cleanest way to avoid showing both the
//! Windows slider and EasyIsland is to keep compact band-18 `NativeHWNDHost` windows
//! transparent (`WS_EX_LAYERED` + `LWA_ALPHA = 0`) and hidden while replacement is on,
//! then restore their original style and alpha when turned off.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_HIDE, EVENT_OBJECT_SHOW, FindWindowExW, FindWindowW,
    GWL_EXSTYLE, GetClassNameW, GetMessageW, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, IsWindowVisible, LWA_ALPHA, MSG, OBJID_WINDOW, PostThreadMessageW,
    SW_HIDE, SetLayeredWindowAttributes, SetWindowLongW, ShowWindowAsync, WM_APP, WS_EX_LAYERED,
    WINEVENT_OUTOFCONTEXT,
};
use windows::core::{BOOL, HSTRING, s, w};

const OSD_CLASS: &str = "NativeHWNDHost";
/// Z-band reserved for Windows system OSD flyouts (volume, brightness, airplane mode).
const OSD_BAND: u32 = 18;
const MSG_LOOK: u32 = WM_APP + 1;

static THREAD_ID: AtomicU32 = AtomicU32::new(0);
static ENABLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static HOOK: Cell<Option<(HWINEVENTHOOK, u32)>> = const { Cell::new(None) };
}

/// Pure size check so only compact OSD flyouts (volume/brightness/status) are hidden,
/// never a large system dialog or shell surface.
pub fn is_compact_osd_dp(width_dp: f32, height_dp: f32) -> bool {
    width_dp > 20.0 && width_dp <= 420.0 && height_dp > 20.0 && height_dp <= 240.0
}

fn window_class(h: HWND) -> String {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(h, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn window_band(h: HWND) -> Option<u32> {
    type GetBandFn = unsafe extern "system" fn(HWND, *mut u32) -> BOOL;
    static FN: OnceLock<Option<GetBandFn>> = OnceLock::new();
    let get = FN.get_or_init(|| unsafe {
        let proc = GetProcAddress(GetModuleHandleW(w!("user32.dll")).ok()?, s!("GetWindowBand"))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, GetBandFn>(proc))
    });
    let mut band = 0u32;
    unsafe { get.as_ref()?(h, &mut band).as_bool().then_some(band) }
}

fn is_osd_host(h: HWND) -> bool {
    window_class(h) == OSD_CLASS && window_band(h) == Some(OSD_BAND)
}

fn all_osd_windows() -> Vec<HWND> {
    let class = HSTRING::from(OSD_CLASS);
    let mut out = Vec::new();
    let mut last = None;
    while let Ok(h) = unsafe { FindWindowExW(None, last, &class, None) } {
        if is_osd_host(h) {
            out.push(h);
        }
        last = Some(h);
    }
    out
}

fn is_compact_window(h: HWND) -> bool {
    let mut r = RECT::default();
    let dpi = unsafe {
        let _ = GetWindowRect(h, &mut r);
        GetDpiForWindow(h).max(96) as f32 / 96.0
    };
    let w_dp = (r.right - r.left) as f32 / dpi;
    let h_dp = (r.bottom - r.top) as f32 / dpi;
    // Before first layout a NativeHWNDHost can briefly report 0x0; hide it conservatively.
    if w_dp <= 1.0 && h_dp <= 1.0 {
        return true;
    }
    is_compact_osd_dp(w_dp, h_dp)
}

fn set_alpha(h: HWND, alpha: u8) {
    unsafe {
        let ex = GetWindowLongW(h, GWL_EXSTYLE);
        if (ex & WS_EX_LAYERED.0 as i32) == 0 {
            if alpha == 255 {
                return;
            }
            SetWindowLongW(h, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as i32);
        }
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), alpha, LWA_ALPHA);
    }
}

/// Restores all Windows native OSD host windows to normal visibility and opacity.
/// Safe to call anytime, including during shutdown or if Explorer restarted.
pub fn restore() {
    for h in all_osd_windows() {
        unsafe {
            let ex = GetWindowLongW(h, GWL_EXSTYLE);
            if (ex & WS_EX_LAYERED.0 as i32) != 0 {
                set_alpha(h, 255);
                SetWindowLongW(h, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as i32));
            }
        }
    }
}

fn wake() {
    let tid = THREAD_ID.load(Relaxed);
    if tid != 0 {
        let _ = unsafe { PostThreadMessageW(tid, MSG_LOOK, WPARAM(0), LPARAM(0)) };
    }
}

/// Enables or disables suppression of Windows' native Volume/Brightness OSD flyout.
/// Spawns a tiny idle hook thread on first enable.
pub fn set_enabled(on: bool) {
    if ENABLED.swap(on, Relaxed) == on {
        return;
    }
    if on && THREAD_ID.load(Relaxed) == 0 {
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = std::thread::Builder::new().name("easyspace-osd-hide".into()).spawn(move || {
            THREAD_ID.store(unsafe { GetCurrentThreadId() }, Relaxed);
            let _ = tx.send(());
            run_loop();
        });
        let _ = rx.recv();
    }
    wake();
}

/// Stops suppressing and restores Windows' native OSD flyout immediately.
pub fn stop() {
    ENABLED.store(false, Relaxed);
    wake();
    restore();
}

unsafe extern "system" fn win_event_proc(
    _: HWINEVENTHOOK,
    event: u32,
    h: HWND,
    obj_id: i32,
    child_id: i32,
    _: u32,
    _: u32,
) {
    if obj_id != OBJID_WINDOW.0 || child_id != 0 || !ENABLED.load(Relaxed) || !is_osd_host(h) {
        return;
    }
    if !is_compact_window(h) {
        set_alpha(h, 255);
        return;
    }
    set_alpha(h, 0);
    if event == EVENT_OBJECT_SHOW {
        let _ = unsafe { ShowWindowAsync(h, SW_HIDE) };
    }
}

fn sync_hook(on: bool) {
    unsafe {
        let mut pid = 0u32;
        if on && let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), None) {
            GetWindowThreadProcessId(tray, Some(&mut pid));
        }
        if HOOK.get().map_or(0, |h| h.1) == pid {
            return;
        }
        if let Some((old, _)) = HOOK.take() {
            let _ = UnhookWinEvent(old);
        }
        if pid != 0 {
            let h = SetWinEventHook(
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_HIDE,
                None,
                Some(win_event_proc),
                pid,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            HOOK.set(Some((h, pid)));
        }
    }
}

fn apply_state() {
    let on = ENABLED.load(Relaxed);
    sync_hook(on);
    if !on {
        restore();
        return;
    }
    for h in all_osd_windows() {
        if is_compact_window(h) {
            set_alpha(h, 0);
            if unsafe { IsWindowVisible(h).as_bool() } {
                let _ = unsafe { ShowWindowAsync(h, SW_HIDE) };
            }
        }
    }
}

fn run_loop() {
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        if msg.message == MSG_LOOK {
            apply_state();
        } else {
            unsafe { DispatchMessageW(&msg) };
        }
    }
    sync_hook(false);
    restore();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_osd_size_bounds_filter_dialogs() {
        // Windows 11 volume/brightness pill (~192x48 to 260x64 dp) and Win10 vertical bar (~64x144 dp).
        assert!(is_compact_osd_dp(210.0, 52.0));
        assert!(is_compact_osd_dp(64.0, 144.0));
        // Tiny empty/zero or large dialogs are rejected.
        assert!(!is_compact_osd_dp(0.0, 0.0));
        assert!(!is_compact_osd_dp(600.0, 400.0));
    }
}
