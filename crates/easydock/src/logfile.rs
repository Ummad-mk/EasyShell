//! The log file. A release build has no console, so without this every warning and the line that says why the shell ended are lost.
//!
//! Each log line goes to stderr (as before) and to `rustyfiles.log` (the Hub: `hub.log`) in the app's local data folder. The file is
//! kept under about 1 MB: when it is full it becomes `<name>.old` and a new one is started.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const DOCK_LOG: &str = "rustyfiles.log";
pub const HUB_LOG: &str = "hub.log";
const MAX_BYTES: u64 = 1024 * 1024;

/// The folder the log files are in.
pub fn dir() -> Option<PathBuf> {
    crate::settings::local_data_dir()
}

/// Writes to the file and to stderr.
pub struct Tee {
    path: PathBuf,
    file: Option<File>,
    size: u64,
    max: u64,
}

impl Tee {
    pub fn open(path: PathBuf, max: u64) -> Self {
        let mut tee = Tee { path, file: None, size: 0, max };
        tee.reopen();
        tee
    }

    fn reopen(&mut self) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        self.file = OpenOptions::new().create(true).append(true).open(&self.path).ok();
        self.size = self.file.as_ref().and_then(|f| f.metadata().ok()).map_or(0, |m| m.len());
    }

    fn rotate(&mut self) {
        self.file = None;
        let _ = std::fs::rename(&self.path, old_of(&self.path));
        self.reopen();
    }
}

/// `rustyfiles.log` -> `rustyfiles.log.old`.
fn old_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".old");
    PathBuf::from(name)
}

impl Write for Tee {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        // (a release build has no stderr: that error is nobody's business)
        let _ = std::io::stderr().write_all(buf);
        if self.size > 0 && self.size + buf.len() as u64 > self.max {
            self.rotate();
        }
        if let Some(f) = self.file.as_mut()
            && f.write_all(buf).is_ok()
        {
            self.size += buf.len() as u64;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Some(f) = self.file.as_mut() {
            let _ = f.flush();
        }
        Ok(())
    }
}

/// Starts logging to stderr and to the file `name`. Does nothing when a logger is already set.
pub fn init(name: &str) {
    let diagnostics = std::env::var("EASYSPACE_DIAGNOSTICS")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"));
    let default_level = if diagnostics { "debug" } else { "info" };
    let mut builder = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(default_level));
    if let Some(dir) = dir() {
        builder.target(env_logger::Target::Pipe(Box::new(Tee::open(dir.join(name), MAX_BYTES))));
    }
    if builder.try_init().is_ok() {
        log::info!("EasySpace {} started (process {})", env!("CARGO_PKG_VERSION"), std::process::id());
    }
}

/// The last line of `text` that holds `needle`.
fn last_line<'a>(text: &'a str, needle: &str) -> Option<&'a str> {
    text.lines().rev().find(|l| l.contains(needle))
}

/// Takes the user's folder out of a line, so a pasted report does not carry their name.
fn anonymise(line: &str, profile: &str) -> String {
    if profile.is_empty() { line.to_string() } else { line.replace(profile, "%USERPROFILE%").replace(&profile.replace('\\', "/"), "%USERPROFILE%") }
}

fn windows_build() -> String {
    let read = || -> Option<String> {
        let key = windows_registry::LOCAL_MACHINE.open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion").ok()?;
        let build = key.get_string("CurrentBuildNumber").ok()?;
        let ubr = key.get_u32("UBR").map(|u| format!(".{u}")).unwrap_or_default();
        let name = key.get_string("DisplayVersion").unwrap_or_default();
        Some(format!("{name} build {build}{ubr}").trim().to_string())
    };
    read().unwrap_or_else(|| "unknown".into())
}

/// The report for a bug: version, Windows build, graphics card, the last time the shell ended and the last wake. Read from the dock's
/// log (and the one before it).
pub fn diagnostics() -> String {
    let logs = dir().map_or_else(String::new, |d| {
        let path = d.join(DOCK_LOG);
        let mut text = std::fs::read(old_of(&path)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        text.push_str(&std::fs::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default());
        text
    });
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    report(&logs, env!("CARGO_PKG_VERSION"), &windows_build(), &profile)
}

/// The last wake and the last crash the dock's log has, for the Hub's home page.
pub fn last_seen() -> (Option<String>, Option<String>) {
    let text = dir().and_then(|d| std::fs::read(d.join(DOCK_LOG)).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let pick = |needle: &str| last_line(&text, needle).map(|l| anonymise(l.trim(), &profile));
    (pick("resumed from OS sleep"), pick("panic:"))
}

fn report(log: &str, version: &str, windows: &str, profile: &str) -> String {
    let pick = |needle: &str| last_line(log, needle).map_or_else(|| "not in the log".to_string(), |l| anonymise(l.trim(), profile));
    format!(
        "EasySpace {version}\nWindows: {windows}\nGraphics: {}\nLast exit: {}\nLast panic: {}\nLast wake: {}\n",
        pick("Using GPU:"),
        pick("shell host exits:"),
        pick("panic:"),
        pick("resumed from OS sleep"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_takes_the_newest_lines_and_hides_the_user_folder() {
        let log = "[a] shell host exits: old\n[b] glass: resumed from OS sleep\n[c] shell host exits: a panic (C:\\Users\\Sam\\x.rs)\n";
        let r = report(log, "1.0", "build 1", r"C:\Users\Sam");
        assert!(r.contains("Last exit: [c] shell host exits: a panic (%USERPROFILE%\\x.rs)"), "{r}");
        assert!(r.contains("Last wake: [b]"), "{r}");
        assert!(r.contains("Graphics: not in the log"), "{r}");
        assert!(!r.contains("Sam"), "{r}");
    }

    #[test]
    fn lines_are_appended_and_a_full_file_becomes_old() {
        let dir = std::env::temp_dir().join(format!("easyshell-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("t.log");
        let mut tee = Tee::open(path.clone(), 16);
        tee.write_all(b"first line\n").unwrap();
        tee.write_all(b"second line\n").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second line\n");
        assert_eq!(std::fs::read(old_of(&path)).unwrap(), b"first line\n");
        // opened again, it goes on where it was
        drop(tee);
        let mut tee = Tee::open(path.clone(), 100);
        tee.write_all(b"third\n").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second line\nthird\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
