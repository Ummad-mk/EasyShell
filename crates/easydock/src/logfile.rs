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
    let mut builder = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"));
    if let Some(dir) = dir() {
        builder.target(env_logger::Target::Pipe(Box::new(Tee::open(dir.join(name), MAX_BYTES))));
    }
    if builder.try_init().is_ok() {
        log::info!("EasyShell {} started (process {})", env!("CARGO_PKG_VERSION"), std::process::id());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
