//! Bringing the dock back after it ended with a panic. A release build aborts on one, and beside Explorer nothing started it again:
//! the bar was simply gone. At most [`LIMIT`] times in [`WINDOW_SECS`], then a message says so. (As the Windows shell, the guard
//! process does this.)

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// The dock was started by one that ended with a panic: wait until that one is gone.
pub const AFTER_CRASH_ARG: &str = "--after-crash";
/// Say that the dock was not started again.
pub const NOTICE_ARG: &str = "--crash-notice";
const LIMIT: usize = 3;
const WINDOW_SECS: u64 = 5 * 60;

/// The restart times to keep (a Unix time a line) with `now` added, when one more restart is allowed.
fn note(kept: &str, now: u64) -> Option<String> {
    let mut times: Vec<u64> = kept.lines().filter_map(|l| l.trim().parse().ok()).filter(|t| now.saturating_sub(*t) < WINDOW_SECS).collect();
    if times.len() >= LIMIT {
        return None;
    }
    times.push(now);
    Some(times.iter().map(|t| format!("{t}\n")).collect())
}

fn start(arg: &str) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    std::process::Command::new(std::env::current_exe()?)
        .arg(arg)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map(|_| ())
}

/// From the dock's panic hook.
pub fn after_panic() {
    // (only in a build that ends on a panic, and once; as the Windows shell the guard starts the host again)
    static DONE: AtomicBool = AtomicBool::new(false);
    if !cfg!(panic = "abort") || DONE.swap(true, Ordering::SeqCst) || !rf_win::shell_switch::explorer_is_shell() {
        return;
    }
    let Some(file) = crate::settings::local_data_dir().map(|d| d.join("restarts.txt")) else { return };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let kept = std::fs::read_to_string(&file).unwrap_or_default();
    // (a count that cannot be written would be no limit at all: then there is no restart)
    let arg = match note(&kept, now) {
        Some(times) if std::fs::write(&file, &times).is_ok() => AFTER_CRASH_ARG,
        _ => NOTICE_ARG,
    };
    log::warn!("shell host: after the panic, {arg}");
    if let Err(e) = start(arg) {
        log::warn!("shell host: could not start again: {e}");
    }
}

/// The process started with [`NOTICE_ARG`].
pub fn notice() {
    let log = crate::logfile::dir().map(|d| d.join(crate::logfile::DOCK_LOG).display().to_string()).unwrap_or_default();
    rf_win::single_instance::notice(
        "EasyShell",
        &format!("EasyShell closed again after an error, so it was not started once more.\n\nThe reason is in the log:\n{log}\n\nYou can start EasyShell again from the Start menu."),
    );
}

#[cfg(test)]
mod tests {
    use super::note;

    #[test]
    fn at_most_three_restarts_in_five_minutes() {
        let mut kept = String::new();
        for t in [100, 110, 120] {
            kept = note(&kept, t).unwrap();
        }
        assert!(note(&kept, 130).is_none());
        assert!(note(&kept, 401).is_some(), "the first one is more than five minutes old by now");
        assert!(note("not a number\n", 5).is_some());
    }
}
