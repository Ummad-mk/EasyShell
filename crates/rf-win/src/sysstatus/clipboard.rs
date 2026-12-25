//! Event-driven Windows Clipboard History (`AddClipboardFormatListener` on a hidden `HWND_MESSAGE` window)
//! with strict zero-leak privacy guards: skips Password Managers (`Bitwarden`, `1Password`, `KeePass`, `LastPass`,
//! `ProtonPass`, etc.) and honours `ExcludeClipboardContentFromMonitorProcessing` / `CanIncludeInClipboardHistory = 0`.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows::core::{PWSTR, w};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, PROCESS_NAME_WIN32};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, GetWindowThreadProcessId, HWND_MESSAGE,
    MSG, RegisterClassW, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLIPBOARDUPDATE, WNDCLASSW,
};

const CF_UNICODETEXT: u32 = 13;
/// The longest text the history keeps. A longer one is left out whole, never cut.
const MAX_CLIP_LEN_BYTES: usize = 1024 * 1024;
const MAX_ITEMS: usize = 30;

const SENSITIVE_SOURCES: &[&str] = &[
    "bitwarden",
    "1password",
    "keepass",
    "keepassxc",
    "lastpass",
    "dashlane",
    "protonpass",
    "enpass",
    "roboform",
    "nordpass",
    "keeper",
    "credentialuibroker",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipEntry {
    pub id: u64,
    pub text: String,
    pub source_app: String,
    pub copied_unix_secs: u64,
    pub pinned: bool,
}

#[derive(Default)]
pub struct ClipStore {
    entries: VecDeque<ClipEntry>,
    next_id: u64,
}

impl ClipStore {
    pub fn push(&mut self, text: String, source_app: String, now_secs: u64) -> bool {
        let trimmed = text.trim();
        if trimmed.is_empty() || text.len() > MAX_CLIP_LEN_BYTES {
            return false;
        }
        if let Some(existing_idx) = self.entries.iter().position(|e| e.text == text) {
            let mut item = self.entries.remove(existing_idx).unwrap();
            item.copied_unix_secs = now_secs;
            if !source_app.is_empty() {
                item.source_app = source_app;
            }
            self.entries.push_front(item);
            return true;
        }
        self.next_id += 1;
        let id = self.next_id;
        self.entries.push_front(ClipEntry {
            id,
            text,
            source_app,
            copied_unix_secs: now_secs,
            pinned: false,
        });
        while self.entries.len() > MAX_ITEMS {
            if let Some(pos) = self.entries.iter().rposition(|e| !e.pinned) {
                self.entries.remove(pos);
            } else {
                self.entries.pop_back();
            }
        }
        true
    }

    pub fn toggle_pin(&mut self, id: u64) -> bool {
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.pinned = !e.pinned;
            true
        } else {
            false
        }
    }

    pub fn remove(&mut self, id: u64) -> bool {
        if let Some(pos) = self.entries.iter().position(|e| e.id == id) {
            self.entries.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn clear_unpinned(&mut self) {
        self.entries.retain(|e| e.pinned);
    }

    pub fn list(&self) -> Vec<ClipEntry> {
        self.entries.iter().cloned().collect()
    }
}

/// Returns `true` if `exe_name` belongs to a known password manager or Windows credential prompt that must never enter history.
pub fn is_sensitive_source(exe_name: &str) -> bool {
    let lower = exe_name.rsplit(['\\', '/']).next().unwrap_or(exe_name).to_ascii_lowercase();
    SENSITIVE_SOURCES.iter().any(|p| lower.contains(p))
}

static STORE: OnceLock<Mutex<ClipStore>> = OnceLock::new();
static STARTED: AtomicBool = AtomicBool::new(false);
/// Off: nothing that is copied is kept.
static RECORDING: AtomicBool = AtomicBool::new(true);
static IGNORE_SEQ: AtomicU32 = AtomicU32::new(0);
static LAST_SEQ: AtomicU64 = AtomicU64::new(0);
static EXCLUDE_FMT: AtomicU32 = AtomicU32::new(0);
static CAN_HISTORY_FMT: AtomicU32 = AtomicU32::new(0);

fn store() -> &'static Mutex<ClipStore> {
    STORE.get_or_init(|| Mutex::new(ClipStore::default()))
}

struct ClipboardGuard;
impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn clipboard_owner_app() -> String {
    unsafe {
        let owner = GetClipboardOwner();
        let hwnd = match owner {
            Ok(h) if !h.0.is_null() => h,
            _ => return String::new(),
        };
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return String::new();
        }
        let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc_h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(proc_h);
        if ok.is_ok() && len > 0 {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            return full.rsplit(['\\', '/']).next().unwrap_or("").to_string();
        }
        String::new()
    }
}

/// Opens the clipboard, waiting a moment while another program holds it (the program that just copied often still does).
fn open_clipboard() -> bool {
    for attempt in 0..10 {
        // SAFETY: closed again by the caller's `ClipboardGuard`
        if unsafe { OpenClipboard(None) }.is_ok() {
            return true;
        }
        if attempt < 9 {
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }
    false
}

unsafe fn read_clipboard_text_if_safe() -> Option<(String, String)> {
    let seq = unsafe { GetClipboardSequenceNumber() };
    let ignore = IGNORE_SEQ.swap(0, Ordering::Relaxed);
    if ignore != 0 && seq == ignore {
        return None;
    }
    if LAST_SEQ.swap(u64::from(seq), Ordering::Relaxed) == u64::from(seq) && seq != 0 {
        return None;
    }
    let excl = EXCLUDE_FMT.load(Ordering::Relaxed);
    let can_hist = CAN_HISTORY_FMT.load(Ordering::Relaxed);
    let source_app = clipboard_owner_app();
    if is_sensitive_source(&source_app) {
        return None;
    }
    if !open_clipboard() {
        return None;
    }
    let _guard = ClipboardGuard;
    if excl != 0 && unsafe { IsClipboardFormatAvailable(excl) }.is_ok() {
        return None;
    }
    if can_hist != 0 && unsafe { IsClipboardFormatAvailable(can_hist) }.is_ok()
        && let Ok(h) = unsafe { GetClipboardData(can_hist) }
    {
        let hglobal = windows::Win32::Foundation::HGLOBAL(h.0);
        let ptr = unsafe { GlobalLock(hglobal) };
        if !ptr.is_null() {
            let allowed = unsafe { *(ptr as *const u32) } != 0;
            let _ = unsafe { GlobalUnlock(hglobal) };
            if !allowed {
                return None;
            }
        }
    }
    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) }.is_err() {
        return None;
    }
    let h = unsafe { GetClipboardData(CF_UNICODETEXT) }.ok()?;
    let hglobal = windows::Win32::Foundation::HGLOBAL(h.0);
    let ptr = unsafe { GlobalLock(hglobal) } as *const u16;
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    unsafe {
        while len <= MAX_CLIP_LEN_BYTES && *ptr.add(len) != 0 {
            len += 1;
        }
    }
    if len > MAX_CLIP_LEN_BYTES {
        let _ = unsafe { GlobalUnlock(hglobal) };
        return None;
    }
    let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(ptr, len) });
    let _ = unsafe { GlobalUnlock(hglobal) };
    Some((text, source_app))
}

/// Starts the background clipboard listener idempotently. No-op after first start.
pub fn start() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    unsafe {
        EXCLUDE_FMT.store(RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")), Ordering::Relaxed);
        CAN_HISTORY_FMT.store(RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")), Ordering::Relaxed);
    }
    let _ = std::thread::Builder::new().name("clipboard-history".into()).spawn(|| {
        unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
            unsafe {
                if msg == WM_CLIPBOARDUPDATE && RECORDING.load(Ordering::Relaxed) && !crate::power_lifecycle::is_suspended()
                    && let Some((text, src)) = read_clipboard_text_if_safe()
                {
                    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                    if let Ok(mut g) = store().lock() {
                        g.push(text, src, now);
                    }
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let cls = w!("EasyShellClipListener");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                lpszClassName: cls,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
            let Ok(hwnd) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                cls,
                w!(""),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(hinst.into()),
                None,
            ) else {
                return;
            };
            let _ = AddClipboardFormatListener(hwnd);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    });
}

/// Keeps what is copied from now on, or (off) stops and forgets what was kept: there is no button to show it then.
pub fn set_recording(on: bool) {
    RECORDING.store(on, Ordering::Relaxed);
    if on {
        start();
    } else if let Some(Ok(mut g)) = STORE.get().map(Mutex::lock) {
        g.entries.clear();
    }
}

pub fn entries() -> Vec<ClipEntry> {
    start();
    store().lock().map(|g| g.list()).unwrap_or_default()
}

pub fn toggle_pin(id: u64) {
    if let Ok(mut g) = store().lock() {
        g.toggle_pin(id);
    }
}

pub fn remove_entry(id: u64) {
    if let Ok(mut g) = store().lock() {
        g.remove(id);
    }
}

pub fn clear_unpinned() {
    if let Ok(mut g) = store().lock() {
        g.clear_unpinned();
    }
}

pub fn copy_text_to_clipboard(text: &str) -> bool {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let byte_len = wide.len() * 2;
    unsafe {
        if !open_clipboard() {
            return false;
        }
        let _guard = ClipboardGuard;
        if EmptyClipboard().is_err() {
            return false;
        }
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) else {
            return false;
        };
        let dst = GlobalLock(hmem);
        if dst.is_null() {
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, dst as *mut u8, byte_len);
        let _ = GlobalUnlock(hmem);
        let res = SetClipboardData(CF_UNICODETEXT, Some(windows::Win32::Foundation::HANDLE(hmem.0 as *mut c_void)));
        IGNORE_SEQ.store(GetClipboardSequenceNumber(), Ordering::Relaxed);
        res.is_ok()
    }
}

pub fn copy_entry_id(id: u64) -> Option<String> {
    let text = store().lock().ok()?.list().into_iter().find(|e| e.id == id)?.text;
    copy_text_to_clipboard(&text).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::{ClipStore, is_sensitive_source};

    #[test]
    fn sensitive_password_managers_are_blocked() {
        assert!(is_sensitive_source("C:\\Program Files\\Bitwarden\\Bitwarden.exe"));
        assert!(is_sensitive_source("1Password.exe"));
        assert!(is_sensitive_source("KeePassXC.exe"));
        assert!(!is_sensitive_source("Code.exe"));
        assert!(!is_sensitive_source("notepad.exe"));
    }

    #[test]
    fn clip_store_dedupes_preserves_pins_and_bounds_history() {
        let mut s = ClipStore::default();
        assert!(!s.push("   ".into(), "notepad.exe".into(), 10));
        assert!(s.push("hello".into(), "notepad.exe".into(), 10));
        assert!(s.push("world".into(), "code.exe".into(), 11));
        assert!(s.push("hello".into(), "chrome.exe".into(), 12));
        assert_eq!(s.list().len(), 2);
        assert_eq!(s.list()[0].text, "hello");
        assert_eq!(s.list()[0].source_app, "chrome.exe");

        let pinned_id = s.list()[1].id;
        assert!(s.toggle_pin(pinned_id));
        s.clear_unpinned();
        assert_eq!(s.list().len(), 1);
        assert_eq!(s.list()[0].text, "world");
    }
}
