//! Event-driven Windows Clipboard History (`AddClipboardFormatListener` on a hidden `HWND_MESSAGE` window)
//! with strict zero-leak privacy guards: skips Password Managers (`Bitwarden`, `1Password`, `KeePass`, `LastPass`,
//! `ProtonPass`, etc.) and honours `ExcludeClipboardContentFromMonitorProcessing` / `CanIncludeInClipboardHistory = 0`.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ClipKind {
    Text,
    /// Metadata for a captured image entry (preview bytes stored separately or referenced by path).
    Image {
        width: u32,
        height: u32,
        bytes_len: usize,
        #[serde(default)]
        preview_path: Option<String>,
    },
}

impl Default for ClipKind {
    fn default() -> Self {
        Self::Text
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipPolicy {
    pub persist: bool,
    pub max_items: usize,
    pub max_age_days: u32,
    pub filter_secrets: bool,
    #[serde(default)]
    pub extra_excluded_apps: Vec<String>,
    /// Optional Win+V replacement preference (defaults to false so native Windows clipboard stays intact).
    #[serde(default)]
    pub win_v_replace: bool,
}

impl Default for ClipPolicy {
    fn default() -> Self {
        Self {
            persist: false,
            max_items: MAX_ITEMS,
            max_age_days: 30,
            filter_secrets: true,
            extra_excluded_apps: Vec::new(),
            win_v_replace: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipEntry {
    pub id: u64,
    pub text: String,
    pub source_app: String,
    pub copied_unix_secs: u64,
    pub pinned: bool,
    #[serde(default)]
    pub kind: ClipKind,
}

#[derive(Default, Serialize, Deserialize)]
pub struct ClipStore {
    entries: VecDeque<ClipEntry>,
    next_id: u64,
    #[serde(default)]
    policy: ClipPolicy,
}

impl ClipStore {
    pub fn with_policy(policy: ClipPolicy) -> Self {
        Self { entries: VecDeque::new(), next_id: 0, policy }
    }

    pub fn policy(&self) -> &ClipPolicy {
        &self.policy
    }

    pub fn set_policy(&mut self, policy: ClipPolicy) {
        self.policy = policy;
        self.enforce_limit();
    }

    fn enforce_limit(&mut self) {
        let limit = self.policy.max_items.max(1);
        while self.entries.len() > limit {
            if let Some(pos) = self.entries.iter().rposition(|e| !e.pinned) {
                self.entries.remove(pos);
            } else {
                self.entries.pop_back();
            }
        }
    }

    pub fn push(&mut self, text: String, source_app: String, now_secs: u64) -> bool {
        let trimmed = text.trim();
        if trimmed.is_empty() || text.len() > MAX_CLIP_LEN_BYTES {
            return false;
        }
        if is_excluded_source(&source_app, &self.policy.extra_excluded_apps) {
            return false;
        }
        if self.policy.filter_secrets && is_sensitive_text(&text) {
            return false;
        }
        if let Some(existing_idx) = self.entries.iter().position(|e| matches!(e.kind, ClipKind::Text) && e.text == text) {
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
            kind: ClipKind::Text,
        });
        self.enforce_limit();
        true
    }

    pub fn push_image(
        &mut self,
        label: String,
        width: u32,
        height: u32,
        bytes_len: usize,
        preview_path: Option<String>,
        source_app: String,
        now_secs: u64,
    ) -> bool {
        if width == 0 || height == 0 || is_excluded_source(&source_app, &self.policy.extra_excluded_apps) {
            return false;
        }
        self.next_id += 1;
        let id = self.next_id;
        let text = if label.trim().is_empty() {
            format!("Image {width}x{height}")
        } else {
            label
        };
        self.entries.push_front(ClipEntry {
            id,
            text,
            source_app,
            copied_unix_secs: now_secs,
            pinned: false,
            kind: ClipKind::Image { width, height, bytes_len, preview_path },
        });
        self.enforce_limit();
        true
    }

    /// Removes unpinned entries older than `max_age_days` (0 disables age-based expiry).
    pub fn prune_expired(&mut self, now_secs: u64) -> usize {
        if self.policy.max_age_days == 0 {
            return 0;
        }
        let max_age_secs = u64::from(self.policy.max_age_days) * 86_400;
        let before = self.entries.len();
        self.entries.retain(|e| e.pinned || now_secs.saturating_sub(e.copied_unix_secs) <= max_age_secs);
        before - self.entries.len()
    }

    /// Case-insensitive search across entries, pinned first.
    pub fn search(&self, query: &str, pins_only: bool) -> Vec<ClipEntry> {
        let q = query.trim().to_ascii_lowercase();
        let mut out: Vec<ClipEntry> = self
            .entries
            .iter()
            .filter(|e| (!pins_only || e.pinned) && (q.is_empty() || e.text.to_ascii_lowercase().contains(&q) || e.source_app.to_ascii_lowercase().contains(&q)))
            .cloned()
            .collect();
        out.sort_by_key(|e| !e.pinned);
        out
    }

    pub fn save_to_path(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, path)
    }

    pub fn load_from_path(path: &Path) -> std::io::Result<Self> {
        let bytes = std::fs::read(path)?;
        serde_json::from_slice(&bytes)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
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

/// Returns `true` if `exe_name` belongs to a known password manager, credential prompt, or user-excluded app.
pub fn is_excluded_source(exe_name: &str, extra_excluded: &[String]) -> bool {
    if is_sensitive_source(exe_name) {
        return true;
    }
    let lower = exe_name.rsplit(['\\', '/']).next().unwrap_or(exe_name).to_ascii_lowercase();
    !lower.is_empty() && extra_excluded.iter().any(|p| {
        let p = p.trim().to_ascii_lowercase();
        !p.is_empty() && lower.contains(&p)
    })
}

/// Heuristic filter for obvious secrets that should not persist in clipboard history.
pub fn is_sensitive_text(text: &str) -> bool {
    let t = text.trim();
    if t.contains("-----BEGIN ") && t.contains("PRIVATE KEY-----") {
        return true;
    }
    const PREFIXES: &[&str] = &["ghp_", "gho_", "github_pat_", "sk-", "AKIA", "xoxb-", "xoxp-"];
    if PREFIXES.iter().any(|p| t.starts_with(p) && t.len() >= 20 && !t.contains(' ')) {
        return true;
    }
    false
}

/// Default local path for persisted EasyClip history when persistence is enabled.
pub fn default_history_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("EasyShell").join("easyclip_history.json"))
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
    use super::{ClipKind, ClipPolicy, ClipStore, is_excluded_source, is_sensitive_source, is_sensitive_text};

    #[test]
    fn sensitive_password_managers_are_blocked() {
        assert!(is_sensitive_source("C:\\Program Files\\Bitwarden\\Bitwarden.exe"));
        assert!(is_sensitive_source("1Password.exe"));
        assert!(is_sensitive_source("KeePassXC.exe"));
        assert!(!is_sensitive_source("Code.exe"));
        assert!(!is_sensitive_source("notepad.exe"));
    }

    #[test]
    fn custom_excluded_apps_and_secrets_are_blocked() {
        let extra = vec!["myvault".to_string()];
        assert!(is_excluded_source("C:\\Apps\\MyVault.exe", &extra));
        assert!(!is_excluded_source("notepad.exe", &extra));
        assert!(is_sensitive_text("-----BEGIN RSA PRIVATE KEY-----\nMIIE..."));
        assert!(is_sensitive_text("ghp_1234567890abcdefghij1234567890"));
        assert!(!is_sensitive_text("hello world"));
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

    #[test]
    fn clip_store_prunes_expired_keeps_pinned_and_supports_images() {
        let mut s = ClipStore::with_policy(ClipPolicy {
            persist: true,
            max_items: 10,
            max_age_days: 7,
            filter_secrets: true,
            extra_excluded_apps: vec![],
            win_v_replace: false,
        });
        assert!(s.push("old unpinned".into(), "notepad.exe".into(), 1_000));
        assert!(s.push("old pinned".into(), "notepad.exe".into(), 1_000));
        let pinned_id = s.list()[0].id;
        assert!(s.toggle_pin(pinned_id));
        assert!(s.push_image("".into(), 1920, 1080, 4096, None, "snip.exe".into(), 10 * 86_400));

        let removed = s.prune_expired(10 * 86_400);
        assert_eq!(removed, 1);
        let items = s.list();
        assert_eq!(items.len(), 2);
        assert!(matches!(items[0].kind, ClipKind::Image { width: 1920, height: 1080, .. }));
        assert_eq!(s.search("pinned", true).len(), 1);
    }

    #[test]
    fn clip_store_persists_roundtrip_json() {
        let dir = std::env::temp_dir().join(format!("easyshell_clip_test_{}", std::process::id()));
        let path = dir.join("history.json");
        let mut s = ClipStore::default();
        assert!(s.push("persist me".into(), "code.exe".into(), 100));
        s.save_to_path(&path).unwrap();

        let loaded = ClipStore::load_from_path(&path).unwrap();
        assert_eq!(loaded.list().len(), 1);
        assert_eq!(loaded.list()[0].text, "persist me");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
