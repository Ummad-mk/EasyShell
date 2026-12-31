//! Lightweight watcher helpers for surfacing newly completed Downloads in EasyIsland.
//! Skips temporary browser partials (`.crdownload`, `.part`, `.tmp`, `.opdownload`) and flags
//! executables as reveal-only so users never accidentally launch an untrusted binary in one click.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletedDownload {
    pub path: PathBuf,
    pub file_name: String,
    pub size_bytes: u64,
    pub is_executable: bool,
}

const TEMP_EXTS: &[&str] = &["crdownload", "part", "partial", "tmp", "opdownload", "download"];
const EXEC_EXTS: &[&str] = &["exe", "msi", "msix", "bat", "cmd", "ps1", "vbs", "scr", "hta", "lnk", "reg"];

pub fn is_partial_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if name.is_empty() || name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini") {
        return true;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| TEMP_EXTS.iter().any(|t| e.eq_ignore_ascii_case(t)))
}

pub fn is_executable_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXEC_EXTS.iter().any(|t| e.eq_ignore_ascii_case(t)))
}

/// Returns the user's Downloads folder if available.
pub fn downloads_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")?;
    let p = PathBuf::from(home).join("Downloads");
    p.is_dir().then_some(p)
}

/// Pure snapshot diff helper: returns newly completed non-partial files modified recently.
pub fn detect_new_downloads(dir: &Path, seen: &mut HashSet<PathBuf>, max_age: Duration) -> Vec<CompletedDownload> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let now = SystemTime::now();
    let mut found = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() || is_partial_file(&path) || seen.contains(&path) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let recent = meta
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .is_some_and(|age| age <= max_age);
        seen.insert(path.clone());
        if recent && meta.len() > 0 {
            let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("Download").to_string();
            found.push(CompletedDownload {
                is_executable: is_executable_file(&path),
                path,
                file_name,
                size_bytes: meta.len(),
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_partials_and_flags_executables() {
        assert!(is_partial_file(Path::new("file.zip.crdownload")));
        assert!(is_partial_file(Path::new("video.mp4.part")));
        assert!(is_partial_file(Path::new("desktop.ini")));
        assert!(!is_partial_file(Path::new("report.pdf")));
        assert!(is_executable_file(Path::new("installer.exe")));
        assert!(is_executable_file(Path::new("setup.MSI")));
        assert!(!is_executable_file(Path::new("photo.png")));
    }
}
