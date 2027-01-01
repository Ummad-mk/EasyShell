//! Safe native-argument launcher for opening folders and revealing files in EasyFiles,
//! with Explorer fallback when EasyFiles is not installed.
//!
//! Security rules (EasySystem plan):
//! - Never invokes a shell (`cmd.exe`) or builds quoted command strings.
//! - Never searches the current working directory.
//! - Resolves EasyFiles from `%LOCALAPPDATA%\EasySystem\inventory.json` (read-only) or
//!   `%LOCALAPPDATA%\Programs\EasyFiles\easyfiles.exe` only.
//! - Never executes received or selected files; only opens directories or reveals items.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchTarget {
    EasyFiles,
    Explorer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchAction {
    OpenFolder,
    RevealFile,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchOutcome {
    pub target: LaunchTarget,
    pub action: LaunchAction,
    pub executable: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchError {
    NotFound(PathBuf),
    NotDirectory(PathBuf),
    Io(String),
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(p) => write!(f, "path does not exist: {}", p.display()),
            Self::NotDirectory(p) => write!(f, "path is not a directory: {}", p.display()),
            Self::Io(msg) => write!(f, "failed to launch file manager: {msg}"),
        }
    }
}

impl std::error::Error for LaunchError {}

#[derive(Deserialize)]
struct SuiteInventory {
    components: std::collections::HashMap<String, InventoryComponent>,
}

#[derive(Deserialize)]
struct InventoryComponent {
    install_dir: String,
    executable: String,
}

/// Resolves an EasyFiles executable from an optional suite inventory JSON file.
pub fn easyfiles_from_inventory(inventory_path: &Path) -> Option<PathBuf> {
    let raw = std::fs::read_to_string(inventory_path).ok()?;
    let inv: SuiteInventory = serde_json::from_str(&raw).ok()?;
    let entry = inv.components.get("easyfiles")?;
    if !entry.executable.eq_ignore_ascii_case("easyfiles.exe") {
        return None;
    }
    let candidate = Path::new(&entry.install_dir).join(&entry.executable);
    candidate.is_file().then_some(candidate)
}

/// Finds a trusted installed `easyfiles.exe`, preferring the suite inventory over the
/// standard per-user installation path. Never searches the current directory.
pub fn find_easyfiles() -> Option<PathBuf> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    let inventory = local.join("EasySystem").join("inventory.json");
    if let Some(found) = easyfiles_from_inventory(&inventory) {
        return Some(found);
    }
    let standard = local.join("Programs").join("EasyFiles").join("easyfiles.exe");
    standard.is_file().then_some(standard)
}

/// Returns the native argv list for opening a folder in `easyfiles.exe`.
pub fn build_open_folder_args(path: &Path) -> Vec<OsString> {
    vec![path.as_os_str().to_os_string()]
}

/// Returns the native argv list for revealing a file in `easyfiles.exe`.
pub fn build_reveal_file_args(path: &Path) -> Vec<OsString> {
    vec![OsString::from("--select"), path.as_os_str().to_os_string()]
}

/// Returns the native Explorer `/select,<path>` argument string used when EasyFiles is absent.
pub fn build_explorer_reveal_arg(path: &Path) -> OsString {
    let mut arg = OsString::from("/select,");
    arg.push(path.as_os_str());
    arg
}

/// Returns the native Explorer executable path (`%WINDIR%\explorer.exe`).
pub fn explorer_exe() -> PathBuf {
    let windir = std::env::var_os("WINDIR")
        .or_else(|| std::env::var_os("SystemRoot"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    windir.join("explorer.exe")
}

/// Opens an existing folder in EasyFiles, falling back to Windows Explorer if absent.
pub fn open_folder(path: &Path) -> Result<LaunchOutcome, LaunchError> {
    open_folder_with(path, find_easyfiles())
}

/// Reveals an existing file or folder in EasyFiles (`--select`), falling back to Explorer.
pub fn reveal_file(path: &Path) -> Result<LaunchOutcome, LaunchError> {
    reveal_file_with(path, find_easyfiles())
}

fn open_folder_with(path: &Path, easyfiles: Option<PathBuf>) -> Result<LaunchOutcome, LaunchError> {
    if !path.exists() {
        return Err(LaunchError::NotFound(path.to_path_buf()));
    }
    if !path.is_dir() {
        return Err(LaunchError::NotDirectory(path.to_path_buf()));
    }
    if let Some(exe) = easyfiles {
        Command::new(&exe)
            .args(build_open_folder_args(path))
            .spawn()
            .map_err(|e| LaunchError::Io(e.to_string()))?;
        return Ok(LaunchOutcome {
            target: LaunchTarget::EasyFiles,
            action: LaunchAction::OpenFolder,
            executable: exe,
        });
    }
    let exe = explorer_exe();
    Command::new(&exe)
        .arg(path)
        .spawn()
        .map_err(|e| LaunchError::Io(e.to_string()))?;
    Ok(LaunchOutcome {
        target: LaunchTarget::Explorer,
        action: LaunchAction::OpenFolder,
        executable: exe,
    })
}

fn reveal_file_with(path: &Path, easyfiles: Option<PathBuf>) -> Result<LaunchOutcome, LaunchError> {
    if !path.exists() {
        return Err(LaunchError::NotFound(path.to_path_buf()));
    }
    if let Some(exe) = easyfiles {
        Command::new(&exe)
            .args(build_reveal_file_args(path))
            .spawn()
            .map_err(|e| LaunchError::Io(e.to_string()))?;
        return Ok(LaunchOutcome {
            target: LaunchTarget::EasyFiles,
            action: LaunchAction::RevealFile,
            executable: exe,
        });
    }
    let exe = explorer_exe();
    Command::new(&exe)
        .arg(build_explorer_reveal_arg(path))
        .spawn()
        .map_err(|e| LaunchError::Io(e.to_string()))?;
    Ok(LaunchOutcome {
        target: LaunchTarget::Explorer,
        action: LaunchAction::RevealFile,
        executable: exe,
    })
}

/// Returns the user's Downloads folder if it exists.
pub fn default_downloads_dir() -> Option<PathBuf> {
    let profile = PathBuf::from(std::env::var_os("USERPROFILE")?);
    let downloads = profile.join("Downloads");
    downloads.is_dir().then_some(downloads)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_preserve_spaces_unicode_and_special_chars() {
        let p = Path::new(r"C:\Users\Alice Dev\Café & résumé 東京\report '1'.pdf");
        assert_eq!(build_open_folder_args(p), vec![OsString::from(p.as_os_str())]);
        assert_eq!(
            build_reveal_file_args(p),
            vec![OsString::from("--select"), OsString::from(p.as_os_str())]
        );
        assert_eq!(
            build_explorer_reveal_arg(p),
            OsString::from(r"/select,C:\Users\Alice Dev\Café & résumé 東京\report '1'.pdf")
        );
    }

    #[test]
    fn missing_and_non_dir_paths_fail_cleanly() {
        let missing = Path::new(r"C:\definitely-nonexistent-easysystem-path-99999");
        assert!(matches!(open_folder_with(missing, None), Err(LaunchError::NotFound(_))));
        assert!(matches!(reveal_file_with(missing, None), Err(LaunchError::NotFound(_))));

        let dir = std::env::temp_dir().join(format!("easysystem-launch-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("note.txt");
        std::fs::write(&file, b"ok").unwrap();
        assert!(matches!(open_folder_with(&file, None), Err(LaunchError::NotDirectory(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inventory_rejects_unexpected_executable_name() {
        let dir = std::env::temp_dir().join(format!("easysystem-inv-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let fake_exe = dir.join("easyfiles.exe");
        let bad_exe = dir.join("cmd.exe");
        std::fs::write(&fake_exe, b"bin").unwrap();
        std::fs::write(&bad_exe, b"bin").unwrap();

        let good_inv = dir.join("good.json");
        std::fs::write(
            &good_inv,
            format!(
                r#"{{"components":{{"easyfiles":{{"install_dir":{},"executable":"easyfiles.exe"}}}}}}"#,
                serde_json::to_string(&dir.to_string_lossy()).unwrap()
            ),
        )
        .unwrap();
        assert_eq!(easyfiles_from_inventory(&good_inv), Some(fake_exe));

        let bad_inv = dir.join("bad.json");
        std::fs::write(
            &bad_inv,
            format!(
                r#"{{"components":{{"easyfiles":{{"install_dir":{},"executable":"cmd.exe"}}}}}}"#,
                serde_json::to_string(&dir.to_string_lossy()).unwrap()
            ),
        )
        .unwrap();
        assert_eq!(easyfiles_from_inventory(&bad_inv), None);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
