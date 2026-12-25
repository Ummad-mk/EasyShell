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
