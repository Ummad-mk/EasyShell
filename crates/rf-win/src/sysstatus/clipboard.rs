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
const CF_DIB: u32 = 8;
/// The longest text the history keeps. A longer one is left out whole, never cut.
const MAX_CLIP_LEN_BYTES: usize = 1024 * 1024;
/// The largest image/screenshot the history keeps (16 MiB).
const MAX_CLIP_IMAGE_BYTES: usize = 16 * 1024 * 1024;
const MAX_ITEMS: usize = 50;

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
        #[serde(default)]
        content_hash: Option<String>,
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
    /// Optional EasyConnect cross-device clipboard sync (false by default).
    #[serde(default)]
    pub easyconnect_sync: bool,
}

impl Default for ClipPolicy {
    fn default() -> Self {
        Self {
            persist: true,
            max_items: MAX_ITEMS,
            max_age_days: 30,
            filter_secrets: true,
            extra_excluded_apps: Vec::new(),
            win_v_replace: true,
            easyconnect_sync: false,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_event_id: Option<String>,
}

const MAX_SEEN_REMOTE_EVENTS: usize = 200;

#[derive(Default, Serialize, Deserialize)]
pub struct ClipStore {
    entries: VecDeque<ClipEntry>,
    next_id: u64,
    #[serde(default)]
    policy: ClipPolicy,
    #[serde(default)]
    seen_remote_events: VecDeque<String>,
}

impl ClipStore {
    pub fn with_policy(policy: ClipPolicy) -> Self {
        Self { entries: VecDeque::new(), next_id: 0, policy, seen_remote_events: VecDeque::new() }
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
            origin_device: None,
            remote_event_id: None,
        });
        self.enforce_limit();
        true
    }

    /// Inserts an incoming remote clipboard text entry without touching the live Windows clipboard.
    pub fn push_remote(
        &mut self,
        text: String,
        origin_name: String,
        event_id: String,
        expires_unix: u64,
        now_secs: u64,
    ) -> bool {
        if event_id.trim().is_empty() || text.trim().is_empty() || text.len() > MAX_CLIP_LEN_BYTES {
            return false;
        }
        if expires_unix != 0 && now_secs >= expires_unix {
            return false;
        }
        if self.policy.filter_secrets && is_sensitive_text(&text) {
            return false;
        }
        if self.seen_remote_events.iter().any(|e| e == &event_id)
            || self.entries.iter().any(|e| e.remote_event_id.as_deref() == Some(event_id.as_str()))
        {
            return false;
        }
        self.next_id += 1;
        let id = self.next_id;
        let device = if origin_name.trim().is_empty() { "Remote".to_string() } else { origin_name };
        self.entries.push_front(ClipEntry {
            id,
            text,
            source_app: device.clone(),
            copied_unix_secs: now_secs,
            pinned: false,
            kind: ClipKind::Text,
            origin_device: Some(device),
            remote_event_id: Some(event_id.clone()),
        });
        self.seen_remote_events.push_front(event_id);
        self.seen_remote_events.truncate(MAX_SEEN_REMOTE_EVENTS);
        self.enforce_limit();
        true
    }

    pub fn has_seen_remote_event(&self, event_id: &str) -> bool {
        self.seen_remote_events.iter().any(|e| e == event_id)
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
        self.push_image_with_hash(label, width, height, bytes_len, preview_path, None, source_app, now_secs)
    }

    pub fn push_image_with_hash(
        &mut self,
        label: String,
        width: u32,
        height: u32,
        bytes_len: usize,
        preview_path: Option<String>,
        content_hash: Option<String>,
        source_app: String,
        now_secs: u64,
    ) -> bool {
        if width == 0 || height == 0 || is_excluded_source(&source_app, &self.policy.extra_excluded_apps) {
            return false;
        }
        // Deduplicate identical screenshots (by SHA-256 hash, or same dimensions+size within 5s for legacy entries).
        if let Some(existing_idx) = self.entries.iter().position(|e| match &e.kind {
            ClipKind::Image { width: w, height: h, bytes_len: b, content_hash: eh, .. } => {
                if let (Some(new_h), Some(old_h)) = (&content_hash, eh) {
                    new_h == old_h
                } else {
                    *w == width && *h == height && *b == bytes_len && now_secs.saturating_sub(e.copied_unix_secs) <= 5
                }
            }
            ClipKind::Text => false,
        }) {
            let mut item = self.entries.remove(existing_idx).unwrap();
            item.copied_unix_secs = now_secs;
            if !source_app.is_empty() {
                item.source_app = source_app;
            }
            self.entries.push_front(item);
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
            kind: ClipKind::Image { width, height, bytes_len, preview_path, content_hash },
            origin_device: None,
            remote_event_id: None,
        });
        self.enforce_limit();
        true
    }

    pub fn touch_image_hash(&mut self, hash: &str, source_app: &str, now_secs: u64) -> bool {
        if let Some(existing_idx) = self.entries.iter().position(|e| {
            matches!(&e.kind, ClipKind::Image { content_hash: Some(h), .. } if h == hash)
        }) {
            let mut item = self.entries.remove(existing_idx).unwrap();
            item.copied_unix_secs = now_secs;
            if !source_app.is_empty() {
                item.source_app = source_app.to_string();
            }
            self.entries.push_front(item);
            true
        } else {
            false
        }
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
        let sealed = crate::vault::protect(&json);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, sealed)?;
        std::fs::rename(&tmp, path)
    }

    pub fn load_from_path(path: &Path) -> std::io::Result<Self> {
        let raw = std::fs::read(path)?;
        let bytes = crate::vault::unprotect(&raw)?;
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

/// Default directory for persisted EasyClip screenshot/image previews.
pub fn default_images_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("EasyShell").join("easyclip_images"))
}

fn save_if_enabled(store: &ClipStore) {
    if store.policy.persist
        && let Some(path) = default_history_path()
        && let Err(e) = store.save_to_path(&path)
    {
        log::warn!("easyclip: could not save history to {}: {e}", path.display());
    }
}

fn remove_image_file(entry: &ClipEntry) {
    if let ClipKind::Image { preview_path: Some(p), .. } = &entry.kind {
        let _ = std::fs::remove_file(p);
    }
}

/// Wraps raw Windows `CF_DIB` bytes into a BMP file byte buffer so `image` can decode it.
fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let header_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]);
    if header_size < 40 || (header_size as usize) > dib.len() {
        return None;
    }
    let bpp = u16::from_le_bytes([dib[14], dib[15]]);
    let compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
    let clr_used = u32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]);
    let palette_entries = if clr_used > 0 {
        clr_used
    } else if bpp <= 8 {
        1u32 << bpp
    } else {
        0
    };
    let mask_bytes = if header_size == 40 && (compression == 3 || compression == 6) {
        if compression == 6 { 16usize } else { 12usize }
    } else {
        0
    };
    let pixel_offset = 14usize + header_size as usize + mask_bytes + (palette_entries as usize * 4);
    if pixel_offset > dib.len() + 14 {
        return None;
    }
    let file_size = 14usize + dib.len();
    let mut bmp = Vec::with_capacity(file_size);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(file_size as u32).to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&(pixel_offset as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

/// Encodes an image back to a 32-bit bottom-up `CF_DIB` buffer for pasting onto the Windows clipboard.
fn png_bytes_to_dib(png_bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(png_bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let pixel_bytes = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    let mut dib = Vec::with_capacity(40 + pixel_bytes);
    dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
    dib.extend_from_slice(&(w as i32).to_le_bytes()); // biWidth
    dib.extend_from_slice(&(h as i32).to_le_bytes()); // biHeight (positive = bottom-up)
    dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    dib.extend_from_slice(&0u32.to_le_bytes()); // biCompression (BI_RGB)
    dib.extend_from_slice(&(pixel_bytes as u32).to_le_bytes()); // biSizeImage
    dib.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
    dib.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
    dib.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
    dib.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant
    for y in (0..h).rev() {
        for x in 0..w {
            let p = img.get_pixel(x, y);
            dib.push(p[2]); // B
            dib.push(p[1]); // G
            dib.push(p[0]); // R
            dib.push(p[3]); // A
        }
    }
    Some(dib)
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn save_clipboard_image_png(png_bytes: &[u8], _now_secs: u64) -> Option<(u32, u32, usize, PathBuf, String)> {
    if png_bytes.is_empty() || png_bytes.len() > MAX_CLIP_IMAGE_BYTES {
        return None;
    }
    let hash = sha256_hex(png_bytes);
    let img = image::load_from_memory(png_bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return None;
    }
    let dir = default_images_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("clip_{}.png", &hash[..16]));
    if !path.is_file() {
        std::fs::write(&path, png_bytes).ok()?;
    }
    Some((w, h, png_bytes.len(), path, hash))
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
static SUPPRESS_UNTIL_MS: AtomicU64 = AtomicU64::new(0);
static EXCLUDE_FMT: AtomicU32 = AtomicU32::new(0);
static CAN_HISTORY_FMT: AtomicU32 = AtomicU32::new(0);
static PNG_FMT: AtomicU32 = AtomicU32::new(0);

static IMAGE_LISTENERS: OnceLock<Mutex<Vec<(u64, std::sync::Arc<dyn Fn(ImageAlertMeta) + Send + Sync>)>>> = OnceLock::new();
static NEXT_IMAGE_WATCH_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageAlertMeta {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub preview_path: Option<String>,
    pub source: String,
}

pub struct ImageWatch {
    id: u64,
}

impl Drop for ImageWatch {
    fn drop(&mut self) {
        if let Some(m) = IMAGE_LISTENERS.get()
            && let Ok(mut list) = m.lock()
        {
            list.retain(|(id, _)| *id != self.id);
        }
    }
}

/// Subscribes to newly captured non-duplicate clipboard images without cloning clipboard history.
pub fn subscribe_images(cb: impl Fn(ImageAlertMeta) + Send + Sync + 'static) -> ImageWatch {
    start();
    let id = NEXT_IMAGE_WATCH_ID.fetch_add(1, Ordering::Relaxed);
    let list = IMAGE_LISTENERS.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut g) = list.lock() {
        g.push((id, std::sync::Arc::new(cb)));
    }
    ImageWatch { id }
}

fn notify_image_listeners(meta: ImageAlertMeta) {
    let Some(m) = IMAGE_LISTENERS.get() else { return };
    let cbs: Vec<std::sync::Arc<dyn Fn(ImageAlertMeta) + Send + Sync>> = m
        .lock()
        .map(|g| g.iter().map(|(_, cb)| cb.clone()).collect())
        .unwrap_or_default();
    for cb in cbs {
        cb(meta.clone());
    }
}

fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn store() -> &'static Mutex<ClipStore> {
    STORE.get_or_init(|| {
        let loaded = default_history_path()
            .and_then(|p| ClipStore::load_from_path(&p).ok())
            .unwrap_or_default();
        Mutex::new(loaded)
    })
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

enum ClipPayload {
    Text(String),
    Png(Vec<u8>),
}

unsafe fn read_clipboard_bytes(fmt: u32, max_len: usize) -> Option<Vec<u8>> {
    if unsafe { IsClipboardFormatAvailable(fmt) }.is_err() {
        return None;
    }
    let h = unsafe { GetClipboardData(fmt) }.ok()?;
    let hglobal = windows::Win32::Foundation::HGLOBAL(h.0);
    let size = unsafe { windows::Win32::System::Memory::GlobalSize(hglobal) };
    if size == 0 || size > max_len {
        return None;
    }
    let ptr = unsafe { GlobalLock(hglobal) } as *const u8;
    if ptr.is_null() {
        return None;
    }
    let out = unsafe { std::slice::from_raw_parts(ptr, size) }.to_vec();
    let _ = unsafe { GlobalUnlock(hglobal) };
    Some(out)
}

unsafe fn read_clipboard_if_safe() -> Option<(ClipPayload, String)> {
    let seq = unsafe { GetClipboardSequenceNumber() };
    if now_millis() < SUPPRESS_UNTIL_MS.load(Ordering::Relaxed) {
        LAST_SEQ.store(u64::from(seq), Ordering::Relaxed);
        return None;
    }
    let ignore = IGNORE_SEQ.swap(0, Ordering::Relaxed);
    if ignore != 0 && seq == ignore {
        return None;
    }
    if LAST_SEQ.swap(u64::from(seq), Ordering::Relaxed) == u64::from(seq) && seq != 0 {
        return None;
    }
    let excl = EXCLUDE_FMT.load(Ordering::Relaxed);
    let can_hist = CAN_HISTORY_FMT.load(Ordering::Relaxed);
    let png_fmt = PNG_FMT.load(Ordering::Relaxed);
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
    // 1. Prefer raw PNG clipboard format (Snipping Tool, EasySnip, ShareX, browsers).
    if png_fmt != 0
        && let Some(bytes) = unsafe { read_clipboard_bytes(png_fmt, MAX_CLIP_IMAGE_BYTES) }
    {
        return Some((ClipPayload::Png(bytes), source_app));
    }
    // 2. Fall back to plain Unicode text.
    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) }.is_ok()
        && let Ok(h) = unsafe { GetClipboardData(CF_UNICODETEXT) }
    {
        let hglobal = windows::Win32::Foundation::HGLOBAL(h.0);
        let ptr = unsafe { GlobalLock(hglobal) } as *const u16;
        if !ptr.is_null() {
            let mut len = 0usize;
            unsafe {
                while len <= MAX_CLIP_LEN_BYTES && *ptr.add(len) != 0 {
                    len += 1;
                }
            }
            if len <= MAX_CLIP_LEN_BYTES {
                let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(ptr, len) });
                let _ = unsafe { GlobalUnlock(hglobal) };
                return Some((ClipPayload::Text(text), source_app));
            }
            let _ = unsafe { GlobalUnlock(hglobal) };
        }
    }
    // 3. Fall back to CF_DIB (classic Windows screenshots / Paint / PrintScreen).
    if let Some(dib) = unsafe { read_clipboard_bytes(CF_DIB, MAX_CLIP_IMAGE_BYTES) }
        && let Some(bmp) = dib_to_bmp(&dib)
        && let Ok(img) = image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp)
    {
        let mut png = Vec::new();
        let mut cursor = std::io::Cursor::new(&mut png);
        if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() && png.len() <= MAX_CLIP_IMAGE_BYTES {
            return Some((ClipPayload::Png(png), source_app));
        }
    }
    None
}

/// Starts the background clipboard listener idempotently. No-op after first start.
pub fn start() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    unsafe {
        EXCLUDE_FMT.store(RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")), Ordering::Relaxed);
        CAN_HISTORY_FMT.store(RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")), Ordering::Relaxed);
        PNG_FMT.store(RegisterClipboardFormatW(w!("PNG")), Ordering::Relaxed);
    }
    let _ = std::thread::Builder::new().name("clipboard-history".into()).spawn(|| {
        unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
            unsafe {
                if msg == WM_CLIPBOARDUPDATE && RECORDING.load(Ordering::Relaxed) && !crate::power_lifecycle::is_suspended()
                    && let Some((payload, src)) = read_clipboard_if_safe()
                {
                    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                    match payload {
                        ClipPayload::Text(text) => {
                            if let Ok(mut g) = store().lock()
                                && g.push(text, src, now)
                            {
                                g.prune_expired(now);
                                save_if_enabled(&g);
                            }
                        }
                        ClipPayload::Png(bytes) => {
                            if !is_sensitive_source(&src) {
                                let hash = sha256_hex(&bytes);
                                let already_saved = store()
                                    .lock()
                                    .is_ok_and(|mut g| {
                                        if g.touch_image_hash(&hash, &src, now) {
                                            save_if_enabled(&g);
                                            true
                                        } else {
                                            false
                                        }
                                    });
                                if !already_saved
                                    && let Some((w, h, len, path, hash)) = save_clipboard_image_png(&bytes, now)
                                {
                                    let preview_str = path.to_string_lossy().into_owned();
                                    let pushed_id = if let Ok(mut g) = store().lock() {
                                        let label = format!("Screenshot {w}×{h}");
                                        if g.push_image_with_hash(label, w, h, len, Some(preview_str.clone()), Some(hash), src.clone(), now) {
                                            let id = g.entries.front().map_or(0, |e| e.id);
                                            g.prune_expired(now);
                                            save_if_enabled(&g);
                                            Some(id)
                                        } else {
                                            None
                                        }
                                    } else {
                                        None
                                    };
                                    if let Some(id) = pushed_id {
                                        notify_image_listeners(ImageAlertMeta {
                                            id,
                                            width: w,
                                            height: h,
                                            preview_path: Some(preview_str),
                                            source: src,
                                        });
                                    }
                                }
                            }
                        }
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

/// Keeps what is copied from now on. Disabling recording pauses capture without deleting saved history.
pub fn set_recording(on: bool) {
    RECORDING.store(on, Ordering::Relaxed);
    if on {
        start();
    }
}

pub fn entries() -> Vec<ClipEntry> {
    start();
    store().lock().map(|g| g.list()).unwrap_or_default()
}

pub fn toggle_pin(id: u64) {
    if let Ok(mut g) = store().lock()
        && g.toggle_pin(id)
    {
        save_if_enabled(&g);
    }
}

pub fn remove_entry(id: u64) {
    if let Ok(mut g) = store().lock() {
        if let Some(entry) = g.entries.iter().find(|e| e.id == id).cloned() {
            remove_image_file(&entry);
        }
        if g.remove(id) {
            save_if_enabled(&g);
        }
    }
}

pub fn clear_unpinned() {
    if let Ok(mut g) = store().lock() {
        let removed: Vec<ClipEntry> = g.entries.iter().filter(|e| !e.pinned).cloned().collect();
        g.clear_unpinned();
        for entry in removed {
            remove_image_file(&entry);
        }
        save_if_enabled(&g);
    }
}

pub fn copy_image_png_to_clipboard(png_bytes: &[u8]) -> bool {
    let png_fmt = {
        let f = PNG_FMT.load(Ordering::Relaxed);
        if f != 0 {
            f
        } else {
            let reg = unsafe { RegisterClipboardFormatW(w!("PNG")) };
            PNG_FMT.store(reg, Ordering::Relaxed);
            reg
        }
    };
    let dib = png_bytes_to_dib(png_bytes);
    unsafe {
        if !open_clipboard() {
            return false;
        }
        let ok = {
            let _guard = ClipboardGuard;
            if EmptyClipboard().is_err() {
                return false;
            }
            let mut ok = false;
            if png_fmt != 0
                && let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, png_bytes.len())
            {
                let dst = GlobalLock(hmem);
                if !dst.is_null() {
                    std::ptr::copy_nonoverlapping(png_bytes.as_ptr(), dst as *mut u8, png_bytes.len());
                    let _ = GlobalUnlock(hmem);
                    ok |= SetClipboardData(png_fmt, Some(windows::Win32::Foundation::HANDLE(hmem.0 as *mut c_void))).is_ok();
                }
            }
            if let Some(dib) = dib
                && let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, dib.len())
            {
                let dst = GlobalLock(hmem);
                if !dst.is_null() {
                    std::ptr::copy_nonoverlapping(dib.as_ptr(), dst as *mut u8, dib.len());
                    let _ = GlobalUnlock(hmem);
                    ok |= SetClipboardData(CF_DIB, Some(windows::Win32::Foundation::HANDLE(hmem.0 as *mut c_void))).is_ok();
                }
            }
            ok
        };
        let seq = GetClipboardSequenceNumber();
        IGNORE_SEQ.store(seq, Ordering::Relaxed);
        LAST_SEQ.store(u64::from(seq), Ordering::Relaxed);
        SUPPRESS_UNTIL_MS.store(now_millis().saturating_add(450), Ordering::Relaxed);
        ok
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
        let ok = {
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
            SetClipboardData(CF_UNICODETEXT, Some(windows::Win32::Foundation::HANDLE(hmem.0 as *mut c_void))).is_ok()
        };
        let seq = GetClipboardSequenceNumber();
        IGNORE_SEQ.store(seq, Ordering::Relaxed);
        LAST_SEQ.store(u64::from(seq), Ordering::Relaxed);
        SUPPRESS_UNTIL_MS.store(now_millis().saturating_add(450), Ordering::Relaxed);
        ok
    }
}

pub fn copy_entry_id(id: u64) -> Option<String> {
    let entry = store().lock().ok()?.list().into_iter().find(|e| e.id == id)?;
    if let Some(ref ev_id) = entry.remote_event_id
        && let Ok(mut g) = store().lock()
        && !g.seen_remote_events.iter().any(|s| s == ev_id)
    {
        g.seen_remote_events.push_front(ev_id.clone());
        g.seen_remote_events.truncate(MAX_SEEN_REMOTE_EVENTS);
    }
    match &entry.kind {
        ClipKind::Text => copy_text_to_clipboard(&entry.text).then_some(entry.text),
        ClipKind::Image { preview_path: Some(p), .. } => {
            let bytes = std::fs::read(p).ok()?;
            copy_image_png_to_clipboard(&bytes).then_some(entry.text)
        }
        ClipKind::Image { preview_path: None, .. } => None,
    }
}

/// Merges incoming remote clipboard items from EasyConnect without touching the live Windows clipboard.
pub fn merge_remote_entries(items: &[crate::easyconnect_ipc::IncomingClipboardItem]) -> usize {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut added = 0usize;
    if let Ok(mut g) = store().lock() {
        for item in items {
            let origin = item
                .origin_name
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| item.origin_device.clone());
            if g.push_remote(item.text.clone(), origin, item.event_id.clone(), item.expires_at_unix, now) {
                added += 1;
            }
        }
        if added > 0 {
            g.prune_expired(now);
            save_if_enabled(&g);
        }
    }
    added
}

/// Copies the entry to the clipboard, returns focus to `target_hwnd` (if known), and sends `Ctrl+V`
/// so clicking an item or pressing Enter pastes immediately like Windows Clipboard (`Win+V`).
pub fn paste_into_window(target_hwnd: isize) {
    std::thread::spawn(move || {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY,
        };
        use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;

        std::thread::sleep(std::time::Duration::from_millis(90));
        if target_hwnd != 0 {
            unsafe {
                let _ = SetForegroundWindow(HWND(target_hwnd as *mut c_void));
            }
            std::thread::sleep(std::time::Duration::from_millis(45));
        }

        let key_event = |vk: u16, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        const VK_CONTROL: u16 = 0x11;
        const VK_V: u16 = 0x56;
        let inputs = [
            key_event(VK_CONTROL, false),
            key_event(VK_V, false),
            key_event(VK_V, true),
            key_event(VK_CONTROL, true),
        ];
        unsafe {
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
    });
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
            easyconnect_sync: false,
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
    fn clip_store_dedupes_identical_screenshots() {
        let mut s = ClipStore::default();
        assert!(s.push_image_with_hash("Screenshot 100×100".into(), 100, 100, 2048, Some("a.png".into()), Some("abc123".into()), "SnippingTool.exe".into(), 10));
        // Exact duplicate hash (e.g. second WM_CLIPBOARDUPDATE from Snipping Tool).
        assert!(!s.push_image_with_hash("Screenshot 100×100".into(), 100, 100, 2048, Some("b.png".into()), Some("abc123".into()), "SnippingTool.exe".into(), 11));
        assert_eq!(s.list().len(), 1);
        assert_eq!(s.list()[0].copied_unix_secs, 11);
        // Legacy entry without hash within 5s window.
        assert!(!s.push_image("Screenshot 100×100".into(), 100, 100, 2048, None, "SnippingTool.exe".into(), 12));
        assert_eq!(s.list().len(), 1);
        // Different screenshot is kept.
        assert!(s.push_image_with_hash("Screenshot 200×100".into(), 200, 100, 4096, Some("c.png".into()), Some("def456".into()), "SnippingTool.exe".into(), 13));
        assert_eq!(s.list().len(), 2);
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

    #[test]
    fn push_remote_dedupes_expires_and_filters_secrets() {
        let mut s = ClipStore::default();
        assert!(s.push_remote("from phone".into(), "PhoneB".into(), "ev-1".into(), 500, 100));
        assert!(!s.push_remote("from phone".into(), "PhoneB".into(), "ev-1".into(), 500, 101));
        assert!(!s.push_remote("expired".into(), "PhoneB".into(), "ev-2".into(), 50, 100));
        assert!(!s.push_remote("ghp_1234567890abcdefghij1234567890".into(), "PhoneB".into(), "ev-3".into(), 500, 100));
        assert_eq!(s.list().len(), 1);
        assert_eq!(s.list()[0].origin_device.as_deref(), Some("PhoneB"));
        assert_eq!(s.list()[0].remote_event_id.as_deref(), Some("ev-1"));
        assert!(s.has_seen_remote_event("ev-1"));
    }

    #[test]
    fn clip_entry_deserializes_without_remote_fields() {
        let legacy = r#"{"entries":[{"id":1,"text":"old","source_app":"notepad.exe","copied_unix_secs":10,"pinned":false}],"next_id":1}"#;
        let store: ClipStore = serde_json::from_str(legacy).unwrap();
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.list()[0].origin_device, None);
        assert_eq!(store.list()[0].remote_event_id, None);
        assert!(!store.policy().easyconnect_sync);
    }
}
