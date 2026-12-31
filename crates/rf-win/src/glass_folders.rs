//! Procedural multi-resolution Liquid Glass folder icon generator & Desktop applier.
//!
//! Renders crisp anti-aliased SDF folder icons (16, 32, 48, 64, 128, 256 px PNG-in-ICO)
//! completely in pure Rust with zero external image assets:
//! - `FrostedGlass`: cool ice-white frosted acrylic folder with peeking glass sheet & specular bevel
//! - `LiquidClear`: smoked crystal-clear dark glass with icy cyan-white refractive rim
//! - `MidnightGlass`: obsidian slate glass with silver-cyan top rim & satin diagonal sheen
//! - `AdaptiveAccent`: translucent liquid glass tinted with the active accent color
//!
//! Applies safely to per-user Desktop folders via `folder_custom::set_folder_icon` (no admin,
//! preserves `LocalizedResourceName` & unrelated `desktop.ini` keys), saving a backup JSON so
//! original folder icons / Windows yellow can always be restored in one click.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use image::{ImageFormat, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::folder_custom::{self, FolderIcon};

const ICON_SIZES: [u32; 6] = [16, 32, 48, 64, 128, 256];
const BACKUP_FILE: &str = "glass_folders_backup.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlassFolderStyle {
    #[default]
    FrostedGlass,
    LiquidClear,
    MidnightGlass,
    AdaptiveAccent,
}

impl GlassFolderStyle {
    pub const ALL: [Self; 4] = [
        Self::FrostedGlass,
        Self::LiquidClear,
        Self::MidnightGlass,
        Self::AdaptiveAccent,
    ];

    pub const fn slug(self) -> &'static str {
        match self {
            Self::FrostedGlass => "frosted_glass",
            Self::LiquidClear => "liquid_clear",
            Self::MidnightGlass => "midnight_glass",
            Self::AdaptiveAccent => "adaptive_accent",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::FrostedGlass => "Frosted Glass",
            Self::LiquidClear => "Liquid Clear",
            Self::MidnightGlass => "Midnight Glass",
            Self::AdaptiveAccent => "Adaptive Accent",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct FolderBackupEntry {
    file: Option<String>,
    index: i32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct BackupStore {
    /// Map of canonicalized folder path -> previous custom icon (`file: None` means plain Windows yellow).
    folders: HashMap<String, FolderBackupEntry>,
}

fn state_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("EasyShell"))
}

pub fn icons_dir() -> Option<PathBuf> {
    state_dir().map(|p| p.join("glass_icons"))
}

fn backup_path() -> Option<PathBuf> {
    state_dir().map(|p| p.join(BACKUP_FILE))
}

fn desktop_dir() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        if let Ok(ptr) = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) {
            let mut len = 0usize;
            while *ptr.0.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr.0, len);
            let s = String::from_utf16_lossy(slice);
            CoTaskMemFree(Some(ptr.0 as *const _));
            let p = PathBuf::from(s);
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let p = PathBuf::from(profile).join("Desktop");
        if p.is_dir() {
            return Some(p);
        }
    }
    None
}

/// Signed distance function for a rounded box centered at `(cx, cy)` with half-extents `(hw, hh)`.
#[inline]
fn sd_round_box(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - hw + r;
    let qy = (py - cy).abs() - hh + r;
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

#[inline]
fn smooth_alpha(dist: f32, aa: f32) -> f32 {
    ((0.5 - dist / aa.max(0.0001))).clamp(0.0, 1.0)
}

#[inline]
fn blend_over(dst: &mut [f32; 4], src: [f32; 4]) {
    let sa = src[3].clamp(0.0, 1.0);
    if sa <= 0.0001 {
        return;
    }
    let da = dst[3];
    let oa = sa + da * (1.0 - sa);
    if oa <= 0.0001 {
        *dst = [0.0; 4];
        return;
    }
    for c in 0..3 {
        dst[c] = (src[c] * sa + dst[c] * da * (1.0 - sa)) / oa;
    }
    dst[3] = oa;
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

#[inline]
fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)]
}

struct Palette {
    back_top: [f32; 3],
    back_bot: [f32; 3],
    back_alpha: f32,
    sheet: [f32; 3],
    sheet_alpha: f32,
    front_top: [f32; 3],
    front_bot: [f32; 3],
    front_alpha_top: f32,
    front_alpha_bot: f32,
    rim_rgb: [f32; 3],
    rim_alpha: f32,
    sheen_alpha: f32,
    shadow_alpha: f32,
    border_rgb: [f32; 3],
    border_alpha: f32,
}

fn palette_for(style: GlassFolderStyle, accent_rgb: (u8, u8, u8)) -> Palette {
    let acc = [
        accent_rgb.0 as f32 / 255.0,
        accent_rgb.1 as f32 / 255.0,
        accent_rgb.2 as f32 / 255.0,
    ];
    match style {
        GlassFolderStyle::FrostedGlass => Palette {
            back_top: [0.76, 0.85, 0.96],
            back_bot: [0.58, 0.69, 0.84],
            back_alpha: 0.88,
            sheet: [0.96, 0.98, 1.0],
            sheet_alpha: 0.82,
            front_top: [0.90, 0.95, 1.0],
            front_bot: [0.68, 0.78, 0.91],
            front_alpha_top: 0.86,
            front_alpha_bot: 0.94,
            rim_rgb: [1.0, 1.0, 1.0],
            rim_alpha: 0.88,
            sheen_alpha: 0.34,
            shadow_alpha: 0.36,
            border_rgb: [1.0, 1.0, 1.0],
            border_alpha: 0.56,
        },
        GlassFolderStyle::LiquidClear => Palette {
            back_top: [0.34, 0.48, 0.68],
            back_bot: [0.16, 0.24, 0.36],
            back_alpha: 0.48,
            sheet: [0.90, 0.96, 1.0],
            sheet_alpha: 0.36,
            front_top: [0.74, 0.88, 1.0],
            front_bot: [0.28, 0.42, 0.60],
            front_alpha_top: 0.38,
            front_alpha_bot: 0.58,
            rim_rgb: [0.94, 0.98, 1.0],
            rim_alpha: 0.96,
            sheen_alpha: 0.48,
            shadow_alpha: 0.32,
            border_rgb: [0.92, 0.97, 1.0],
            border_alpha: 0.78,
        },
        GlassFolderStyle::MidnightGlass => Palette {
            back_top: [0.16, 0.20, 0.28],
            back_bot: [0.07, 0.09, 0.14],
            back_alpha: 0.92,
            sheet: [0.58, 0.72, 0.88],
            sheet_alpha: 0.55,
            front_top: [0.26, 0.33, 0.45],
            front_bot: [0.09, 0.12, 0.18],
            front_alpha_top: 0.84,
            front_alpha_bot: 0.96,
            rim_rgb: [0.76, 0.90, 1.0],
            rim_alpha: 0.82,
            sheen_alpha: 0.28,
            shadow_alpha: 0.48,
            border_rgb: [0.68, 0.82, 0.98],
            border_alpha: 0.46,
        },
        GlassFolderStyle::AdaptiveAccent => Palette {
            back_top: lerp_rgb(acc, [0.08, 0.12, 0.20], 0.38),
            back_bot: lerp_rgb(acc, [0.04, 0.06, 0.12], 0.55),
            back_alpha: 0.88,
            sheet: lerp_rgb([1.0, 1.0, 1.0], acc, 0.12),
            sheet_alpha: 0.76,
            front_top: lerp_rgb(acc, [1.0, 1.0, 1.0], 0.36),
            front_bot: lerp_rgb(acc, [0.05, 0.08, 0.16], 0.28),
            front_alpha_top: 0.80,
            front_alpha_bot: 0.92,
            rim_rgb: lerp_rgb([1.0, 1.0, 1.0], acc, 0.18),
            rim_alpha: 0.90,
            sheen_alpha: 0.36,
            shadow_alpha: 0.40,
            border_rgb: [1.0, 1.0, 1.0],
            border_alpha: 0.58,
        },
    }
}

/// Renders one anti-aliased Liquid Glass folder image at `size × size` pixels.
pub fn render_folder_image(size: u32, style: GlassFolderStyle, accent_rgb: (u8, u8, u8)) -> RgbaImage {
    let pal = palette_for(style, accent_rgb);
    let mut img = RgbaImage::new(size, size);
    let aa = 1.15 / size as f32;

    for y in 0..size {
        for x in 0..size {
            let u = (x as f32 + 0.5) / size as f32;
            let v = (y as f32 + 0.5) / size as f32;
            let mut px = [0.0_f32; 4];

            // 1. Soft grounded contact shadow
            let d_shadow = sd_round_box(u, v, 0.50, 0.835, 0.40, 0.045, 0.045);
            let a_shadow = ((0.06 - d_shadow) / 0.08).clamp(0.0, 1.0);
            if a_shadow > 0.0 {
                blend_over(&mut px, [0.0, 0.02, 0.06, a_shadow * a_shadow * pal.shadow_alpha]);
            }

            // 2. Back plate + folder tab (flush left edge at 0.075 so there is zero notch under the tab)
            let d_back_body = sd_round_box(u, v, 0.50, 0.54, 0.425, 0.285, 0.075);
            let d_tab = sd_round_box(u, v, 0.240, 0.255, 0.165, 0.090, 0.058);
            let d_back = d_back_body.min(d_tab);
            let a_back = smooth_alpha(d_back, aa);
            if a_back > 0.0 {
                let t = ((v - 0.17) / 0.65).clamp(0.0, 1.0);
                let col = lerp_rgb(pal.back_top, pal.back_bot, t);
                blend_over(&mut px, [col[0], col[1], col[2], a_back * pal.back_alpha]);
                // Subtle back top edge highlight
                if d_back > -0.018 && v < 0.36 {
                    let edge = ((1.0 - (d_back + 0.008).abs() / 0.010)).clamp(0.0, 1.0);
                    blend_over(&mut px, [pal.rim_rgb[0], pal.rim_rgb[1], pal.rim_rgb[2], a_back * edge * 0.42]);
                }
            }

            // 3. Peeking translucent glass document sheet inside folder
            let d_sheet = sd_round_box(u, v, 0.50, 0.42, 0.365, 0.175, 0.040);
            let a_sheet = smooth_alpha(d_sheet, aa);
            if a_sheet > 0.0 {
                let shade = lerp(1.0, 0.88, ((v - 0.25) / 0.25).clamp(0.0, 1.0));
                blend_over(&mut px, [pal.sheet[0] * shade, pal.sheet[1] * shade, pal.sheet[2] * shade, a_sheet * pal.sheet_alpha]);
            }

            // 4. Front liquid-glass flap
            let d_front = sd_round_box(u, v, 0.50, 0.585, 0.435, 0.245, 0.075);
            let a_front = smooth_alpha(d_front, aa);
            if a_front > 0.0 {
                let t = ((v - 0.34) / 0.49).clamp(0.0, 1.0);
                let mut col = lerp_rgb(pal.front_top, pal.front_bot, t);
                let alpha = lerp(pal.front_alpha_top, pal.front_alpha_bot, t);

                // Diagonal Fresnel glass sheen band
                let diag = u * 0.72 + v * 0.68;
                let sheen = (1.0 - ((diag - 0.54).abs() / 0.18)).clamp(0.0, 1.0);
                let sheen_soft = sheen * sheen * pal.sheen_alpha;
                for c in &mut col {
                    *c = (*c + sheen_soft).min(1.0);
                }

                // Subtle bottom-left / bottom-right refractive bounce
                let bounce = ((v - 0.68) / 0.16).clamp(0.0, 1.0) * 0.12;
                col[0] = (col[0] + pal.rim_rgb[0] * bounce).min(1.0);
                col[1] = (col[1] + pal.rim_rgb[1] * bounce).min(1.0);
                col[2] = (col[2] + pal.rim_rgb[2] * bounce).min(1.0);

                blend_over(&mut px, [col[0], col[1], col[2], a_front * alpha]);

                // Crisp top glass lip highlight
                let top_lip = (1.0 - ((v - 0.352).abs() / 0.016)).clamp(0.0, 1.0) * (1.0 - d_front.abs() / 0.09).clamp(0.0, 1.0);
                if top_lip > 0.0 && d_front > -0.025 {
                    blend_over(&mut px, [pal.rim_rgb[0], pal.rim_rgb[1], pal.rim_rgb[2], a_front * top_lip * pal.rim_alpha]);
                }

                // Delicate inner bevel border tracing the entire front glass silhouette
                let bevel = (1.0 - ((d_front + 0.010).abs() / 0.011)).clamp(0.0, 1.0);
                if bevel > 0.0 {
                    let top_bias = lerp(1.0, 0.38, t);
                    blend_over(&mut px, [pal.border_rgb[0], pal.border_rgb[1], pal.border_rgb[2], a_front * bevel * pal.border_alpha * top_bias]);
                }

                // Subtle macOS-style horizontal glass crease pill near center-top
                let d_handle = sd_round_box(u, v, 0.50, 0.56, 0.12, 0.012, 0.012);
                let a_handle = smooth_alpha(d_handle, aa);
                if a_handle > 0.0 {
                    blend_over(&mut px, [pal.rim_rgb[0], pal.rim_rgb[1], pal.rim_rgb[2], a_handle * 0.24]);
                }
            }

            img.put_pixel(
                x,
                y,
                Rgba([
                    (px[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (px[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (px[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (px[3].clamp(0.0, 1.0) * 255.0).round() as u8,
                ]),
            );
        }
    }
    img
}

/// Encodes multi-size PNG frames into a standard Windows `.ico` file byte buffer.
pub fn encode_ico(style: GlassFolderStyle, accent_rgb: (u8, u8, u8)) -> Result<Vec<u8>, String> {
    let mut frames: Vec<(u32, Vec<u8>)> = Vec::with_capacity(ICON_SIZES.len());
    for sz in ICON_SIZES {
        let img = render_folder_image(sz, style, accent_rgb);
        let mut cursor = std::io::Cursor::new(Vec::new());
        img.write_to(&mut cursor, ImageFormat::Png)
            .map_err(|e| format!("PNG encode failed for {sz}px: {e}"))?;
        frames.push((sz, cursor.into_inner()));
    }

    let count = frames.len() as u16;
    let mut out = Vec::with_capacity(6 + 16 * frames.len() + frames.iter().map(|(_, b)| b.len()).sum::<usize>());
    // ICONDIR header
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = 6u32 + 16u32 * u32::from(count);
    for (sz, data) in &frames {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        out.push(dim); // width
        out.push(dim); // height
        out.push(0); // color count
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in frames {
        out.extend_from_slice(&data);
    }
    Ok(out)
}

/// Generates (or refreshes) the `.ico` file for `style` under `%LOCALAPPDATA%\EasyShell\glass_icons`.
pub fn ensure_icon_file(style: GlassFolderStyle, accent_rgb: (u8, u8, u8)) -> Result<PathBuf, String> {
    let dir = icons_dir().ok_or_else(|| "LOCALAPPDATA not set".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("create glass_icons failed: {e}"))?;
    // Revision tag avoids Explorer serving stale iconcache thumbnails from earlier builds.
    let name = match style {
        GlassFolderStyle::AdaptiveAccent => format!("{}_{:02x}{:02x}{:02x}_v2.ico", style.slug(), accent_rgb.0, accent_rgb.1, accent_rgb.2),
        _ => format!("{}_v2.ico", style.slug()),
    };
    let path = dir.join(name);
    let bytes = encode_ico(style, accent_rgb)?;
    std::fs::write(&path, bytes).map_err(|e| format!("write icon failed: {e}"))?;
    Ok(path)
}

fn load_backup(path: &Path) -> BackupStore {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_backup(path: &Path, store: &BackupStore) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_vec_pretty(store).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

fn notify_shell_icons_changed(dir: Option<&Path>) {
    use std::os::windows::process::CommandExt;
    use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNE_UPDATEDIR, SHCNF_IDLIST, SHCNF_PATHW, SHChangeNotify};
    if let Some(d) = dir {
        let w = crate::wide::wide(d);
        unsafe { SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, Some(w.as_ptr() as *const _), None) };
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    let _ = std::process::Command::new("ie4uinit.exe")
        .arg("-show")
        .creation_flags(0x0800_0000)
        .spawn();
}

/// Whether Desktop glass folders are currently applied (a backup manifest exists).
pub fn is_active() -> bool {
    backup_path().is_some_and(|p| p.is_file())
}

/// Applies `style` to all direct folders inside `target_dir`, backing up prior icons in `backup_file`.
pub fn apply_to_dir_with_backup(
    target_dir: &Path,
    ico_path: &Path,
    backup_file: &Path,
) -> Result<usize, String> {
    let ico_str = ico_path.to_string_lossy();
    let mut backup = load_backup(backup_file);
    let mut applied = 0usize;

    let entries = std::fs::read_dir(target_dir).map_err(|e| format!("read dir failed: {e}"))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let key = path.to_string_lossy().to_string();
        if !backup.folders.contains_key(&key) {
            let prev: Option<FolderIcon> = folder_custom::folder_icon_info(&path);
            let saved = match prev {
                // Avoid recording our own glass icon if backup was manually cleared.
                Some(info) if info.file.contains("glass_icons") => FolderBackupEntry { file: None, index: 0 },
                Some(info) => FolderBackupEntry { file: Some(info.file), index: info.index },
                None => FolderBackupEntry { file: None, index: 0 },
            };
            backup.folders.insert(key, saved);
        }
        if folder_custom::set_folder_icon(&path, Some((&ico_str, 0))).is_ok() {
            applied += 1;
        }
    }
    save_backup(backup_file, &backup)?;
    Ok(applied)
}

/// Restores all folders recorded in `backup_file` back to their original Windows icons.
pub fn restore_from_backup(backup_file: &Path) -> Result<usize, String> {
    let backup = load_backup(backup_file);
    let mut restored = 0usize;
    for (folder, prev) in backup.folders {
        let p = Path::new(&folder);
        if !p.is_dir() {
            continue;
        }
        let target = prev.file.as_deref().map(|f| (f, prev.index));
        if folder_custom::set_folder_icon(p, target).is_ok() {
            restored += 1;
        }
    }
    let _ = std::fs::remove_file(backup_file);
    Ok(restored)
}

/// Applies the chosen Liquid Glass folder style to all folders on the user's Windows Desktop.
/// Returns the number of folders themed. Call off the UI thread.
pub fn apply_desktop_folders(style: GlassFolderStyle, accent_rgb: (u8, u8, u8)) -> Result<usize, String> {
    let desktop = desktop_dir().ok_or_else(|| "Desktop folder not found".to_string())?;
    let bpath = backup_path().ok_or_else(|| "LOCALAPPDATA not set".to_string())?;
    let ico = ensure_icon_file(style, accent_rgb)?;
    let count = apply_to_dir_with_backup(&desktop, &ico, &bpath)?;
    notify_shell_icons_changed(Some(&desktop));
    Ok(count)
}

/// Restores all previously themed Desktop folders back to Windows default yellow / original custom icons.
pub fn restore_desktop_folders() -> Result<usize, String> {
    let bpath = backup_path().ok_or_else(|| "LOCALAPPDATA not set".to_string())?;
    let count = restore_from_backup(&bpath)?;
    notify_shell_icons_changed(desktop_dir().as_deref());
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_multi_size_png_ico() {
        let bytes = encode_ico(GlassFolderStyle::FrostedGlass, (10, 132, 255)).unwrap();
        assert_eq!(&bytes[0..2], &0u16.to_le_bytes());
        assert_eq!(&bytes[2..4], &1u16.to_le_bytes());
        let count = u16::from_le_bytes([bytes[4], bytes[5]]);
        assert_eq!(count as usize, ICON_SIZES.len());
        // Last entry is 256×256 encoded as 0×0 in ICONDIRENTRY.
        let last = 6 + (ICON_SIZES.len() - 1) * 16;
        assert_eq!(bytes[last], 0);
        assert_eq!(bytes[last + 1], 0);
        let offset = u32::from_le_bytes([bytes[last + 12], bytes[last + 13], bytes[last + 14], bytes[last + 15]]) as usize;
        assert_eq!(&bytes[offset..offset + 4], &[0x89, b'P', b'N', b'G']);
    }

    #[test]
    fn rendered_glass_folder_has_transparent_corners_and_distinct_styles() {
        let frosted = render_folder_image(64, GlassFolderStyle::FrostedGlass, (10, 132, 255));
        let accent = render_folder_image(64, GlassFolderStyle::AdaptiveAccent, (255, 69, 58));
        assert_eq!(frosted.get_pixel(0, 0)[3], 0);
        assert!(frosted.get_pixel(32, 38)[3] > 180);
        // Adaptive red accent produces clearly warmer center pixels than frosted ice-blue.
        assert!(accent.get_pixel(32, 38)[0] > frosted.get_pixel(32, 38)[0] || accent.get_pixel(32, 38)[2] < frosted.get_pixel(32, 38)[2]);
    }

    #[test]
    fn apply_and_restore_preserves_custom_icon_and_cleans_plain_folders() {
        let root = std::env::temp_dir().join(format!("easyspace_glass_folders_{}", std::process::id()));
        let plain = root.join("PlainFolder");
        let custom = root.join("CustomFolder");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::create_dir_all(&custom).unwrap();
        folder_custom::set_folder_icon(&custom, Some((r"C:\Windows\System32\shell32.dll", 13))).unwrap();

        let ico = root.join("glass_icons").join("frosted_glass.ico");
        std::fs::create_dir_all(ico.parent().unwrap()).unwrap();
        std::fs::write(&ico, encode_ico(GlassFolderStyle::FrostedGlass, (10, 132, 255)).unwrap()).unwrap();
        let backup = root.join("backup.json");

        let count = apply_to_dir_with_backup(&root, &ico, &backup).unwrap();
        assert!(count >= 2);
        assert_eq!(folder_custom::folder_icon(&plain).map(|(f, _)| f), Some(ico.to_string_lossy().into_owned()));

        let restored = restore_from_backup(&backup).unwrap();
        assert!(restored >= 2);
        assert_eq!(folder_custom::folder_icon(&plain), None);
        assert_eq!(folder_custom::folder_icon(&custom), Some((r"C:\Windows\System32\shell32.dll".into(), 13)));
        let _ = folder_custom::set_folder_icon(&custom, None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
