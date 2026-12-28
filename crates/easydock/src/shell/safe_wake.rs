//! A lightweight companion keeps listening after the shell has parked for sleep.
use std::os::windows::{io::{FromRawHandle, OwnedHandle}, process::CommandExt};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rf_shellguard::win::diagnostics::{Signal, explorer_responds, listen};
use windows::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0},
    System::{
        StationsAndDesktops::{CloseDesktop, DESKTOP_READOBJECTS, GetUserObjectInformationW, OpenInputDesktop, UOI_NAME},
        Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    },
};
use std::os::windows::io::AsRawHandle;

pub const ARG: &str = "--safe-wake-watch";
pub const RESUME_ARG: &str = "--safe-wake-resume";
static STARTED: AtomicBool = AtomicBool::new(false);

fn enabled() -> bool {
    crate::settings::Settings::load_readonly().is_some_and(|s| s.dock_enabled && s.shell_safe_wake)
}

pub fn configure(on: bool) {
    if !on || STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let started = std::env::current_exe().and_then(|exe| command(exe)
        .arg(ARG).arg(std::process::id().to_string()).spawn());
    if let Err(e) = started {
        STARTED.store(false, Ordering::Release);
        log::warn!("safe wake: could not start companion: {e}");
    }
}

fn command(exe: std::path::PathBuf) -> Command {
    let mut cmd = Command::new(exe);
    cmd.creation_flags(0x0800_0000).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd
}

fn desktop_unlocked() -> bool {
    unsafe {
        let Ok(desktop) = OpenInputDesktop(Default::default(), false, DESKTOP_READOBJECTS) else { return false };
        let mut name = [0u16; 32];
        let mut needed = 0;
        let ok = GetUserObjectInformationW(
            HANDLE(desktop.0), UOI_NAME, Some(name.as_mut_ptr().cast()),
            std::mem::size_of_val(&name) as u32, Some(&mut needed),
        ).is_ok();
        let _ = CloseDesktop(desktop);
        ok && name.iter().copied().take_while(|&n| n != 0).eq("Default".encode_utf16())
    }
}

pub fn may_resume() -> bool {
    enabled() && desktop_unlocked() && rf_win::shell_switch::explorer_is_shell()
}

#[derive(Default)]
struct Power {
    display_off: bool,
    locked: bool,
    suspended: bool,
}

impl Power {
    fn step(&mut self, signal: Signal) {
        match signal {
            Signal::DisplayOff => self.display_off = true,
            Signal::DisplayOn => { self.display_off = false; self.suspended = false; }
            Signal::Lock => self.locked = true,
            Signal::Unlock => { self.locked = false; self.display_off = false; self.suspended = false; }
            Signal::Suspend => self.suspended = true,
            Signal::Resume => self.suspended = false,
            Signal::EndSession => {}
        }
    }
    fn should_park(&self) -> bool {
        self.suspended || self.display_off && self.locked
    }
    fn may_start(&self) -> bool {
        !self.display_off && !self.locked && !self.suspended
    }
}

pub fn run(pid: u32) {
    if pid == 0 || pid == std::process::id() {
        return;
    }
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else { return };
    let host = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    let Ok(signals) = listen() else { return };
    let mut power = Power::default();
    let mut parked = false;
    let mut ready_since = None::<Instant>;
    let mut wake_deadline = None;

    loop {
        let signal = match signals.recv_timeout(Duration::from_millis(if parked && power.may_start() { 500 } else { 1500 })) {
            Ok(Signal::EndSession) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            Ok(signal) => Some(signal),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
        };
        let exited = unsafe { WaitForSingleObject(HANDLE(host.as_raw_handle()), 0) } == WAIT_OBJECT_0;
        if !parked && exited {
            return;
        }
        if let Some(signal) = signal {
            power.step(signal);
            if !parked && power.should_park() && enabled() && rf_win::shell_switch::explorer_is_shell() {
                // The existing exit command saves state and restores Explorer's taskbar.
                parked = crate::dock::control::stop_now();
                if !parked { continue; }
            }
        }
        if !parked || !power.may_start() || !desktop_unlocked() {
            ready_since = None;
            wake_deadline = None;
            continue;
        }
        let deadline = *wake_deadline.get_or_insert_with(|| Instant::now() + Duration::from_secs(60));
        if !enabled() || Instant::now() >= deadline {
            return;
        }
        if !exited || !explorer_responds() {
            ready_since = None;
            continue;
        }
        if ready_since.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(1) {
            if !crate::dock::control::is_running() && let Ok(exe) = std::env::current_exe() {
                let _ = command(exe).arg(RESUME_ARG).spawn();
            }
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlock_recovers_if_the_display_notification_was_missed() {
        let mut power = Power::default();
        power.step(Signal::Lock);
        power.step(Signal::DisplayOff);
        power.step(Signal::Resume);
        assert!(!power.may_start());
        power.step(Signal::Unlock);
        assert!(power.may_start());
    }

    #[test]
    fn screen_off_and_lock_park_in_either_order_and_require_unlock() {
        for sequence in [[Signal::Lock, Signal::DisplayOff], [Signal::DisplayOff, Signal::Lock]] {
            let mut power = Power::default();
            power.step(sequence[0]);
            assert!(!power.should_park());
            power.step(sequence[1]);
            assert!(power.should_park());
            power.step(Signal::DisplayOn);
            assert!(!power.may_start());
            power.step(Signal::Unlock);
            assert!(power.may_start());
        }
    }
}
