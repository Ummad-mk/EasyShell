//! Shared EasySystem suite preferences (`%LOCALAPPDATA%\EasySystem\settings.json`).
//!
//! Implements the Phase 5 `settings-v1` contract:
//! - Schema version + monotonic `revision`.
//! - Atomic write (`.tmp` → target) with last-good `.bak` recovery.
//! - Preserves unknown fields so newer Hub versions never lose data on older readers.
//! - Future `schema_version > SUPPORTED_SCHEMA_VERSION` opens read-only (refuses overwrite).
//! - `remote_browsing` stays locked `false` for EasySystem 1.0.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const SUPPORTED_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SuiteThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SuiteDensity {
    Compact,
    #[default]
    Comfortable,
    Spacious,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuiteThemePrefs {
    #[serde(default)]
    pub sync_enabled: bool,
    #[serde(default)]
    pub mode: SuiteThemeMode,
    #[serde(default)]
    pub accent: String,
    #[serde(default)]
    pub density: SuiteDensity,
    #[serde(default)]
    pub reduced_motion: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for SuiteThemePrefs {
    fn default() -> Self {
        Self {
            sync_enabled: false,
            mode: SuiteThemeMode::System,
            accent: String::new(),
            density: SuiteDensity::Comfortable,
            reduced_motion: false,
            extra: Map::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuiteFeatureFlags {
    #[serde(default = "default_true")]
    pub suite_integration: bool,
    #[serde(default = "default_true")]
    pub device_actions: bool,
    #[serde(default)]
    pub clipboard_sharing: bool,
    /// Post-1.0 only: always kept `false` by 1.0 Hub writes.
    #[serde(default)]
    pub remote_browsing: bool,
    #[serde(default)]
    pub theme_sync: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn default_true() -> bool {
    true
}

impl Default for SuiteFeatureFlags {
    fn default() -> Self {
        Self {
            suite_integration: true,
            device_actions: true,
            clipboard_sharing: false,
            remote_browsing: false,
            theme_sync: false,
            extra: Map::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuiteSettings {
    pub schema_version: u32,
    pub revision: u64,
    #[serde(default)]
    pub theme: SuiteThemePrefs,
    #[serde(default)]
    pub features: SuiteFeatureFlags,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for SuiteSettings {
    fn default() -> Self {
        Self {
            schema_version: SUPPORTED_SCHEMA_VERSION,
            revision: 0,
            theme: SuiteThemePrefs::default(),
            features: SuiteFeatureFlags::default(),
            extra: Map::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedSuiteSettings {
    pub settings: SuiteSettings,
    pub read_only: bool,
    pub recovered_from_backup: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsError {
    FutureSchema(u32),
    Io(String),
    Codec(String),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FutureSchema(v) => write!(f, "settings schema v{v} is newer than supported v{SUPPORTED_SCHEMA_VERSION} (read-only)"),
            Self::Io(e) => write!(f, "settings io error: {e}"),
            Self::Codec(e) => write!(f, "settings parse error: {e}"),
        }
    }
}

impl std::error::Error for SettingsError {}

/// Default path: `%LOCALAPPDATA%\EasySystem\settings.json`.
pub fn default_path() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(local).join("EasySystem").join("settings.json"))
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bak");
    path.with_file_name(name)
}

fn temp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

/// Loads suite settings without writing anything to disk.
/// Falls back to `.bak` if `settings.json` is corrupt, and flags future schemas read-only.
pub fn load_from(path: &Path) -> LoadedSuiteSettings {
    if let Ok(raw) = std::fs::read_to_string(path)
        && let Ok(parsed) = serde_json::from_str::<SuiteSettings>(&raw)
    {
        return LoadedSuiteSettings {
            read_only: parsed.schema_version > SUPPORTED_SCHEMA_VERSION,
            settings: parsed,
            recovered_from_backup: false,
        };
    }

    let bak = backup_path(path);
    if let Ok(raw) = std::fs::read_to_string(&bak)
        && let Ok(parsed) = serde_json::from_str::<SuiteSettings>(&raw)
    {
        return LoadedSuiteSettings {
            read_only: parsed.schema_version > SUPPORTED_SCHEMA_VERSION,
            settings: parsed,
            recovered_from_backup: true,
        };
    }

    LoadedSuiteSettings {
        settings: SuiteSettings::default(),
        read_only: false,
        recovered_from_backup: false,
    }
}

/// Atomically persists settings, incrementing `revision` and keeping a `.bak` copy of the
/// previous valid file. Refuses to overwrite future schema versions.
pub fn save_to(path: &Path, settings: &mut SuiteSettings) -> Result<(), SettingsError> {
    if settings.schema_version > SUPPORTED_SCHEMA_VERSION {
        return Err(SettingsError::FutureSchema(settings.schema_version));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| SettingsError::Io(e.to_string()))?;
    }
    settings.schema_version = SUPPORTED_SCHEMA_VERSION;
    settings.features.remote_browsing = false;
    settings.revision = settings.revision.saturating_add(1);

    let json = serde_json::to_string_pretty(settings).map_err(|e| SettingsError::Codec(e.to_string()))?;
    let tmp = temp_path(path);
    std::fs::write(&tmp, json).map_err(|e| SettingsError::Io(e.to_string()))?;

    // Preserve previous valid file as .bak before replacing.
    if path.is_file()
        && let Ok(prev) = std::fs::read_to_string(path)
        && serde_json::from_str::<SuiteSettings>(&prev).is_ok()
    {
        let _ = std::fs::copy(path, backup_path(path));
    }

    std::fs::rename(&tmp, path).map_err(|e| SettingsError::Io(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_preserves_unknown_fields_and_bumps_revision() {
        let dir = std::env::temp_dir().join(format!("easysystem-prefs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");

        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            &path,
            r#"{"schema_version":1,"revision":3,"future_flag":"keep-me","theme":{"sync_enabled":true,"mode":"dark","custom_key":42}}"#,
        )
        .unwrap();

        let mut loaded = load_from(&path);
        assert!(!loaded.read_only);
        assert_eq!(loaded.settings.revision, 3);
        assert!(loaded.settings.theme.sync_enabled);
        assert_eq!(loaded.settings.theme.mode, SuiteThemeMode::Dark);

        loaded.settings.features.remote_browsing = true;
        loaded.settings.features.clipboard_sharing = true;
        save_to(&path, &mut loaded.settings).unwrap();
        assert_eq!(loaded.settings.revision, 4);
        assert!(!loaded.settings.features.remote_browsing);

        let reloaded = load_from(&path);
        assert_eq!(reloaded.settings.revision, 4);
        assert!(reloaded.settings.features.clipboard_sharing);
        assert_eq!(reloaded.settings.extra.get("future_flag"), Some(&Value::String("keep-me".into())));
        assert_eq!(reloaded.settings.theme.extra.get("custom_key"), Some(&Value::Number(42.into())));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recovers_from_backup_and_locks_future_schema_read_only() {
        let dir = std::env::temp_dir().join(format!("easysystem-prefs-bak-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");

        let mut s = SuiteSettings::default();
        s.theme.mode = SuiteThemeMode::Light;
        save_to(&path, &mut s).unwrap();
        // Second save creates .bak with revision 1.
        s.theme.mode = SuiteThemeMode::Dark;
        save_to(&path, &mut s).unwrap();

        // Corrupt primary file -> recovers valid .bak.
        std::fs::write(&path, "{broken json").unwrap();
        let rec = load_from(&path);
        assert!(rec.recovered_from_backup);
        assert_eq!(rec.settings.theme.mode, SuiteThemeMode::Light);

        // Future schema -> read-only and refuses overwrite.
        std::fs::write(&path, r#"{"schema_version":99,"revision":10}"#).unwrap();
        let mut fut = load_from(&path);
        assert!(fut.read_only);
        assert!(matches!(save_to(&path, &mut fut.settings), Err(SettingsError::FutureSchema(99))));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
