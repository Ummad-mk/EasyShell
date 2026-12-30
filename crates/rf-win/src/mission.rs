//! EasyMission: macOS Mission Control-style overview for open windows and virtual desktops.
//!
//! Includes:
//! - Virtual desktop Spaces strip (up to 16 Desktop Spaces) with `+ New Space`.
//! - Window clustering by application (`group_windows_by_app`) and individual spread.
//! - Modes: `Overview`, `AppExpose` (active app's windows), and `ShowDesktop`.
//! - Mission Control settings matching macOS System Settings > Desktop & Dock > Mission Control.

use serde::{Deserialize, Serialize};

use crate::switcher::SwitchItem;

/// Maximum virtual desktop Spaces supported in the Mission Control strip (matching macOS).
pub const MAX_SPACES: usize = 16;

/// Mission Control settings mirroring macOS Desktop & Dock > Mission Control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissionSettings {
    pub auto_rearrange_spaces: bool,
    pub switch_space_on_app_activate: bool,
    pub group_windows_by_app: bool,
    pub displays_have_separate_spaces: bool,
    /// Intercept `Win+Tab` (and Windows Precision Touchpad 3-finger swipe up) to open EasyMission.
    #[serde(default = "default_true")]
    pub win_tab_replace: bool,
}

fn default_true() -> bool {
    true
}

impl Default for MissionSettings {
    fn default() -> Self {
        Self {
            auto_rearrange_spaces: false,
            switch_space_on_app_activate: true,
            group_windows_by_app: true,
            displays_have_separate_spaces: true,
            win_tab_replace: true,
        }
    }
}

/// Active Mission Control view mode.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum MissionMode {
    #[default]
    Overview,
    AppExpose { app_group: String },
    ShowDesktop,
}

/// A cluster of windows belonging to the same application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppCluster {
    pub group: String,
    pub label: String,
    pub windows: Vec<SwitchItem>,
}

/// A virtual desktop entry shown in the EasyMission strip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissionDesktop {
    pub index: usize,
    pub name: String,
    pub active: bool,
    pub window_count: usize,
}

/// Overview buckets for an EasyMission snapshot.
#[derive(Clone, Debug, Default)]
pub struct MissionSnapshot {
    pub desktops: Vec<MissionDesktop>,
    pub current_windows: Vec<SwitchItem>,
    pub minimized_windows: Vec<SwitchItem>,
    pub other_desktop_windows: Vec<SwitchItem>,
}

/// Builds a [`MissionSnapshot`] from a window listing (from `switcher::list`).
pub fn build_snapshot(items: Vec<SwitchItem>, active_desktop_index: usize, desktop_names: &[String]) -> MissionSnapshot {
    let mut current_windows = Vec::new();
    let mut minimized_windows = Vec::new();
    let mut other_desktop_windows = Vec::new();

    for item in items {
        if item.other_desktop {
            other_desktop_windows.push(item);
        } else if item.minimized {
            minimized_windows.push(item);
        } else {
            current_windows.push(item);
        }
    }

    let count = desktop_names.len().clamp(1, MAX_SPACES);
    let active = active_desktop_index.min(count - 1);
    let desktops = (0..count)
        .map(|i| {
            let name = desktop_names
                .get(i)
                .filter(|s| !s.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| format!("Desktop {}", i + 1));
            let window_count = if i == active {
                current_windows.len() + minimized_windows.len()
            } else if i == (active + 1) % count {
                other_desktop_windows.len()
            } else {
                0
            };
            MissionDesktop {
                index: i,
                name,
                active: i == active,
                window_count,
            }
        })
        .collect();

    MissionSnapshot {
        desktops,
        current_windows,
        minimized_windows,
        other_desktop_windows,
    }
}

/// Clusters windows by application group while preserving recency order.
pub fn cluster_by_app(windows: Vec<SwitchItem>) -> Vec<AppCluster> {
    let mut clusters: Vec<AppCluster> = Vec::new();
    for w in windows {
        let label = w
            .exe
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or(&w.group)
            .to_string();
        if let Some(c) = clusters.iter_mut().find(|c| c.group == w.group) {
            c.windows.push(w);
        } else {
            clusters.push(AppCluster { group: w.group.clone(), label, windows: vec![w] });
        }
    }
    clusters
}

/// Filters windows down to a single application for App Exposé mode.
pub fn filter_expose(windows: Vec<SwitchItem>, app_group: &str) -> Vec<SwitchItem> {
    windows.into_iter().filter(|w| w.group == app_group).collect()
}

/// Computes a balanced `(columns, rows)` grid for displaying `count` overview cards.
pub fn grid_dimensions(count: usize, max_cols: usize) -> (usize, usize) {
    if count == 0 {
        return (0, 0);
    }
    let cap = max_cols.max(1);
    let ideal = (count as f32).sqrt().ceil() as usize;
    let cols = ideal.clamp(1, cap).min(count);
    let rows = count.div_ceil(cols);
    (cols, rows)
}

/// Computes non-overlapping centered card rectangles for the full-screen Mission Control spread canvas.
/// Returns logical coordinates `(x, y, width, height)` inside an overlay of size `(area_w, area_h)` below `top_bar_h`.
pub fn spread_layout(count: usize, area_w: f32, area_h: f32, top_bar_h: f32) -> Vec<(f32, f32, f32, f32)> {
    if count == 0 {
        return Vec::new();
    }
    let pad_x = 40.0;
    let pad_y = 28.0;
    let gap = 24.0;
    let avail_w = (area_w - pad_x * 2.0).max(120.0);
    let avail_h = (area_h - top_bar_h - pad_y * 2.0).max(120.0);
    let (cols, rows) = grid_dimensions(count, 4);
    let max_card_w = ((avail_w - gap * (cols.saturating_sub(1)) as f32) / cols as f32).clamp(160.0, 460.0);
    let max_card_h = ((avail_h - gap * (rows.saturating_sub(1)) as f32) / rows as f32).clamp(120.0, 310.0);
    // Target ~16:10 Tahoe preview aspect ratio while staying inside available grid bounds.
    let (card_w, card_h) = if max_card_w / max_card_h > 1.6 {
        (max_card_h * 1.6, max_card_h)
    } else {
        (max_card_w, max_card_w / 1.6)
    };
    let grid_h = rows as f32 * card_h + (rows.saturating_sub(1)) as f32 * gap;
    let start_y = top_bar_h + pad_y + ((avail_h - grid_h) / 2.0).max(0.0);

    let mut out = Vec::with_capacity(count);
    for row in 0..rows {
        let row_start = row * cols;
        let row_items = (count - row_start).min(cols);
        let row_w = row_items as f32 * card_w + (row_items.saturating_sub(1)) as f32 * gap;
        let start_x = pad_x + ((avail_w - row_w) / 2.0).max(0.0);
        for c in 0..row_items {
            out.push((
                start_x + c as f32 * (card_w + gap),
                start_y + row as f32 * (card_h + gap),
                card_w,
                card_h,
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_item(hwnd: isize, group: &str, minimized: bool, other_desktop: bool) -> SwitchItem {
        SwitchItem {
            hwnd,
            title: format!("Win {hwnd}"),
            pid: hwnd as u32,
            exe: None,
            app_id: None,
            group: group.into(),
            minimized,
            suspended: false,
            other_desktop,
        }
    }

    #[test]
    fn snapshot_buckets_windows_and_counts_desktops() {
        let items = vec![
            fake_item(1, "code", false, false),
            fake_item(2, "code", true, false),
            fake_item(3, "chrome", false, true),
        ];
        let snap = build_snapshot(items, 0, &["Work".into(), "Focus".into()]);
        assert_eq!(snap.current_windows.len(), 1);
        assert_eq!(snap.minimized_windows.len(), 1);
        assert_eq!(snap.other_desktop_windows.len(), 1);
        assert_eq!(snap.desktops.len(), 2);
        assert!(snap.desktops[0].active);
        assert_eq!(snap.desktops[0].window_count, 2);
        assert_eq!(snap.desktops[1].name, "Focus");
        assert_eq!(snap.desktops[1].window_count, 1);
    }

    #[test]
    fn clusters_by_app_and_filters_expose() {
        let items = vec![
            fake_item(1, "code", false, false),
            fake_item(2, "chrome", false, false),
            fake_item(3, "code", false, false),
        ];
        let clusters = cluster_by_app(items.clone());
        assert_eq!(clusters.len(), 2);
        assert_eq!(clusters[0].group, "code");
        assert_eq!(clusters[0].windows.len(), 2);
        assert_eq!(filter_expose(items, "chrome").len(), 1);
    }

    #[test]
    fn grid_dimensions_handles_empty_and_caps_columns() {
        assert_eq!(grid_dimensions(0, 4), (0, 0));
        assert_eq!(grid_dimensions(1, 4), (1, 1));
        assert_eq!(grid_dimensions(4, 4), (2, 2));
        assert_eq!(grid_dimensions(9, 4), (3, 3));
        assert_eq!(grid_dimensions(25, 4), (4, 7));
    }

    #[test]
    fn caps_spaces_at_macos_max_16() {
        let many: Vec<String> = (1..=25).map(|i| format!("Space {i}")).collect();
        let snap = build_snapshot(vec![], 20, &many);
        assert_eq!(snap.desktops.len(), MAX_SPACES);
        assert!(snap.desktops[MAX_SPACES - 1].active);
    }
}
