//! EasyFiles global search integration (configurable `Alt+Space` shortcut with native fallback).

use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};

/// Configuration for the configurable global EasyFiles search shortcut.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EasyFilesSearchConfig {
    /// Whether EasyShell intercepts the configured shortcut for search.
    pub enabled: bool,
    /// Keep the native Windows shortcut behavior intact when enabled is false or toggled off.
    pub preserve_native_shortcut: bool,
    /// Configurable chord string (defaults to `"Alt+Space"`).
    pub hotkey: String,
    /// Optional explicit path to `EasyFiles.exe` (overrides automatic discovery).
    #[serde(default)]
    pub easyfiles_exe_override: Option<PathBuf>,
}

impl Default for EasyFilesSearchConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            preserve_native_shortcut: true,
            hotkey: "Alt+Space".to_string(),
            easyfiles_exe_override: None,
        }
    }
}

/// Resolution of what should happen when the search shortcut fires.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchDispatch {
    PassThroughNative,
    LaunchEasyFiles { exe: PathBuf, args: Vec<String> },
    OpenBuiltInSearch,
}

/// Resolves the EasyFiles executable from an explicit override or sibling EasySystem directory.
pub fn locate_easyfiles_exe(cfg: &EasyFilesSearchConfig, current_exe_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = &cfg.easyfiles_exe_override
        && p.is_file()
    {
        return Some(p.clone());
    }
    if let Some(dir) = current_exe_dir {
        let candidates = [
            dir.join("EasyFiles.exe"),
            dir.join("..").join("EasyFiles").join("EasyFiles.exe"),
        ];
        for c in candidates {
            if c.is_file() {
                return Some(c);
            }
        }
    }
    None
}

/// Decides how to handle the global `Alt+Space` press without breaking native shortcuts.
pub fn resolve_dispatch(cfg: &EasyFilesSearchConfig, easyfiles_exe: Option<PathBuf>) -> SearchDispatch {
    if !cfg.enabled {
        return SearchDispatch::PassThroughNative;
    }
    if let Some(exe) = easyfiles_exe {
        return SearchDispatch::LaunchEasyFiles {
            exe,
            args: vec!["--search".to_string()],
        };
    }
    if cfg.preserve_native_shortcut {
        SearchDispatch::OpenBuiltInSearch
    } else {
        SearchDispatch::PassThroughNative
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_preserves_native_shortcut() {
        let cfg = EasyFilesSearchConfig::default();
        assert_eq!(cfg.hotkey, "Alt+Space");
        assert!(!cfg.enabled);
        assert!(cfg.preserve_native_shortcut);
        assert_eq!(resolve_dispatch(&cfg, None), SearchDispatch::PassThroughNative);
    }

    #[test]
    fn enabled_config_prefers_easyfiles_and_falls_back_to_builtin_search() {
        let cfg = EasyFilesSearchConfig { enabled: true, ..Default::default() };
        let exe = PathBuf::from("D:\\EasySystem\\EasyFiles\\EasyFiles.exe");
        assert_eq!(
            resolve_dispatch(&cfg, Some(exe.clone())),
            SearchDispatch::LaunchEasyFiles { exe, args: vec!["--search".into()] }
        );
        assert_eq!(resolve_dispatch(&cfg, None), SearchDispatch::OpenBuiltInSearch);
    }
}
