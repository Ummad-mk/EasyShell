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

const TEMP_EXTS: &[&str] = &["crdownload", "part", "partial", "tmp", "opdownload", "download", "ecpart"];
const EXEC_EXTS: &[&str] = &["exe", "msi", "msix", "bat", "cmd", "ps1", "vbs", "scr", "hta", "lnk", "reg"];

/// Returns `true` when `path` resides inside an EasyConnect staging directory (`.easyconnect-staging-*`).
pub fn is_easyconnect_staging(path: &Path) -> bool {
    path.components().any(|c| {
        c.as_os_str()
            .to_str()
            .is_some_and(|s| s.to_ascii_lowercase().starts_with(".easyconnect-staging-"))
    })
}

/// Filters newly completed Downloads entries so files already announced by EasyConnect
/// (or staged inside `.easyconnect-staging-*`) do not trigger duplicate EasyIsland alerts.
pub fn filter_completed_against_connect(
    downloads: Vec<CompletedDownload>,
    connect_completed_names: &HashSet<String>,
) -> Vec<CompletedDownload> {
    downloads
        .into_iter()
        .filter(|d| {
            !is_easyconnect_staging(&d.path)
                && !connect_completed_names.contains(&d.file_name.to_ascii_lowercase())
        })
        .collect()
}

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

/// Event-driven candidate check: inspects ONLY the listed changed filenames in `dir` instead of scanning
/// the entire folder with `read_dir`. Returns `(completed, recheck_names)` where `recheck_names` are
/// newly created zero-byte non-partial files that should be stat'd once more after a brief settle delay.
pub fn detect_changed_downloads(
    dir: &Path,
    names: &[String],
    seen: &mut HashSet<PathBuf>,
    max_age: Duration,
) -> (Vec<CompletedDownload>, Vec<String>) {
    let now = SystemTime::now();
    let mut found = Vec::new();
    let mut recheck = Vec::new();
    let mut checked = HashSet::new();
    for name in names {
        if !checked.insert(name.as_str()) {
            continue;
        }
        let path = dir.join(name);
        if is_partial_file(&path) || seen.contains(&path) {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if !meta.is_file() {
            continue;
        }
        let recent = meta
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .is_some_and(|age| age <= max_age);
        if !recent {
            seen.insert(path);
            continue;
        }
        if meta.len() == 0 {
            recheck.push(name.clone());
            continue;
        }
        seen.insert(path.clone());
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("Download").to_string();
        found.push(CompletedDownload {
            is_executable: is_executable_file(&path),
            path,
            file_name,
            size_bytes: meta.len(),
        });
    }
    (found, recheck)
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

    #[test]
    fn candidate_check_ignores_partials_rechecks_zero_byte_and_dedups() {
        let dir = std::env::temp_dir().join(format!("rf-dl-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut seen = HashSet::new();

        // Browser partial file is ignored and not marked seen.
        let part = dir.join("installer.exe.crdownload");
        std::fs::write(&part, b"partial").unwrap();
        let (found, recheck) = detect_changed_downloads(&dir, &["installer.exe.crdownload".into()], &mut seen, Duration::from_secs(60));
        assert!(found.is_empty());
        assert!(recheck.is_empty());

        // Zero-byte placeholder asks for a delayed recheck without being lost in seen.
        let final_shot = dir.join("Screenshot 2026.png");
        std::fs::write(&final_shot, b"").unwrap();
        let (found, recheck) = detect_changed_downloads(&dir, &["Screenshot 2026.png".into()], &mut seen, Duration::from_secs(60));
        assert!(found.is_empty());
        assert_eq!(recheck, vec!["Screenshot 2026.png".to_string()]);

        // Once written, it fires once; duplicate modify notifications (e.g. Snipping Tool) are ignored.
        std::fs::write(&final_shot, b"pngdata").unwrap();
        let (found, recheck) = detect_changed_downloads(&dir, &["Screenshot 2026.png".into()], &mut seen, Duration::from_secs(60));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].file_name, "Screenshot 2026.png");
        assert!(!found[0].is_executable);
        assert!(recheck.is_empty());

        let (dup, recheck2) = detect_changed_downloads(&dir, &["Screenshot 2026.png".into()], &mut seen, Duration::from_secs(60));
        assert!(dup.is_empty());
        assert!(recheck2.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn suppresses_easyconnect_staging_and_completed_duplicates() {
        assert!(is_partial_file(Path::new("report.pdf.ecpart")));
        assert!(is_easyconnect_staging(Path::new(r"C:\Users\A\Downloads\.easyconnect-staging-tx1\report.pdf")));
        assert!(!is_easyconnect_staging(Path::new(r"C:\Users\A\Downloads\report.pdf")));

        let items = vec![
            CompletedDownload {
                path: PathBuf::from(r"C:\Users\A\Downloads\Report.pdf"),
                file_name: "Report.pdf".into(),
                size_bytes: 120,
                is_executable: false,
            },
            CompletedDownload {
                path: PathBuf::from(r"C:\Users\A\Downloads\.easyconnect-staging-tx2\secret.bin"),
                file_name: "secret.bin".into(),
                size_bytes: 64,
                is_executable: false,
            },
            CompletedDownload {
                path: PathBuf::from(r"C:\Users\A\Downloads\BrowserFile.txt"),
                file_name: "BrowserFile.txt".into(),
                size_bytes: 10,
                is_executable: false,
            },
        ];
        let mut connect_done = HashSet::new();
        connect_done.insert("report.pdf".to_string());
        let filtered = filter_completed_against_connect(items, &connect_done);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].file_name, "BrowserFile.txt");
    }
}
