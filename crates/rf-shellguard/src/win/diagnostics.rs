//! Opt-in, one-wake recording. Runs in the companion process even if both shell UIs stall.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, OpenProcess, PROCESS_SYNCHRONIZE, SetEvent, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{GUID, PCWSTR, w};

use super::procs::image_name;

const SAVE_EVENT: PCWSTR = w!("Local\\EasyShell-WakeDiagnostics-Save");
const RECORDING_MUTEX: PCWSTR = w!("Local\\EasyShell-WakeDiagnostics-Recording");
const DISPLAY_STATE: GUID = GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);
const WAKE_WINDOW: Duration = Duration::from_secs(180);
const ARM_LIMIT: Duration = Duration::from_secs(35 * 60);
const TRACE_FILE_BUDGET: u64 = 4 * 1024 * 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_secs(1);

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { let _ = CloseHandle(self.0); }
    }
}

/// Nonblocking handoff from the emergency shortcut. The recording process owns the trace.
pub fn request_save() {
    if let Ok(event) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, SAVE_EVENT) } {
        let event = Handle(event);
        unsafe { let _ = SetEvent(event.0); }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Signal {
    Suspend,
    Resume,
    DisplayOff,
    DisplayOn,
    Lock,
    Unlock,
    EndSession,
}

static SIGNALS: OnceLock<mpsc::SyncSender<Signal>> = OnceLock::new();

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let signal = match (msg, wp.0) {
        (WM_POWERBROADCAST, 4) => Signal::Suspend,
        (WM_POWERBROADCAST, 7 | 18) => Signal::Resume,
        (WM_POWERBROADCAST, 0x8013) if lp.0 != 0 => {
            let data = unsafe { &*(lp.0 as *const POWERBROADCAST_SETTING) };
            if data.PowerSetting != DISPLAY_STATE || data.DataLength < 4 {
                return LRESULT(1);
            }
            match unsafe { std::ptr::read_unaligned(data.Data.as_ptr().cast::<u32>()) } {
                0 => Signal::DisplayOff,
                1 => Signal::DisplayOn,
                _ => return LRESULT(1), // Dimmed is not a wake.
            }
        }
        (WM_WTSSESSION_CHANGE, 7) => Signal::Lock,
        (WM_WTSSESSION_CHANGE, 8) => Signal::Unlock,
        (WM_QUERYENDSESSION, _) => return LRESULT(1),
        (WM_ENDSESSION, n) if n != 0 => Signal::EndSession,
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    };
    if let Some(tx) = SIGNALS.get() {
        let _ = tx.try_send(signal);
    }
    LRESULT(1)
}

pub fn listen() -> Result<mpsc::Receiver<Signal>, String> {
    let (tx, rx) = mpsc::sync_channel(64);
    SIGNALS.set(tx).map_err(|_| "the power listener is already running")?;
    let (ready, started) = mpsc::sync_channel(1);
    std::thread::Builder::new().name("wake-power-events".into()).spawn(move || unsafe {
        let result = (|| {
            let instance = GetModuleHandleW(None)?;
            let class = w!("EasyShellWakeDiagnostics");
            let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class, w!("EasyShell wake diagnostics"), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance.into()), None)?;
            RegisterPowerSettingNotification(HANDLE(hwnd.0), &DISPLAY_STATE, REGISTER_NOTIFICATION_FLAGS(0))?;
            WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION)?;
            Ok::<_, windows::core::Error>(())
        })();
        let success = result.is_ok();
        let _ = ready.send(result.map_err(|e| e.to_string()));
        if success {
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                DispatchMessageW(&msg);
            }
        }
    }).map_err(|e| e.to_string())?;
    started.recv_timeout(Duration::from_secs(3)).map_err(|e| e.to_string())??;
    Ok(rx)
}

#[derive(Default)]
struct WakeState {
    slept: bool,
    display_off: bool,
    locked: bool,
    started: Option<Instant>,
}

impl WakeState {
    fn step(&mut self, signal: Signal, now: Instant) {
        match signal {
            Signal::Suspend | Signal::DisplayOff => {
                self.slept = true;
                self.display_off = true;
            }
            Signal::Resume | Signal::DisplayOn => {
                self.display_off = false;
                if self.slept && self.started.is_none() {
                    self.started = Some(now);
                }
            }
            Signal::Lock => self.locked = true,
            Signal::Unlock => self.locked = false,
            Signal::EndSession => {}
        }
    }

    fn can_probe(&self) -> bool {
        self.started.is_some() && !self.locked && !self.display_off
    }
}

fn unix_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis()
}

fn note(file: &mut File, text: impl std::fmt::Display) {
    let _ = writeln!(file, "{} {text}", unix_ms());
}

fn wpr_path() -> io::Result<PathBuf> {
    let mut path = [0u16; 260];
    let size = unsafe { GetSystemDirectoryW(Some(&mut path)) } as usize;
    if size == 0 || size >= path.len() {
        return Err(io::Error::other("Windows system directory is unavailable"));
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&path[..size])).join("wpr.exe"))
}

fn wpr(tool: &Path, instance: &str, args: &[&std::ffi::OsStr], output: &File) -> io::Result<()> {
    let mut child = Command::new(tool).args(args).args(["-instancename", instance])
        .creation_flags(0x0800_0000).stdin(Stdio::null())
        .stdout(output.try_clone()?).stderr(output.try_clone()?).spawn()?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return if status.success() { Ok(()) } else { Err(io::Error::other(format!("WPR exited with {status}"))) };
        }
        if started.elapsed() >= Duration::from_secs(90) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(io::ErrorKind::TimedOut, "WPR did not finish within 90 seconds"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)); }
    pid
}

fn easyshell_watch() -> Option<HWND> {
    let mut after = None;
    loop {
        let window = unsafe { FindWindowExW(Some(HWND_MESSAGE), after, w!("STATIC"), w!("rf-ui-watch")) }.ok()?;
        if image_name(pid_of(window)).is_some_and(|name| name.eq_ignore_ascii_case("EasyShell.exe")) {
            return Some(window);
        }
        after = Some(window);
    }
}

fn explorer_watch() -> Option<HWND> {
    let mut after = None;
    loop {
        let window = unsafe { FindWindowExW(None, after, w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()?;
        if image_name(pid_of(window)).is_some_and(|name| name.eq_ignore_ascii_case("explorer.exe")) {
            return Some(window);
        }
        after = Some(window);
    }
}

pub fn explorer_responds() -> bool {
    explorer_watch().is_some_and(|hwnd| unsafe {
        SendMessageTimeoutW(hwnd, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 150, None).0 != 0
    })
}

fn probe(window: Option<HWND>) -> String {
    let Some(window) = window else { return "unavailable".into() };
    let start = Instant::now();
    let replied = unsafe { SendMessageTimeoutW(window, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 150, None) }.0 != 0;
    format!("pid={} {} {}ms", pid_of(window), if replied { "responded" } else { "no reply" }, start.elapsed().as_millis())
}

/// The report consists of a dated timeline, WPR output and an optional ETL. The Windows
/// trace writes to a private report directory before merge, so it survives the helper exiting.
pub fn record(folder: &Path) -> Result<(), String> {
    use std::ffi::OsStr;
    let mutex = unsafe { CreateMutexW(None, false, RECORDING_MUTEX) }.map_err(|e| e.to_string())?;
    let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let _guard = Handle(mutex);
    if exists {
        return Err("An EasyShell wake recording is already active.".into());
    }
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let report = folder.join(format!("wake-{}-{}", unix_ms(), std::process::id()));
    let spool = report.join("recording");
    fs::create_dir_all(&spool).map_err(|e| e.to_string())?;
    let mut timeline = File::create(report.join("timeline.txt")).map_err(|e| e.to_string())?;
    let output = OpenOptions::new().create_new(true).append(true).open(report.join("wpr.txt")).map_err(|e| e.to_string())?;
    let save = Handle(unsafe { CreateEventW(None, true, false, SAVE_EVENT) }.map_err(|e| e.to_string())?);
    let events = listen()?;
    let tool = wpr_path().map_err(|e| e.to_string())?;
    let instance = format!("EasyShellWake{}", std::process::id());
    let profile_file = report.join("wake.wprp");
    fs::write(&profile_file, include_bytes!("wake.wprp")).map_err(|e| e.to_string())?;
    let mut profile = profile_file.into_os_string();
    profile.push("!EasyShellWake");
    // Holding this handle also detects an emergency exit if the unelevated guard cannot
    // signal the elevated recorder. A baseline can start with no EasyShell process.
    let host = easyshell_watch()
        .and_then(|window| unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid_of(window)) }.ok())
        .map(Handle);
    note(&mut timeline, format!("EasyShell {} WPR instance {instance} (timestamps in Unix milliseconds)", env!("CARGO_PKG_VERSION")));
    if let Err(error) = wpr(&tool, &instance, &[OsStr::new("-start"), profile.as_os_str(), OsStr::new("-filemode"), OsStr::new("-recordtempto"), spool.as_os_str()], &output) {
        note(&mut timeline, format!("could not start the trace: {error}"));
        return Err(error.to_string());
    }
    note(&mut timeline, "armed for the next wake");
    let armed = Instant::now();
    let mut wake = WakeState::default();
    let mut last_probe = None;
    let mut next_size_check = Instant::now();
    let reason = loop {
        if unsafe { WaitForSingleObject(save.0, 0) } == WAIT_OBJECT_0 {
            break "capture requested";
        }
        if wake.started.is_some() && host.as_ref().is_some_and(|h| unsafe { WaitForSingleObject(h.0, 0) } == WAIT_OBJECT_0) {
            break "EasyShell exited during wake";
        }
        if wake.started.is_some_and(|start| start.elapsed() >= WAKE_WINDOW) {
            break "wake observation complete";
        }
        if wake.started.is_none() && armed.elapsed() >= ARM_LIMIT {
            break "no wake observed within 35 minutes";
        }
        if Instant::now() >= next_size_check {
            next_size_check = Instant::now() + Duration::from_secs(5);
            let size: u64 = fs::read_dir(&spool).into_iter().flatten().flatten()
                .filter_map(|entry| {
                    let metadata = entry.metadata().ok()?;
                    if !metadata.is_file() { return None; }
                    Some(File::open(entry.path()).and_then(|f| f.metadata()).map_or(metadata.len(), |m| m.len()))
                }).sum();
            if size >= TRACE_FILE_BUDGET {
                break "trace file budget reached";
            }
        }
        match events.recv_timeout(Duration::from_millis(250)) {
            Ok(Signal::EndSession) => break "Windows is ending the session",
            Ok(signal) => {
                note(&mut timeline, format!("{signal:?}"));
                wake.step(signal, Instant::now());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break "power listener stopped",
        }
        if wake.can_probe() && last_probe.is_none_or(|t: Instant| t.elapsed() >= POLL_INTERVAL) {
            last_probe = Some(Instant::now());
            let shell = probe(easyshell_watch());
            let explorer = probe(explorer_watch());
            note(&mut timeline, format!("EasyShell {shell}; Explorer {explorer}"));
        }
    };
    note(&mut timeline, format!("saving: {reason}"));
    let trace = report.join("wake.etl");
    let result = wpr(&tool, &instance, &[OsStr::new("-stop"), trace.as_os_str(), OsStr::new("-skipPdbGen")], &output);
    if let Err(error) = &result {
        note(&mut timeline, format!("could not save the trace: {error}"));
        note(&mut timeline, "the raw recording is under recording; the named Windows trace may still be active");
    } else {
        note(&mut timeline, "trace saved");
    }
    result.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_display_notification_does_not_start_a_wake_run() {
        let mut wake = WakeState::default();
        wake.step(Signal::DisplayOn, Instant::now());
        assert!(wake.started.is_none());
    }

    #[test]
    fn wake_keeps_original_time_and_waits_for_unlock_to_probe() {
        let mut wake = WakeState::default();
        let now = Instant::now();
        wake.step(Signal::Lock, now);
        wake.step(Signal::DisplayOff, now);
        wake.step(Signal::DisplayOn, now);
        wake.step(Signal::Resume, now + Duration::from_secs(2));
        assert_eq!(wake.started, Some(now));
        assert!(!wake.can_probe());
        wake.step(Signal::Unlock, now + Duration::from_secs(3));
        assert!(wake.can_probe());
    }
}
