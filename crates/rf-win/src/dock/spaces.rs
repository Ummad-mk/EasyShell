//! Windows Virtual Desktops ("Spaces") reader & switcher:
//! - Reads virtual desktop list and active desktop GUID cleanly from Windows Explorer registry keys:
//!   `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops`
//! - Resolves user-assigned desktop names (`Desktops\{GUID}\Name`) or falls back to `Space 1`, `Space 2`, ...
//! - Switches desktops non-blockingly using `Win + Ctrl + Left / Right` `SendInput` chords or opens `Win + Tab` Task View.

use std::time::Duration;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LEFT, VK_LWIN,
    VK_RIGHT, VK_TAB,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceInfo {
    pub index: usize,
    pub total: usize,
    pub name: String,
    pub names: Vec<String>,
}

impl Default for SpaceInfo {
    fn default() -> Self {
        Self { index: 0, total: 1, name: "Desktop 1".into(), names: vec!["Desktop 1".into()] }
    }
}

/// Formats 16-byte little-endian Windows GUID bytes into `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}`.
pub fn format_guid_braced(b: &[u8]) -> Option<String> {
    if b.len() < 16 {
        return None;
    }
    let d1 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let d2 = u16::from_le_bytes([b[4], b[5]]);
    let d3 = u16::from_le_bytes([b[6], b[7]]);
    Some(format!(
        "{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
        d1, d2, d3, b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    ))
}

/// Resolves current Space index (0-based), total Spaces, and display names from Windows registry slices.
pub fn parse_virtual_desktop_bytes<F>(ids_bytes: &[u8], cur_bytes: &[u8], mut lookup_name: F) -> SpaceInfo
where
    F: FnMut(&str) -> Option<String>,
{
    let count = (ids_bytes.len() / 16).max(1);
    let cur_guid = format_guid_braced(cur_bytes);
    let mut index = 0usize;
    let mut names = Vec::with_capacity(count);
    for i in 0..ids_bytes.len() / 16 {
        let chunk = &ids_bytes[i * 16..(i + 1) * 16];
        let g = format_guid_braced(chunk).unwrap_or_default();
        if cur_guid.as_deref() == Some(g.as_str()) {
            index = i;
        }
        let custom = lookup_name(&g).filter(|s| !s.trim().is_empty());
        names.push(custom.unwrap_or_else(|| format!("Desktop {}", i + 1)));
    }
    if names.is_empty() {
        names.push("Desktop 1".into());
    }
    let active_name = names.get(index).cloned().unwrap_or_else(|| format!("Desktop {}", index + 1));
    SpaceInfo { index, total: names.len(), name: active_name, names }
}

/// Reads current Windows Virtual Desktop state (never blocks or injects into Explorer).
pub fn current() -> SpaceInfo {
    let base = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";
    let Ok(root) = windows_registry::CURRENT_USER.open(base) else {
        return SpaceInfo::default();
    };
    let ids = root.get_value("VirtualDesktopIDs").map(|v| v.to_vec()).unwrap_or_default();
    let cur = root.get_value("CurrentVirtualDesktop").map(|v| v.to_vec()).unwrap_or_default();
    if ids.len() < 16 {
        return SpaceInfo::default();
    }
    let desktops_key = root.open("Desktops").ok();
    parse_virtual_desktop_bytes(&ids, &cur, |guid| {
        desktops_key.as_ref()?.open(guid).ok()?.get_string("Name").ok()
    })
}

fn send_key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Steps one virtual desktop left (`delta < 0`) or right (`delta > 0`) via `Win + Ctrl + Arrow`.
pub fn step(delta: isize) {
    if delta == 0 {
        return;
    }
    let steps = delta.unsigned_abs().min(8);
    let arrow = if delta > 0 { VK_RIGHT } else { VK_LEFT };
    std::thread::spawn(move || {
        for i in 0..steps {
            let seq = [
                send_key(VK_LWIN, false),
                send_key(VK_CONTROL, false),
                send_key(arrow, false),
                send_key(arrow, true),
                send_key(VK_CONTROL, true),
                send_key(VK_LWIN, true),
            ];
            unsafe {
                let _ = SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
            }
            if i + 1 < steps {
                std::thread::sleep(Duration::from_millis(75));
            }
        }
    });
}

/// Switches directly from `current` virtual desktop index to `target` using `Win + Ctrl + Arrow`.
pub fn switch_to_index(current: usize, target: usize) {
    let delta = target as isize - current as isize;
    if delta != 0 {
        step(delta);
    }
}

/// Creates a new Windows virtual desktop (`Win + Ctrl + D`).
pub fn create_desktop() {
    std::thread::spawn(|| {
        const VK_D: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY =
            windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(0x44);
        let seq = [
            send_key(VK_LWIN, false),
            send_key(VK_CONTROL, false),
            send_key(VK_D, false),
            send_key(VK_D, true),
            send_key(VK_CONTROL, true),
            send_key(VK_LWIN, true),
        ];
        unsafe {
            let _ = SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
        }
    });
}

/// Opens Windows Task View (`Win + Tab`) to manage, add, or reorder desktops.
pub fn open_task_view() {
    std::thread::spawn(|| {
        let seq = [
            send_key(VK_LWIN, false),
            send_key(VK_TAB, false),
            send_key(VK_TAB, true),
            send_key(VK_LWIN, true),
        ];
        unsafe {
            let _ = SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{format_guid_braced, parse_virtual_desktop_bytes};

    #[test]
    fn parses_multiple_virtual_desktops_and_custom_names() {
        let g1 = [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let g2 = [2u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let mut both = Vec::new();
        both.extend_from_slice(&g1);
        both.extend_from_slice(&g2);
        let g2_str = format_guid_braced(&g2).unwrap();
        let info = parse_virtual_desktop_bytes(&both, &g2, |g| (g == g2_str).then(|| "Code".to_string()));
        assert_eq!(info.index, 1);
        assert_eq!(info.total, 2);
        assert_eq!(info.name, "Code");
        assert_eq!(info.names, vec!["Desktop 1".to_string(), "Code".to_string()]);
    }
}
