//! Enumerates unoccluded visible horizontal ledges across the Windows desktop for seasonal snowfall settling & shake-to-clear:
//! 1. Desktop Explorer icons (`Progman` / `WorkerW` -> `SHELLDLL_DefView` -> `SysListView32` via bounded `SendMessageTimeoutW`)
//! 2. Pinned desktop Mac widgets supplied by the host
//! 3. Non-maximized visible top-level windows (`DWMWA_EXTENDED_FRAME_BOUNDS`)
//!
//! Includes Z-order occlusion clipping (`subtract_occluders`) so snow never bleeds across overlapping windows, plus
//! velocity-reversal detection (`MotionTracker`) so shaking an icon or window triggers local snow scatter.

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::Mutex;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::MapWindowPoints;
use windows::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GWL_EXSTYLE, GetClassNameW, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};
use windows::core::{BOOL, w};

use super::layout::Rect;
use super::monitors;

const LVM_GETITEMCOUNT: u32 = 0x1004;
const LVM_GETITEMRECT: u32 = 0x100E;
const LVIR_ICON: i32 = 1;
const MAX_DESKTOP_ICONS: usize = 192;
const SHAKE_WINDOW_MS: u64 = 520;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceKind {
    DesktopIcon,
    DesktopWidget,
    WindowTop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnowSurface {
    pub id: u64,
    pub kind: SurfaceKind,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl SnowSurface {
    pub fn max_cap_px(self) -> f32 {
        match self.kind {
            SurfaceKind::DesktopIcon => 5.5,
            SurfaceKind::DesktopWidget => 8.5,
            SurfaceKind::WindowTop => 8.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SurfaceSnapshot {
    pub surfaces: Vec<SnowSurface>,
    pub occluders: Vec<Rect>,
    pub shakes: Vec<(i32, i32, f32)>,
    pub any_maximized: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct MotionState {
    cx: i32,
    cy: i32,
    last_dx: i32,
    last_dy: i32,
    reversals: u8,
    window_start_ms: u64,
}

#[derive(Default)]
pub struct MotionTracker {
    items: HashMap<u64, MotionState>,
}

impl MotionTracker {
    pub fn update(&mut self, id: u64, cx: i32, cy: i32, now_ms: u64, allow_jump: bool) -> Option<(i32, i32, f32)> {
        let prev = self.items.entry(id).or_insert(MotionState {
            cx,
            cy,
            last_dx: 0,
            last_dy: 0,
            reversals: 0,
            window_start_ms: now_ms,
        });
        let dx = cx - prev.cx;
        let dy = cy - prev.cy;
        if dx.abs() < 4 && dy.abs() < 4 {
            return None;
        }
        prev.cx = cx;
        prev.cy = cy;

        if now_ms.saturating_sub(prev.window_start_ms) > SHAKE_WINDOW_MS {
            prev.reversals = 0;
            prev.window_start_ms = now_ms;
        }
        let rev_x = (dx > 0 && prev.last_dx < 0) || (dx < 0 && prev.last_dx > 0);
        let rev_y = (dy > 0 && prev.last_dy < 0) || (dy < 0 && prev.last_dy > 0);
        if rev_x || rev_y {
            prev.reversals = prev.reversals.saturating_add(1);
        }
        if dx.abs() >= 4 {
            prev.last_dx = dx;
        }
        if dy.abs() >= 4 {
            prev.last_dy = dy;
        }
        let jump_hit = allow_jump && (dx.abs() + dy.abs() >= 24);
        if prev.reversals >= 2 || jump_hit {
            prev.reversals = 0;
            prev.window_start_ms = now_ms;
            return Some((cx, cy, 1.0));
        }
        None
    }

    pub fn retain_ids(&mut self, live: &[u64]) {
        self.items.retain(|k, _| live.contains(k));
    }
}

static TRACKER: Mutex<Option<MotionTracker>> = Mutex::new(None);

/// Given a horizontal surface ledge at vertical coordinate `y` covering `[x0, x1)` in physical px and a slice of windows
/// positioned above it in Z-order (`occluders`), returns the exposed horizontal `[left, right)` sub-intervals of width >= 18 px.
pub fn subtract_occluders(y: i32, x0: i32, x1: i32, occluders: &[Rect]) -> Vec<(i32, i32)> {
    if x1 - x0 < 18 {
        return Vec::new();
    }
    let mut intervals = vec![(x0, x1)];
    for occ in occluders {
        if occ.right <= occ.left || occ.bottom <= occ.top {
            continue;
        }
        // Only windows covering the band around `y` hide snow resting on `y`.
        if occ.top > y + 4 || occ.bottom < y - 3 {
            continue;
        }
        let mut next = Vec::with_capacity(intervals.len());
        for (a, b) in intervals {
            if occ.right <= a || occ.left >= b {
                next.push((a, b));
            } else {
                if occ.left - a >= 18 {
                    next.push((a, occ.left));
                }
                if b - occ.right >= 18 {
                    next.push((occ.right, b));
                }
            }
        }
        intervals = next;
        if intervals.is_empty() {
            break;
        }
    }
    intervals
}

fn find_desktop_listview() -> Option<HWND> {
    unsafe {
        if let Ok(progman) = FindWindowW(w!("Progman"), None)
            && !progman.0.is_null()
            && let Ok(defv) = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None)
            && !defv.0.is_null()
            && let Ok(lv) = FindWindowExW(Some(defv), None, w!("SysListView32"), None)
            && !lv.0.is_null()
        {
            return Some(lv);
        }
        let mut found = HWND::default();
        unsafe extern "system" fn worker_cb(hwnd: HWND, lp: LPARAM) -> BOOL {
            unsafe {
                let mut cls = [0u16; 48];
                let n = GetClassNameW(hwnd, &mut cls);
                if n > 0 && String::from_utf16_lossy(&cls[..n as usize]) == "WorkerW"
                    && let Ok(defv) = FindWindowExW(Some(hwnd), None, w!("SHELLDLL_DefView"), None)
                    && !defv.0.is_null()
                    && let Ok(lv) = FindWindowExW(Some(defv), None, w!("SysListView32"), None)
                    && !lv.0.is_null()
                {
                    *(lp.0 as *mut HWND) = lv;
                    return BOOL(0);
                }
                BOOL(1)
            }
        }
        let _ = EnumWindows(Some(worker_cb), LPARAM(&mut found as *mut HWND as isize));
        if !found.0.is_null() { Some(found) } else { None }
    }
}

struct RemoteRectBuf {
    proc_handle: HANDLE,
    ptr: *mut c_void,
}

impl RemoteRectBuf {
    fn alloc(pid: u32) -> Option<Self> {
        let proc_handle = unsafe { OpenProcess(PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE, false, pid) }.ok()?;
        let ptr = unsafe { VirtualAllocEx(proc_handle, None, size_of::<RECT>(), MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
        if ptr.is_null() {
            unsafe {
                let _ = CloseHandle(proc_handle);
            }
            return None;
        }
        Some(Self { proc_handle, ptr })
    }
}

impl Drop for RemoteRectBuf {
    fn drop(&mut self) {
        unsafe {
            let _ = VirtualFreeEx(self.proc_handle, self.ptr, 0, MEM_RELEASE);
            let _ = CloseHandle(self.proc_handle);
        }
    }
}

fn read_desktop_icon_rects() -> Vec<(u64, Rect)> {
    let Some(lv) = find_desktop_listview() else {
        return Vec::new();
    };
    unsafe {
        if !IsWindowVisible(lv).as_bool() {
            return Vec::new();
        }
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(lv, Some(&mut pid));
    }
    if pid == 0 {
        return Vec::new();
    }
    let mut count_out = 0usize;
    let ok = unsafe {
        SendMessageTimeoutW(
            lv,
            LVM_GETITEMCOUNT,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            30,
            Some(&mut count_out),
        )
    };
    if ok.0 == 0 || count_out == 0 {
        return Vec::new();
    }
    let count = count_out.min(MAX_DESKTOP_ICONS);
    let Some(remote) = RemoteRectBuf::alloc(pid) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(count);
    for idx in 0..count {
        let req = RECT { left: LVIR_ICON, top: 0, right: 0, bottom: 0 };
        let written = unsafe { WriteProcessMemory(remote.proc_handle, remote.ptr, &req as *const RECT as *const c_void, size_of::<RECT>(), None) };
        if written.is_err() {
            break;
        }
        let mut ans = 0usize;
        let sent = unsafe {
            SendMessageTimeoutW(
                lv,
                LVM_GETITEMRECT,
                WPARAM(idx),
                LPARAM(remote.ptr as isize),
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                15,
                Some(&mut ans),
            )
        };
        if sent.0 == 0 || ans == 0 {
            break;
        }
        let mut rc = RECT::default();
        let read_ok = unsafe { ReadProcessMemory(remote.proc_handle, remote.ptr, &mut rc as *mut RECT as *mut c_void, size_of::<RECT>(), None) };
        if read_ok.is_err() {
            continue;
        }
        let mut pts = [POINT { x: rc.left, y: rc.top }, POINT { x: rc.right, y: rc.bottom }];
        unsafe {
            let _ = MapWindowPoints(Some(lv), None, &mut pts);
        }
        let rect = Rect::new(pts[0].x, pts[0].y, pts[1].x, pts[1].y);
        if rect.width() >= 18 && rect.width() <= 240 && rect.height() >= 18 && rect.height() <= 240 {
            out.push((0xD000_0000_0000_0000u64 | (idx as u64), rect));
        }
    }
    out
}

fn extended_bounds(hwnd: HWND) -> Option<Rect> {
    let mut rc = RECT::default();
    let got_dwm = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut rc as *mut RECT as *mut c_void, size_of::<RECT>() as u32) };
    if got_dwm.is_err() {
        unsafe {
            GetWindowRect(hwnd, &mut rc).ok()?;
        }
    }
    let r = Rect::new(rc.left, rc.top, rc.right, rc.bottom);
    (r.width() >= 48 && r.height() >= 28).then_some(r)
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    if n <= 0 { String::new() } else { String::from_utf16_lossy(&buf[..n as usize]) }
}

fn is_shell_chrome(cls: &str) -> bool {
    matches!(
        cls,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
            | "ForegroundStaging"
            | "ApplicationManager_DesktopShellWindow"
    )
}

/// Captures a bounded, sleep-guarded snapshot of all exposed horizontal surfaces where snow can settle plus shake impulses
/// from recently shaken icons or floating windows.
pub fn snapshot(own_pid: u32, extra_widgets: &[(u64, Rect)], dock_windows: &[Rect], now_ms: u64) -> SurfaceSnapshot {
    if crate::power_lifecycle::is_suspended() || crate::power_lifecycle::in_wake_window(1200) {
        return SurfaceSnapshot::default();
    }
    let displays = monitors::displays();
    struct EnumCtx {
        own_pid: u32,
        wins: Vec<(u64, Rect, bool)>,
    }
    let mut ctx = EnumCtx { own_pid, wins: Vec::new() };
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        unsafe {
            let ctx = &mut *(lp.0 as *mut EnumCtx);
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 || pid == ctx.own_pid {
                return BOOL(1);
            }
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if (ex & (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0)) != 0 {
                return BOOL(1);
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4);
            if cloaked != 0 {
                return BOOL(1);
            }
            let cls = class_name(hwnd);
            if is_shell_chrome(&cls) {
                return BOOL(1);
            }
            if let Some(r) = extended_bounds(hwnd) {
                let zoomed = IsZoomed(hwnd).as_bool();
                ctx.wins.push((hwnd.0 as usize as u64, r, zoomed));
            }
            BOOL(1)
        }
    }
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut EnumCtx as isize));
    }

    let mut snap = SurfaceSnapshot::default();
    let mut guard = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    let tracker = guard.get_or_insert_with(MotionTracker::default);
    let mut live_ids = Vec::with_capacity(ctx.wins.len() + MAX_DESKTOP_ICONS);

    // 1. Floating & maximized windows top-to-bottom in Z-order.
    for (id, r, zoomed) in ctx.wins {
        live_ids.push(id);
        let mon_big = displays.iter().any(|d| {
            let w = d.info.work;
            let area = w.width().max(1) as i64 * w.height().max(1) as i64;
            let ix = (r.right.min(w.right) - r.left.max(w.left)).max(0) as i64;
            let iy = (r.bottom.min(w.bottom) - r.top.max(w.top)).max(0) as i64;
            ix * iy >= (area * 92) / 100
        });
        if zoomed || mon_big {
            snap.any_maximized = true;
        } else {
            let inset_x0 = r.left + 8;
            let inset_x1 = r.right - 8;
            for (sx0, sx1) in subtract_occluders(r.top, inset_x0, inset_x1, &snap.occluders) {
                snap.surfaces.push(SnowSurface {
                    id,
                    kind: SurfaceKind::WindowTop,
                    x: sx0,
                    y: r.top,
                    width: sx1 - sx0,
                    height: r.height(),
                });
            }
            if let Some(pulse) = tracker.update(id, (r.left + r.right) / 2, (r.top + r.bottom) / 2, now_ms, false) {
                snap.shakes.push(pulse);
            }
        }
        snap.occluders.push(r);
    }

    // 2. Pinned desktop Mac widgets (sit above desktop icons, behind normal windows).
    for &(wid, r) in extra_widgets {
        let mut all_occ = snap.occluders.clone();
        all_occ.extend_from_slice(dock_windows);
        for (sx0, sx1) in subtract_occluders(r.top, r.left + 6, r.right - 6, &all_occ) {
            snap.surfaces.push(SnowSurface {
                id: wid,
                kind: SurfaceKind::DesktopWidget,
                x: sx0,
                y: r.top,
                width: sx1 - sx0,
                height: r.height(),
            });
        }
        snap.occluders.push(r);
    }

    // 3. Desktop icons in Explorer's SysListView32 (skip if maximized covers whole screen or suspended).
    let mut icon_occ = snap.occluders;
    icon_occ.extend_from_slice(dock_windows);
    snap.occluders = icon_occ;
    for (id, r) in read_desktop_icon_rects() {
        live_ids.push(id);
        for (sx0, sx1) in subtract_occluders(r.top, r.left, r.right, &snap.occluders) {
            snap.surfaces.push(SnowSurface {
                id,
                kind: SurfaceKind::DesktopIcon,
                x: sx0,
                y: r.top,
                width: sx1 - sx0,
                height: r.height(),
            });
        }
        if let Some(pulse) = tracker.update(id, (r.left + r.right) / 2, (r.top + r.bottom) / 2, now_ms, true) {
            snap.shakes.push(pulse);
        }
    }
    tracker.retain_ids(&live_ids);
    snap
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtract_occluders_splits_partially_covered_ledges() {
        let occ = vec![
            Rect::new(150, 90, 250, 200),
            Rect::new(30, 300, 300, 500), // vertically far away, must not occlude y=100
        ];
        let segs = subtract_occluders(100, 100, 360, &occ);
        assert_eq!(segs, vec![(100, 150), (250, 360)]);
        // Fully occluded ledge returns empty
        assert!(subtract_occluders(100, 160, 240, &occ).is_empty());
        // Narrow slivers < 18px are discarded
        assert_eq!(subtract_occluders(100, 140, 290, &occ), vec![(250, 290)]);
    }

    #[test]
    fn motion_tracker_detects_back_and_forth_shakes_only() {
        let mut t = MotionTracker::default();
        // Unidirectional drag does not shake
        for i in 0..8 {
            assert_eq!(t.update(1, 100 + i * 10, 100, i as u64 * 40, false), None);
        }
        // Back-and-forth horizontal shake triggers pulse after >= 2 reversals (start new window past 520ms)
        let _ = t.update(1, 170, 100, 2000, false);
        let _ = t.update(1, 200, 100, 2040, false); // dx = +30
        let r1 = t.update(1, 175, 100, 2080, false); // dx = -25 (rev 1)
        assert_eq!(r1, None);
        let r2 = t.update(1, 210, 101, 2130, false); // dx = +35 (rev 2 -> shake!)
        assert!(r2.is_some());
    }
}
