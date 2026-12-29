//! EasyConnect status contract for EasyPill and EasyBar.
//!
//! Zero-backend local JSON status file (`%LOCALAPPDATA%\EasySystem\connect_status.json`) written
//! by EasyConnect and read by EasyShell to surface transfer progress, device battery levels, and notifications.

use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};

/// Battery and connectivity summary for a paired device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectDeviceStatus {
    pub device_id: String,
    pub name: String,
    pub connected: bool,
    pub battery_percent: Option<u8>,
    pub charging: bool,
}

/// Active peer-to-peer file transfer shown in EasyPill / EasyBar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectTransfer {
    pub id: String,
    pub file_name: String,
    pub peer_name: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub outgoing: bool,
}

impl ConnectTransfer {
    pub fn progress_percent(&self) -> u8 {
        if self.bytes_total == 0 {
            return 0;
        }
        ((self.bytes_done.saturating_mul(100)) / self.bytes_total).min(100) as u8
    }
}

/// Lightweight notification relayed from a paired device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectNotification {
    pub id: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub unix_secs: u64,
}

/// Full local EasyConnect snapshot consumed by EasyPill and EasyBar.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EasyConnectSnapshot {
    pub updated_unix_secs: u64,
    #[serde(default)]
    pub devices: Vec<ConnectDeviceStatus>,
    #[serde(default)]
    pub transfers: Vec<ConnectTransfer>,
    #[serde(default)]
    pub notifications: Vec<ConnectNotification>,
}

impl EasyConnectSnapshot {
    /// Returns `true` when the snapshot is older than `max_age_secs`.
    pub fn is_stale(&self, now_secs: u64, max_age_secs: u64) -> bool {
        now_secs.saturating_sub(self.updated_unix_secs) > max_age_secs
    }

    /// Formats a compact status label suitable for EasyPill or EasyBar, or `None` when idle.
    pub fn pill_summary(&self) -> Option<String> {
        if let Some(t) = self.transfers.first() {
            let dir = if t.outgoing { "↑" } else { "↓" };
            return Some(format!("{dir} {} {}%", t.file_name, t.progress_percent()));
        }
        if let Some(d) = self.devices.iter().find(|d| d.connected) {
            if let Some(pct) = d.battery_percent {
                let bolt = if d.charging { "⚡" } else { "" };
                return Some(format!("{} {pct}%{bolt}", d.name));
            }
            return Some(d.name.clone());
        }
        None
    }

    pub fn load_from_path(path: &Path) -> std::io::Result<Self> {
        let bytes = std::fs::read(path)?;
        serde_json::from_slice(&bytes)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }
}

/// Default local status file shared between EasyConnect and EasyShell.
pub fn default_status_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("EasySystem").join("connect_status.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_summary_prefers_active_transfer_then_device_battery() {
        let mut snap = EasyConnectSnapshot {
            updated_unix_secs: 100,
            devices: vec![ConnectDeviceStatus {
                device_id: "phone-1".into(),
                name: "Pixel".into(),
                connected: true,
                battery_percent: Some(82),
                charging: true,
            }],
            transfers: vec![],
            notifications: vec![],
        };
        assert_eq!(snap.pill_summary().as_deref(), Some("Pixel 82%⚡"));

        snap.transfers.push(ConnectTransfer {
            id: "tx-1".into(),
            file_name: "notes.pdf".into(),
            peer_name: "Pixel".into(),
            bytes_done: 50,
            bytes_total: 200,
            outgoing: true,
        });
        assert_eq!(snap.pill_summary().as_deref(), Some("↑ notes.pdf 25%"));
        assert!(!snap.is_stale(120, 30));
        assert!(snap.is_stale(200, 30));
    }
}
