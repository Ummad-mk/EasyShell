//! rf-shellguard: the watchdog that the per-user Winlogon `Shell` value will point at one day.
//!
//! It is the only program that can leave a user without a desktop, so it is small and its rules
//! are data: `machine` is a pure state machine (crash window, backoff, the way back to Explorer),
//! `statefile` is the file it shares with the shell host, `runner` carries the machine's actions
//! out through the traits of `sys`, and `win` holds the real implementations of those traits.
//! Tests and `--dry-run` never go through `win` (except `winro`, which only reads).
//!
//! Hiding Explorer's taskbar beside Explorer (plan E1) lives here too, because the host that hides it and the guard that shows it again
//! must share the rules: `tbmodel` (what is a taskbar window, what may be acted on, the gate; pure), `tbwork` (the work area while the
//! hide is in force: the dock takes the bottom edge; pure),
//! `tbctl` (the host's controller over the `HideWorld` trait; pure), `tbfakes` (a pretend desktop), `win/tbwin` (the only file that
//! hides or shows a real window). `beside` is the guard's side. docs/design/taskbar-hide.md.
//!
//! Plan: notes/design/2026-11-12-kabuk-plan.md, sections 4.1, 4.2, 5 (A3, E1) and 6.

#![deny(clippy::unwrap_used)]
#![cfg_attr(test, allow(clippy::unwrap_used))]

pub mod beside;
pub mod cli;
pub mod dryrun;
pub mod fakes;
pub mod json;
pub mod machine;
pub mod messages;
pub mod paths;
pub mod runner;
pub mod statefile;
pub mod sys;
pub mod tbctl;
pub mod tbfakes;
pub mod tbmodel;
pub mod tbwork;
pub mod win;
pub mod winro;

#[cfg(test)]
mod machine_tests;
#[cfg(test)]
mod runner_tests;
#[cfg(test)]
mod tbbeside_tests;
#[cfg(test)]
mod tbctl_tests;
#[cfg(test)]
mod tbedge_tests;

/// Runs the `--beside-guard` taskbar-hide guard mode directly (allowing EasyDock.exe to self-host the guard
/// without requiring a separate `rustyfiles-shellguard.exe` binary).
pub fn run_beside_cli(args: impl IntoIterator<Item = std::ffi::OsString>) -> i32 {
    let args = match cli::parse(args) {
        Ok(a) => a,
        Err(_) => return 2,
    };
    let cli::Mode::Beside(pid) = args.mode else {
        return 2;
    };
    let dir = paths::choose_state_dir(
        args.state_dir.as_deref(),
        args.test_shell.is_some(),
        &|k| std::env::var_os(k),
        &std::env::temp_dir(),
        std::process::id(),
    );
    let mut registry = win::registry::RealRegistry;
    let mut procs = win::procs::RealProcesses::new(None);
    let mut hotkey = win::hotkey::RealHotkey::new(&format!("Local\\EasyShell-beside-escape-{pid}"));
    if let Some(pipe) = &args.stop_pipe
        && procs.arm_beside_recovery(pid, pipe).is_ok()
    {
        let _ = sys::Hotkey::arm(&mut hotkey);
    }
    let mut session = win::session::RealSession::new(win::session::Names::real());
    let mut workarea = win::workarea::RealWorkAreas;
    let mut taskbar = win::taskbar::RealTaskbar;
    let mut store = statefile::FsStore { path: statefile::path_in(&dir) };
    let mut ui = win::ui::RealUi;
    win::session::install_end_session_handler();
    let mut sys = sys::Sys {
        clock: &win::SystemClock,
        registry: &mut registry,
        procs: &mut procs,
        hotkey: &mut hotkey,
        session: &mut session,
        workarea: &mut workarea,
        taskbar: &mut taskbar,
        store: &mut store,
        ui: &mut ui,
    };
    let mut link = args.link.as_ref().map(|(r, d)| win::link::RealLink::new(r, d));
    beside::run_beside_linked(&mut sys, link.as_mut().map(|l| l as &mut dyn sys::HostLink), pid, &mut |_| {})
}
