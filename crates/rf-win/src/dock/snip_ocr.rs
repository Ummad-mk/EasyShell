//! Desktop capture (`BitBlt` + `GetDIBits`), cropped region PNG/Clipboard export, Windows `Media.Ocr`
//! optical character recognition, and exact pixel `#RRGGBB` eyedropper sampler for EasyShell Snip.

use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;

use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

use super::layout::Rect;

const CF_DIB: u32 = 8;

#[derive(Clone)]
pub struct CapturedScreen {
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: i32,
    pub height: i32,
    /// Top-down 32-bit BGRA pixel buffer (`width * height * 4` bytes).
    pub bgra: Vec<u8>,
}

/// Something drawn on a snip before it is copied or saved, in the picture's own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Arrow { from: (i32, i32), to: (i32, i32), thick: i32 },
    Blur { x: i32, y: i32, w: i32, h: i32 },
}

pub const ARROW_RGB: (u8, u8, u8) = (0xE5, 0x48, 0x4D);
pub const BLUR_BLOCK: i32 = 12;

/// The three lines of an arrow: the shaft, and the two of its head at 30 degrees.
pub fn arrow_strokes(from: (i32, i32), to: (i32, i32), thick: i32) -> [((i32, i32), (i32, i32)); 3] {
    let (dx, dy) = ((from.0 - to.0) as f32, (from.1 - to.1) as f32);
    let len = dx.hypot(dy).max(1.0);
    let head = (thick as f32 * 4.0).min(len);
    let back = |turn: f32| {
        let (sin, cos) = turn.sin_cos();
        let (ux, uy) = (dx / len, dy / len);
        (to.0 + ((ux * cos - uy * sin) * head).round() as i32, to.1 + ((ux * sin + uy * cos) * head).round() as i32)
    };
    let turn = std::f32::consts::FRAC_PI_6;
    [(from, to), (to, back(turn)), (to, back(-turn))]
}

/// Normalizes and clamps `(x0, y0, x1, y1)` inside `(0, 0, bounds_w, bounds_h)` in capture-local coordinates.
pub fn clamp_crop_rect(x0: i32, y0: i32, x1: i32, y1: i32, bounds_w: i32, bounds_h: i32) -> Option<(i32, i32, i32, i32)> {
    let left = x0.min(x1).clamp(0, bounds_w);
    let top = y0.min(y1).clamp(0, bounds_h);
    let right = x0.max(x1).clamp(0, bounds_w);
    let bottom = y0.max(y1).clamp(0, bounds_h);
    if right - left < 4 || bottom - top < 4 {
        None
    } else {
        Some((left, top, right - left, bottom - top))
    }
}

impl CapturedScreen {
    /// Reads the `#RRGGBB` hex string and RGB channels at capture-local pixel coordinates `(lx, ly)`.
    pub fn pixel_hex_at(&self, lx: i32, ly: i32) -> Option<(String, u8, u8, u8)> {
        let (r, g, b) = self.pixel_at(lx, ly)?;
        Some((format!("#{r:02X}{g:02X}{b:02X}"), r, g, b))
    }

    /// The colour of one pixel of the picture, `None` outside it.
    pub fn pixel_at(&self, lx: i32, ly: i32) -> Option<(u8, u8, u8)> {
        if lx < 0 || ly < 0 || lx >= self.width || ly >= self.height {
            return None;
        }
        let idx = ((ly as usize * self.width as usize) + lx as usize) * 4;
        if idx + 3 >= self.bgra.len() {
            return None;
        }
        let b = self.bgra[idx];
        let g = self.bgra[idx + 1];
        let r = self.bgra[idx + 2];
        Some((r, g, b))
    }

    pub fn crop_bgra(&self, lx: i32, ly: i32, cw: i32, ch: i32) -> Option<Vec<u8>> {
        let (x, y, w, h) = clamp_crop_rect(lx, ly, lx + cw, ly + ch, self.width, self.height)?;
        let stride = self.width as usize * 4;
        let row_bytes = w as usize * 4;
        let mut out = Vec::with_capacity(row_bytes * h as usize);
        for row in y..y + h {
            let off = row as usize * stride + x as usize * 4;
            out.extend_from_slice(&self.bgra[off..off + row_bytes]);
        }
        Some(out)
    }

    /// The picture with the user's marks drawn into it (arrows) and its blurred places made unreadable.
    pub fn marked(&self, marks: &[Mark]) -> CapturedScreen {
        let mut out = CapturedScreen { origin_x: self.origin_x, origin_y: self.origin_y, width: self.width, height: self.height, bgra: self.bgra.clone() };
        for mark in marks {
            match *mark {
                Mark::Blur { x, y, w, h } => out.blur(x, y, w, h),
                Mark::Arrow { from, to, thick } => {
                    for (a, b) in arrow_strokes(from, to, thick) {
                        out.stroke(a, b, thick);
                    }
                }
            }
        }
        out
    }

    /// Each block of the area takes its mean colour: text in it cannot be read back.
    fn blur(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let Some((x, y, w, h)) = clamp_crop_rect(x, y, x + w, y + h, self.width, self.height) else { return };
        for by in (y..y + h).step_by(BLUR_BLOCK as usize) {
            for bx in (x..x + w).step_by(BLUR_BLOCK as usize) {
                let (r, g, b) = self.mean(bx, by, BLUR_BLOCK.min(x + w - bx), BLUR_BLOCK.min(y + h - by));
                for py in by..(by + BLUR_BLOCK).min(y + h) {
                    for px in bx..(bx + BLUR_BLOCK).min(x + w) {
                        self.put(px, py, (r, g, b));
                    }
                }
            }
        }
    }

    /// The mean colour of an area (red, green, blue).
    pub fn mean(&self, x: i32, y: i32, w: i32, h: i32) -> (u8, u8, u8) {
        let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
        for py in y..y + h {
            for px in x..x + w {
                if let Some(c) = self.pixel_at(px, py) {
                    (r, g, b, n) = (r + u32::from(c.0), g + u32::from(c.1), b + u32::from(c.2), n + 1);
                }
            }
        }
        let n = n.max(1);
        ((r / n) as u8, (g / n) as u8, (b / n) as u8)
    }

    fn put(&mut self, x: i32, y: i32, (r, g, b): (u8, u8, u8)) {
        if x >= 0 && y >= 0 && x < self.width && y < self.height {
            let at = (y as usize * self.width as usize + x as usize) * 4;
            if let Some(p) = self.bgra.get_mut(at..at + 3) {
                p.copy_from_slice(&[b, g, r]);
            }
        }
    }

    fn stroke(&mut self, from: (i32, i32), to: (i32, i32), thick: i32) {
        let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs()).max(1);
        let half = thick / 2;
        for i in 0..=steps {
            let (cx, cy) = (from.0 + (to.0 - from.0) * i / steps, from.1 + (to.1 - from.1) * i / steps);
            for dy in -half..=half {
                for dx in -half..=half {
                    if dx * dx + dy * dy <= half * half {
                        self.put(cx + dx, cy + dy, ARROW_RGB);
                    }
                }
            }
        }
    }

    /// Copies the cropped region onto Windows clipboard as `CF_DIB` so users can paste directly into apps.
    pub fn copy_crop_to_clipboard(&self, lx: i32, ly: i32, cw: i32, ch: i32) -> bool {
        let Some((x, y, w, h)) = clamp_crop_rect(lx, ly, lx + cw, ly + ch, self.width, self.height) else {
            return false;
        };
        let Some(crop) = self.crop_bgra(x, y, w, h) else {
            return false;
        };
        let hdr_size = size_of::<BITMAPINFOHEADER>();
        let total = hdr_size + crop.len();
        let hdr = BITMAPINFOHEADER {
            biSize: hdr_size as u32,
            biWidth: w,
            biHeight: -h, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: crop.len() as u32,
            ..Default::default()
        };
        unsafe {
            let mut opened = false;
            for _ in 0..3 {
                if OpenClipboard(None).is_ok() {
                    opened = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            if !opened {
                return false;
            }
            struct CloseGuard;
            impl Drop for CloseGuard {
                fn drop(&mut self) {
                    unsafe {
                        let _ = CloseClipboard();
                    }
                }
            }
            let _guard = CloseGuard;
            if EmptyClipboard().is_err() {
                return false;
            }
            let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, total) else {
                return false;
            };
            let dst = GlobalLock(hmem) as *mut u8;
            if dst.is_null() {
                let _ = GlobalFree(Some(hmem));
                return false;
            }
            std::ptr::copy_nonoverlapping(&hdr as *const BITMAPINFOHEADER as *const u8, dst, hdr_size);
            std::ptr::copy_nonoverlapping(crop.as_ptr(), dst.add(hdr_size), crop.len());
            let _ = GlobalUnlock(hmem);
            if SetClipboardData(CF_DIB, Some(HANDLE(hmem.0 as *mut c_void))).is_err() {
                let _ = GlobalFree(Some(HGLOBAL(hmem.0)));
                return false;
            }
            true
        }
    }

    pub fn save_crop_png(&self, lx: i32, ly: i32, cw: i32, ch: i32, path: &Path) -> Result<(), String> {
        let (x, y, w, h) = clamp_crop_rect(lx, ly, lx + cw, ly + ch, self.width, self.height)
            .ok_or_else(|| "Selected snip area is too small".to_string())?;
        let mut rgba = self.crop_bgra(x, y, w, h).ok_or_else(|| "Crop out of range".to_string())?;
        for px_b in rgba.chunks_exact_mut(4) {
            px_b.swap(0, 2);
            px_b[3] = 255;
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        image::save_buffer(path, &rgba, w as u32, h as u32, image::ColorType::Rgba8).map_err(|e| e.to_string())
    }

    /// Runs built-in Windows `Windows.Media.Ocr` offline against the cropped region on the caller's worker thread.
    pub fn ocr_crop(&self, lx: i32, ly: i32, cw: i32, ch: i32) -> Result<String, String> {
        let (x, y, w, h) = clamp_crop_rect(lx, ly, lx + cw, ly + ch, self.width, self.height)
            .ok_or_else(|| "Selected OCR region is too small".to_string())?;
        let bgra = self.crop_bgra(x, y, w, h).ok_or_else(|| "Crop out of range".to_string())?;
        run_windows_ocr(&bgra, w, h)
    }
}

/// Runs offline Windows `Windows.Media.Ocr` directly on an image file (PNG/JPEG/BMP/WebP).
/// Blocking: call from a background worker thread, never the UI thread.
pub fn ocr_image_file(path: &Path) -> Result<String, String> {
    let img = image::ImageReader::open(path)
        .map_err(|e| format!("Could not open image: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("Could not detect image format: {e}"))?
        .decode()
        .map_err(|e| format!("Could not decode image: {e}"))?
        .to_rgba8();
    let (w, h) = (img.width() as i32, img.height() as i32);
    if w < 4 || h < 4 {
        return Err("Image is too small for OCR".to_string());
    }
    let mut bgra = img.into_raw();
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    run_windows_ocr(&bgra, w, h)
}

fn run_windows_ocr(bgra: &[u8], width: i32, height: i32) -> Result<String, String> {
    crate::sysstatus::init_mta();
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|e| format!("Windows OCR unavailable: {e}"))?;
    let writer = DataWriter::new().map_err(|e| e.to_string())?;
    writer.WriteBytes(bgra).map_err(|e| e.to_string())?;
    let ibuf = writer.DetachBuffer().map_err(|e| e.to_string())?;
    let bmp = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(&ibuf, BitmapPixelFormat::Bgra8, width, height, BitmapAlphaMode::Ignore)
        .map_err(|e| e.to_string())?;
    let res = engine.RecognizeAsync(&bmp).map_err(|e| e.to_string())?.join().map_err(|e| e.to_string())?;
    let text = res.Text().map_err(|e| e.to_string())?.to_string();
    Ok(text.trim().to_string())
}

/// Captures a screen rectangle `bounds` (physical px) immediately into a top-down BGRA bitmap.
pub fn capture_screen(bounds: Rect) -> Option<CapturedScreen> {
    let w = bounds.width();
    let h = bounds.height();
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let hdc_screen = GetDC(None);
        if hdc_screen.is_invalid() {
            return None;
        }
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        if hdc_mem.is_invalid() {
            ReleaseDC(None, hdc_screen);
            return None;
        }
        let hbmp = CreateCompatibleBitmap(hdc_screen, w, h);
        if hbmp.is_invalid() {
            let _ = DeleteDC(hdc_mem);
            ReleaseDC(None, hdc_screen);
            return None;
        }
        let old = SelectObject(hdc_mem, hbmp.into());
        let ok = BitBlt(hdc_mem, 0, 0, w, h, Some(hdc_screen), bounds.left, bounds.top, SRCCOPY | CAPTUREBLT).is_ok();
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        let mut got_lines = 0i32;
        if ok {
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            got_lines = GetDIBits(hdc_mem, hbmp, 0, h as u32, Some(bgra.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
        }
        let _ = SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbmp.into());
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(None, hdc_screen);
        (ok && got_lines > 0).then_some(CapturedScreen {
            origin_x: bounds.left,
            origin_y: bounds.top,
            width: w,
            height: h,
            bgra,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{CapturedScreen, clamp_crop_rect};

    #[test]
    fn eyedropper_and_crop_clamp_handle_coordinates_cleanly() {
        // 4x2 BGRA image where pixel (2, 1) is R=0x38, G=0xBD, B=0xF8
        let mut bgra = vec![0u8; 4 * 2 * 4];
        let idx = (4 + 2) * 4;
        bgra[idx] = 0xF8;
        bgra[idx + 1] = 0xBD;
        bgra[idx + 2] = 0x38;
        bgra[idx + 3] = 0xFF;
        let cap = CapturedScreen { origin_x: 0, origin_y: 0, width: 4, height: 2, bgra };
        assert_eq!(cap.pixel_hex_at(2, 1), Some(("#38BDF8".to_string(), 0x38, 0xBD, 0xF8)));
        assert_eq!(cap.pixel_hex_at(9, 1), None);
        assert_eq!(clamp_crop_rect(200, 180, 100, 50, 1920, 1080), Some((100, 50, 100, 130)));
        assert_eq!(clamp_crop_rect(10, 10, 11, 11, 1920, 1080), None);
    }
}

#[cfg(test)]
mod mark_tests {
    use super::{ARROW_RGB, CapturedScreen, Mark, arrow_strokes};

    #[test]
    fn a_blur_mixes_its_block_and_an_arrow_is_drawn() {
        // a picture of 40x40, black and white stripes one pixel wide
        let bgra = (0..40 * 40).flat_map(|i| if i % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
        let cap = CapturedScreen { origin_x: 0, origin_y: 0, width: 40, height: 40, bgra };
        let out = cap.marked(&[Mark::Blur { x: 0, y: 0, w: 12, h: 12 }]);
        assert_eq!(out.pixel_at(0, 0), out.pixel_at(1, 0), "one colour in the block");
        assert_eq!(out.pixel_at(20, 20), cap.pixel_at(20, 20), "the rest is as it was");
        let out = cap.marked(&[Mark::Arrow { from: (2, 30), to: (30, 30), thick: 3 }]);
        assert_eq!(out.pixel_at(15, 30), Some(ARROW_RGB));
        let [shaft, one, other] = arrow_strokes((0, 0), (100, 0), 3);
        assert_eq!(shaft, ((0, 0), (100, 0)));
        assert!(one.1.0 < 100 && other.1.0 < 100 && one.1.1 == -other.1.1);
    }
}
