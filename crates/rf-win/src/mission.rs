//! EasyMission: overview model for open windows and virtual desktops.
//!
//! Pure-core data structures and grouping/layout helpers built on top of [`crate::switcher::SwitchItem`],
//! allowing EasyShell to present a Mission Control-style overview of current-desktop windows,
//! minimized windows, and windows placed on other virtual desktops.

use serde::{Deserialize, Serialize};

use crate::switcher::SwitchItem;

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

/// Builds an [`MissionSnapshot`] from a window listing (from `switcher::list`).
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

    let count = desktop_names.len().max(1);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_item(hwnd: isize, minimized: bool, other_desktop: bool) -> SwitchItem {
        SwitchItem {
            hwnd,
            title: format!("Win {hwnd}"),
            pid: hwnd as u32,
            exe: None,
            app_id: None,
            group: format!("app-{hwnd}"),
            minimized,
            suspended: false,
            other_desktop,
        }
    }

    #[test]
    fn snapshot_buckets_windows_and_counts_desktops() {
        let items = vec![
            fake_item(1, false, false),
            fake_item(2, true, false),
            fake_item(3, false, true),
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
    fn grid_dimensions_handles_empty_and_caps_columns() {
        assert_eq!(grid_dimensions(0, 4), (0, 0));
        assert_eq!(grid_dimensions(1, 4), (1, 1));
        assert_eq!(grid_dimensions(4, 4), (2, 2));
        assert_eq!(grid_dimensions(9, 4), (3, 3));
        assert_eq!(grid_dimensions(25, 4), (4, 7));
    }
}
