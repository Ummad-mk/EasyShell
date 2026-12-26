//! Window layouts (PLAN.md 11.7): where the programs' windows are now, and putting them back there. A window is found again by its
//! program's file and its title; a program whose title changed gets its window of the same program. Only open windows are moved:
//! nothing is started.

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{CloseHandle, HWND, POINT, RECT};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, GetWindowTextW, GetWindowThreadProcessId, SW_SHOWMAXIMIZED, SW_SHOWNOACTIVATE, SetWindowPlacement, WINDOWPLACEMENT, WPF_ASYNCWINDOWPLACEMENT,
};
use windows::core::PWSTR;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    pub exe: String,
    pub title: String,
    /// The restored rectangle as `GetWindowPlacement` has it: left, top, right, bottom.
    pub at: [i32; 4],
    pub maximized: bool,
}

fn exe_of(hwnd: HWND) -> Option<String> {
    let mut pid = 0u32;
    // SAFETY: the process handle is opened and closed here; the buffer's length is given with it
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

fn title_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: the buffer's length is its own
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n])
}

fn placement_of(hwnd: HWND) -> Option<WINDOWPLACEMENT> {
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY: the structure's size is set as asked
    unsafe { GetWindowPlacement(hwnd, &mut p) }.ok()?;
    Some(p)
}

/// The open task windows: (handle, program, title).
fn open_windows() -> Vec<(HWND, String, String)> {
    super::covered::task_windows()
        .into_iter()
        .filter_map(|(h, _)| {
            let hwnd = HWND(h as *mut _);
            Some((hwnd, exe_of(hwnd)?, title_of(hwnd)))
        })
        .collect()
}

/// Where every open task window is now.
pub fn capture() -> Vec<Placed> {
    open_windows()
        .into_iter()
        .filter_map(|(hwnd, exe, title)| {
            let p = placement_of(hwnd)?;
            let r = p.rcNormalPosition;
            Some(Placed { exe, title, at: [r.left, r.top, r.right, r.bottom], maximized: p.showCmd == SW_SHOWMAXIMIZED.0 as u32 })
        })
        .collect()
}

/// Which saved place each open window `(exe, title)` takes: same title first, then any of the same program. Each place once.
fn pairs(saved: &[Placed], open: &[(&str, &str)]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for same_title in [true, false] {
        for (w, (exe, title)) in open.iter().enumerate() {
            if out.iter().any(|(_, o)| *o == w) {
                continue;
            }
            let found = saved.iter().enumerate().position(|(s, p)| p.exe.eq_ignore_ascii_case(exe) && (!same_title || p.title == *title) && !out.iter().any(|(t, _)| *t == s));
            if let Some(s) = found {
                out.push((s, w));
            }
        }
    }
    out
}

/// Puts the open windows where `saved` has them; how many moved. A window of a program that runs as administrator stays.
pub fn restore(saved: &[Placed]) -> usize {
    let open = open_windows();
    let names: Vec<(&str, &str)> = open.iter().map(|(_, e, t)| (e.as_str(), t.as_str())).collect();
    pairs(saved, &names)
        .into_iter()
        .filter(|&(s, w)| {
            let (place, hwnd) = (&saved[s], open[w].0);
            let [left, top, right, bottom] = place.at;
            let show = if place.maximized { SW_SHOWMAXIMIZED } else { SW_SHOWNOACTIVATE };
            let p = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                // (asked, not waited for: a window that hangs must not hang the dock)
                flags: WPF_ASYNCWINDOWPLACEMENT,
                showCmd: show.0 as u32,
                ptMinPosition: POINT { x: -1, y: -1 },
                ptMaxPosition: POINT { x: -1, y: -1 },
                rcNormalPosition: RECT { left, top, right, bottom },
            };
            // SAFETY: a fully filled structure
            unsafe { SetWindowPlacement(hwnd, &p) }.is_ok()
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::{Placed, pairs};

    #[test]
    fn a_window_is_found_by_its_title_then_by_its_program() {
        let place = |exe: &str, title: &str| Placed { exe: exe.into(), title: title.into(), at: [0, 0, 10, 10], maximized: false };
        let saved = [place("a.exe", "one"), place("a.exe", "two"), place("b.exe", "x")];
        assert_eq!(pairs(&saved, &[("A.EXE", "two"), ("a.exe", "renamed"), ("c.exe", "x")]), [(1, 0), (0, 1)]);
        assert!(pairs(&saved, &[]).is_empty());
    }
}
