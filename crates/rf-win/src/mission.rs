//! EasyMission: macOS Mission Control-style overview for open windows and virtual desktops.
//!
//! Includes:
//! - Virtual desktop Spaces strip (up to 16 Desktop Spaces) with `+ New Space`.
//! - Window clustering by application (`group_windows_by_app`) and individual spread.
//! - Modes: `Overview`, `AppExpose` (active app's windows), and `ShowDesktop`.
//! - Mission Control settings matching macOS System Settings > Desktop & Dock > Mission Control.

use std::path::PathBuf;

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

/// Reads the user's current desktop wallpaper image path from the Windows registry
/// (`HKCU\Control Panel\Desktop\WallPaper`), falling back to `TranscodedWallpaper`.
pub fn current_wallpaper_path() -> Option<PathBuf> {
    if let Ok(key) = windows_registry::CURRENT_USER.open(r"Control Panel\Desktop")
        && let Ok(raw) = key.get_string("WallPaper")
    {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let p = PathBuf::from(appdata).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Computes an organic macOS Exposé-style layout that preserves each window's aspect ratio,
/// distributes windows across balanced rows, maximizes total drawn area, and centers the spread
/// inside `(area_w, area_h)` between `top_bar_h` and `bottom_pad`.
pub fn expose_layout(
    aspects: &[f32],
    area_w: f32,
    area_h: f32,
    top_bar_h: f32,
    bottom_pad: f32,
) -> Vec<(f32, f32, f32, f32)> {
    let n = aspects.len();
    if n == 0 {
        return Vec::new();
    }
    let clamped: Vec<f32> = aspects.iter().map(|a| a.clamp(0.65, 2.4)).collect();
    let pad_x = 44.0_f32;
    let pad_y = 26.0_f32;
    let gap = 26.0_f32;
    let avail_w = (area_w - pad_x * 2.0).max(160.0);
    let avail_h = (area_h - top_bar_h - bottom_pad - pad_y * 2.0).max(140.0);
    let max_rows = match n {
        1..=2 => 1,
        3..=6 => 2,
        7..=12 => 3,
        _ => 4,
    }
    .min(n);

    let total_aspect: f32 = clamped.iter().sum();
    let mut best_area = -1.0_f32;
    let mut best_rows: Vec<Vec<usize>> = Vec::new();
    let mut best_row_h = 0.0_f32;

    for num_rows in 1..=max_rows {
        let target_sum = total_aspect / num_rows as f32;
        let mut rows: Vec<Vec<usize>> = vec![Vec::new(); num_rows];
        let mut row_sums = vec![0.0_f32; num_rows];
        let mut cur = 0usize;

        for (i, &a) in clamped.iter().enumerate() {
            let remaining_items = n - i;
            let remaining_rows = num_rows - cur;
            if cur + 1 < num_rows
                && !rows[cur].is_empty()
                && (remaining_items == remaining_rows
                    || (row_sums[cur] + a * 0.5 > target_sum))
            {
                cur += 1;
            }
            rows[cur].push(i);
            row_sums[cur] += a;
        }

        let max_by_h = ((avail_h - gap * (num_rows.saturating_sub(1)) as f32) / num_rows as f32)
            .min(avail_h * 0.68)
            .max(20.0);
        let mut max_by_w = f32::INFINITY;
        for (r, indices) in rows.iter().enumerate() {
            if indices.is_empty() {
                continue;
            }
            let usable_w = (avail_w - gap * (indices.len().saturating_sub(1)) as f32).max(20.0);
            max_by_w = max_by_w.min(usable_w / row_sums[r].max(0.1));
        }

        let row_h = max_by_h.min(max_by_w).max(20.0);
        let area = row_h * row_h * total_aspect;
        if area > best_area {
            best_area = area;
            best_rows = rows;
            best_row_h = row_h;
        }
    }

    let non_empty_rows: Vec<&Vec<usize>> = best_rows.iter().filter(|r| !r.is_empty()).collect();
    let num_rows = non_empty_rows.len();
    let total_h = num_rows as f32 * best_row_h + (num_rows.saturating_sub(1)) as f32 * gap;
    let mut y = top_bar_h + pad_y + ((avail_h - total_h) / 2.0).max(0.0);
    let mut out = vec![(0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32); n];

    for indices in non_empty_rows {
        let row_w: f32 = indices.iter().map(|&i| clamped[i] * best_row_h).sum::<f32>()
            + gap * (indices.len().saturating_sub(1)) as f32;
        let mut x = pad_x + ((avail_w - row_w) / 2.0).max(0.0);
        for &i in indices {
            let w = clamped[i] * best_row_h;
            out[i] = (x, y, w, best_row_h);
            x += w + gap;
        }
        y += best_row_h + gap;
    }

    out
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

    #[test]
    fn expose_layout_preserves_aspects_and_stays_inside_canvas() {
        let aspects = [1.8, 0.75, 1.6, 1.33, 2.2];
        let (aw, ah, top, bot) = (1440.0, 900.0, 112.0, 76.0);
        let rects = expose_layout(&aspects, aw, ah, top, bot);
        assert_eq!(rects.len(), aspects.len());
        for ((x, y, w, h), &a) in rects.iter().zip(aspects.iter()) {
            assert!(*w > 0.0 && *h > 0.0);
            assert!(*x >= 43.0 && *x + *w <= aw - 43.0);
            assert!(*y >= top + 25.0 && *y + *h <= ah - bot - 25.0);
            let got = *w / *h;
            assert!((got - a).abs() < 0.01, "expected aspect {a}, got {got}");
        }
    }
}
