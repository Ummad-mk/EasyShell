//! The program behind a media session: its level in Windows' volume mixer, and its window. A session names it by its
//! AppUserModelID; the audio sessions and the windows name it by process, so the two are matched by the program's file.
//! Every function here blocks: call them off the UI thread.

use std::path::Path;

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Media::Audio::{DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GW_OWNER, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible};
use windows::core::{BOOL, GUID, Interface};

/// Whether the program at `exe` is the one the session `aumid` names.
pub fn is_program(aumid: &str, exe: &Path) -> bool {
    let aumid = aumid.trim().to_ascii_lowercase();
    if aumid.is_empty() {
        return false;
    }
    let path = exe.to_string_lossy().to_ascii_lowercase();
    // a packaged app: "Name_publisher!App" lives under "...\WindowsApps\Name_version_arch__publisher\"
    if let Some((family, _)) = aumid.split_once('!')
        && let Some((name, publisher)) = family.rsplit_once('_')
    {
        return path.contains(&format!("\\{name}_")) && path.contains(&format!("__{publisher}\\"));
    }
    let file = path.rsplit(['\\', '/']).next().unwrap_or("");
    let stem = file.strip_suffix(".exe").unwrap_or(file);
    !stem.is_empty() && (aumid == file || aumid == stem || super::media::app_name(&aumid).to_ascii_lowercase() == stem)
}

/// Every mixer entry of the program, on every output that is there (a program can be sent to another one than the default).
fn sessions_of(aumid: &str) -> Vec<ISimpleAudioVolume> {
    super::init_mta();
    let found = || -> windows::core::Result<Vec<ISimpleAudioVolume>> {
        let mut found = Vec::new();
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let outputs = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for d in 0..outputs.GetCount()? {
                let Ok(manager) = outputs.Item(d).and_then(|device| device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)) else { continue };
                let Ok(sessions) = manager.GetSessionEnumerator() else { continue };
                for i in 0..sessions.GetCount()? {
                    let Ok(control) = sessions.GetSession(i) else { continue };
                    let Ok(pid) = control.cast::<IAudioSessionControl2>().and_then(|c| c.GetProcessId()) else { continue };
                    if pid == 0 || !crate::tasklist::exe_of(pid).is_some_and(|exe| is_program(aumid, &exe)) {
                        continue;
                    }
                    if let Ok(volume) = control.cast::<ISimpleAudioVolume>() {
                        found.push(volume);
                    }
                }
            }
        }
        Ok(found)
    };
    found().unwrap_or_default()
}

/// The program's level in the mixer (0 to 1) and whether it is muted; `None` when it has no sound entry there.
pub fn volume(aumid: &str) -> Option<(f32, bool)> {
    let entry = sessions_of(aumid).into_iter().next()?;
    unsafe { Some((entry.GetMasterVolume().ok()?, entry.GetMute().ok()?.as_bool())) }
}

/// Sets the program's level, the number its slider in the mixer shows. A level above zero also unmutes it.
pub fn set_volume(aumid: &str, level: f32) {
    let level = level.clamp(0.0, 1.0);
    for entry in sessions_of(aumid) {
        unsafe {
            let _ = entry.SetMasterVolume(level, &GUID::zeroed());
            if level > 0.0 {
                let _ = entry.SetMute(false, &GUID::zeroed());
            }
        }
    }
}

pub fn set_muted(aumid: &str, muted: bool) {
    for entry in sessions_of(aumid) {
        unsafe {
            let _ = entry.SetMute(muted, &GUID::zeroed());
        }
    }
}

/// Brings the program's window to the front. One with none on screen is opened through the Apps folder, which brings a packaged
/// app that runs without a window back.
pub fn show(aumid: &str) {
    struct Look<'a> {
        aumid: &'a str,
        found: Option<isize>,
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        unsafe {
            let look = &mut *(data.0 as *mut Look<'_>);
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            let main = IsWindowVisible(hwnd).as_bool() && !owned && GetWindowTextLengthW(hwnd) > 0;
            if !main {
                return true.into();
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if crate::tasklist::exe_of(pid).is_some_and(|exe| is_program(look.aumid, &exe)) {
                look.found = Some(hwnd.0 as isize);
                return false.into();
            }
            true.into()
        }
    }
    let mut look = Look { aumid, found: None };
    // (an error only says the walk was stopped at the window that was looked for)
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut look as *mut Look<'_> as isize));
    }
    match look.found {
        Some(hwnd) => crate::dock::launch::activate(hwnd),
        None => {
            if let Err(e) = crate::shell::open(Path::new(&format!("shell:AppsFolder\\{aumid}"))) {
                log::warn!("media: the player could not be opened: {e:#}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_program;
    use std::path::Path;

    #[test]
    fn a_session_is_matched_to_its_program() {
        let spotify = Path::new(r"C:\Users\a\AppData\Roaming\Spotify\Spotify.exe");
        assert!(is_program("Spotify.exe", spotify));
        assert!(!is_program("chrome.exe", spotify));
        assert!(is_program("Chrome", Path::new(r"C:\Program Files\Google\Chrome\Application\chrome.exe")));
        assert!(is_program("MSEdge", Path::new(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe")));
        // a packaged app is told by its folder, whatever its program file is called
        let store = Path::new(r"C:\Program Files\WindowsApps\Microsoft.ZuneMusic_11.2409.0.0_x64__8wekyb3d8bbwe\Microsoft.Media.Player.exe");
        assert!(is_program("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic", store));
        assert!(!is_program("Microsoft.ZuneVideo_8wekyb3d8bbwe!Microsoft.ZuneVideo", store));
        assert!(!is_program("", spotify));
    }
}
