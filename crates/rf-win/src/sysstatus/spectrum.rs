//! Real WASAPI Loopback 24-band FFT audio spectrum analyzer for EasyShell Now Playing.
//! Runs on a dedicated MTA worker thread ONLY while [`SpectrumTap`] is alive (e.g. while Now Playing
//! popup is open), pausing during sleep/suspend and releasing `IAudioClient` immediately on drop.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, IAudioCaptureClient, IAudioClient,
    IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::core::GUID;

pub const NUM_BANDS: usize = 24;
const FFT_SIZE: usize = 512;

const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT_DATA1: u32 = 0x0000_0003;
const KSDATAFORMAT_SUBTYPE_PCM_DATA1: u32 = 0x0000_0001;
const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

#[repr(C, packed)]
struct WaveFormatExtensible {
    format: WAVEFORMATEX,
    valid_bits_per_sample: u16,
    channel_mask: u32,
    sub_format: GUID,
}

#[derive(Clone, Copy)]
enum SampleKind {
    F32,
    I16,
    I32,
}

fn classify_format(pwfx: *const WAVEFORMATEX) -> Option<(u16, u32, u16, SampleKind)> {
    if pwfx.is_null() {
        return None;
    }
    let wfx = unsafe { std::ptr::read_unaligned(pwfx) };
    let channels = wfx.nChannels.max(1);
    let sample_rate = wfx.nSamplesPerSec.clamp(8_000, 384_000);
    let bits = wfx.wBitsPerSample;
    let tag = wfx.wFormatTag;
    let kind = if tag == WAVE_FORMAT_IEEE_FLOAT && bits == 32 {
        SampleKind::F32
    } else if tag == WAVE_FORMAT_PCM && bits == 16 {
        SampleKind::I16
    } else if tag == WAVE_FORMAT_PCM && bits == 32 {
        SampleKind::I32
    } else if tag == WAVE_FORMAT_EXTENSIBLE && wfx.cbSize >= 22 {
        let ext = unsafe { std::ptr::read_unaligned(pwfx as *const WaveFormatExtensible) };
        if ext.sub_format.data1 == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT_DATA1 && bits == 32 {
            SampleKind::F32
        } else if ext.sub_format.data1 == KSDATAFORMAT_SUBTYPE_PCM_DATA1 && bits == 16 {
            SampleKind::I16
        } else if ext.sub_format.data1 == KSDATAFORMAT_SUBTYPE_PCM_DATA1 && bits == 32 {
            SampleKind::I32
        } else {
            return None;
        }
    } else {
        return None;
    };
    Some((channels, sample_rate, bits / 8, kind))
}

#[derive(Clone, Copy, Default)]
struct Complex {
    re: f32,
    im: f32,
}

/// Iterative in-place radix-2 Cooley-Tukey FFT (`len` must be a power of 2).
fn fft_in_place(buf: &mut [Complex]) {
    let n = buf.len();
    debug_assert!(n.is_power_of_two());
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while (j & bit) != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            buf.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let half = len / 2;
        let angle = -std::f32::consts::TAU / len as f32;
        let wlen = Complex { re: angle.cos(), im: angle.sin() };
        let mut i = 0;
        while i < n {
            let mut w = Complex { re: 1.0, im: 0.0 };
            for k in 0..half {
                let u = buf[i + k];
                let t = buf[i + k + half];
                let v = Complex { re: t.re * w.re - t.im * w.im, im: t.re * w.im + t.im * w.re };
                buf[i + k] = Complex { re: u.re + v.re, im: u.im + v.im };
                buf[i + k + half] = Complex { re: u.re - v.re, im: u.im - v.im };
                w = Complex { re: w.re * wlen.re - w.im * wlen.im, im: w.re * wlen.im + w.im * wlen.re };
            }
            i += len;
        }
        len <<= 1;
    }
}

/// Maps 512 mono PCM samples at `sample_rate` Hz into `NUM_BANDS` logarithmically spaced perceptual energy levels (`0.0..=1.0`).
pub fn compute_bands(samples: &[f32], sample_rate: u32, out: &mut [f32; NUM_BANDS]) {
    if samples.len() < FFT_SIZE || sample_rate == 0 {
        *out = [0.0; NUM_BANDS];
        return;
    }
    let mut buf = [Complex::default(); FFT_SIZE];
    let slice = &samples[samples.len() - FFT_SIZE..];
    for i in 0..FFT_SIZE {
        let s = if slice[i].is_finite() { slice[i] } else { 0.0 };
        let w = 0.5 * (1.0 - ((std::f32::consts::TAU * i as f32) / (FFT_SIZE - 1) as f32).cos());
        buf[i].re = s * w;
    }
    fft_in_place(&mut buf);

    let half = FFT_SIZE / 2;
    let bin_hz = sample_rate as f32 / FFT_SIZE as f32;
    let f_min = 48.0f32;
    let f_max = (sample_rate as f32 * 0.45).min(14_000.0).max(f_min * 2.0);
    let ratio = (f_max / f_min).ln();

    for b in 0..NUM_BANDS {
        let u0 = b as f32 / NUM_BANDS as f32;
        let u1 = (b + 1) as f32 / NUM_BANDS as f32;
        let hz0 = f_min * (ratio * u0).exp();
        let hz1 = f_min * (ratio * u1).exp();
        let k0 = ((hz0 / bin_hz).floor() as usize).clamp(1, half - 1);
        let k1 = ((hz1 / bin_hz).ceil() as usize).clamp(k0, half - 1);
        let mut energy = 0.0f32;
        let count = (k1 - k0 + 1) as f32;
        for c in &buf[k0..=k1] {
            let mag = (c.re * c.re + c.im * c.im).sqrt() / (FFT_SIZE as f32 * 0.25);
            energy += mag * mag;
        }
        let rms = (energy / count).sqrt();
        if rms <= 1e-6 {
            out[b] = 0.0;
        } else {
            let db = 20.0 * rms.log10();
            // Map -56 dB .. -4 dB cleanly onto 0.0 .. 1.0
            out[b] = ((db + 56.0) / 52.0).clamp(0.0, 1.0);
        }
    }
}

pub fn smooth_bands(prev: &mut [f32; NUM_BANDS], next: &[f32; NUM_BANDS]) {
    for i in 0..NUM_BANDS {
        let alpha = if next[i] > prev[i] { 0.56 } else { 0.22 };
        let v = prev[i] * (1.0 - alpha) + next[i] * alpha;
        prev[i] = if v < 0.015 { 0.0 } else { v.clamp(0.0, 1.0) };
    }
}

pub struct SpectrumTap {
    bands: Arc<Mutex<[f32; NUM_BANDS]>>,
    stop: Arc<AtomicBool>,
    has_signal: Arc<AtomicBool>,
}

impl SpectrumTap {
    /// Starts background WASAPI loopback capture on an MTA thread; automatically tears down when [`SpectrumTap`] is dropped.
    pub fn start() -> Self {
        let bands = Arc::new(Mutex::new([0.0f32; NUM_BANDS]));
        let stop = Arc::new(AtomicBool::new(false));
        let has_signal = Arc::new(AtomicBool::new(false));
        let bands_w = Arc::clone(&bands);
        let stop_w = Arc::clone(&stop);
        let sig_w = Arc::clone(&has_signal);
        let _ = std::thread::Builder::new().name("wasapi-spectrum".into()).spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            capture_loop(&bands_w, &stop_w, &sig_w);
            unsafe {
                CoUninitialize();
            }
        });
        Self { bands, stop, has_signal }
    }

    pub fn latest(&self) -> ([f32; NUM_BANDS], bool) {
        let b = self.bands.lock().map(|g| *g).unwrap_or([0.0; NUM_BANDS]);
        (b, self.has_signal.load(Ordering::Relaxed))
    }
}

impl Drop for SpectrumTap {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct CoTaskMemGuard(*mut WAVEFORMATEX);
impl Drop for CoTaskMemGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CoTaskMemFree(Some(self.0 as *const c_void)) };
        }
    }
}

fn capture_loop(out: &Arc<Mutex<[f32; NUM_BANDS]>>, stop: &AtomicBool, has_signal: &AtomicBool) {
    crate::power_lifecycle::apply_eco_qos();
    let mut ring = [0.0f32; FFT_SIZE];
    let mut smoothed = [0.0f32; NUM_BANDS];
    let mut raw = [0.0f32; NUM_BANDS];

    while !stop.load(Ordering::Relaxed) {
        if crate::power_lifecycle::is_suspended() || crate::power_lifecycle::in_wake_window(crate::power_lifecycle::Wake::Meters.ms()) {
            has_signal.store(false, Ordering::Relaxed);
            crate::power_lifecycle::wait_while_suspended(Duration::from_millis(500));
            continue;
        }
        let session = unsafe { open_loopback() };
        let Some((client, capture, channels, sample_rate, bytes_per_sample, kind, _fmt_guard)) = session else {
            has_signal.store(false, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(300));
            continue;
        };
        let frame_stride = channels as usize * bytes_per_sample as usize;
        let (opened, mut looked) = (default_output_id(), std::time::Instant::now());
        'session: while !stop.load(Ordering::Relaxed) && !crate::power_lifecycle::is_suspended() {
            // the sound output was changed: this capture still listens to the old one, which is now silent
            if looked.elapsed() >= Duration::from_secs(1) {
                if default_output_id() != opened {
                    break;
                }
                looked = std::time::Instant::now();
            }
            let mut packet_frames = match unsafe { capture.GetNextPacketSize() } {
                Ok(n) => n,
                Err(_) => break,
            };
            if packet_frames == 0 {
                // Decay softly during short silence pockets
                raw = [0.0; NUM_BANDS];
                smooth_bands(&mut smoothed, &raw);
                if let Ok(mut g) = out.lock() {
                    *g = smoothed;
                }
                std::thread::sleep(crate::power_lifecycle::tier_duration(
                    Duration::from_millis(20),
                    Duration::from_millis(36),
                    Duration::from_millis(55),
                ));
                continue;
            }
            let mut had_samples = false;
            while packet_frames > 0 && !stop.load(Ordering::Relaxed) {
                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut frames_read = 0u32;
                let mut flags = 0u32;
                let hr = unsafe { capture.GetBuffer(&mut data_ptr, &mut frames_read, &mut flags, None, None) };
                if hr.is_err() {
                    std::thread::sleep(Duration::from_millis(20));
                    break 'session;
                }
                let silent = (flags & 0x2) != 0; // AUDCLNT_BUFFERFLAGS_SILENT
                let count = frames_read as usize;
                if count > 0 && !data_ptr.is_null() && !silent {
                    had_samples = true;
                    push_pcm_to_ring(&mut ring, data_ptr, count, channels as usize, frame_stride, kind);
                } else if silent && count > 0 {
                    let zeros = count.min(FFT_SIZE);
                    ring.copy_within(zeros.., 0);
                    ring[FFT_SIZE - zeros..].fill(0.0);
                }
                let _ = unsafe { capture.ReleaseBuffer(frames_read) };
                packet_frames = unsafe { capture.GetNextPacketSize() }.unwrap_or(0);
                if count == 0 {
                    break;
                }
            }
            if had_samples {
                compute_bands(&ring, sample_rate, &mut raw);
                smooth_bands(&mut smoothed, &raw);
                let active = smoothed.iter().any(|&v| v > 0.02);
                has_signal.store(active, Ordering::Relaxed);
                if let Ok(mut g) = out.lock() {
                    *g = smoothed;
                }
                std::thread::sleep(crate::power_lifecycle::tier_duration(
                    Duration::from_millis(16),
                    Duration::from_millis(33),
                    Duration::from_millis(50),
                ));
            } else {
                std::thread::sleep(crate::power_lifecycle::tier_duration(
                    Duration::from_millis(18),
                    Duration::from_millis(33),
                    Duration::from_millis(50),
                ));
            }
        }
        unsafe {
            let _ = client.Stop();
        }
    }
}

fn push_pcm_to_ring(ring: &mut [f32; FFT_SIZE], ptr: *const u8, frames: usize, ch: usize, stride: usize, kind: SampleKind) {
    let take = frames.min(FFT_SIZE);
    let skip = frames - take;
    if take < FFT_SIZE {
        ring.copy_within(take.., 0);
    }
    let dst = &mut ring[FFT_SIZE - take..];
    for f in 0..take {
        let base = unsafe { ptr.add((skip + f) * stride) };
        let mut sum = 0.0f32;
        for c in 0..ch {
            let v = match kind {
                SampleKind::F32 => unsafe { std::ptr::read_unaligned(base.add(c * 4) as *const f32) },
                SampleKind::I16 => unsafe { std::ptr::read_unaligned(base.add(c * 2) as *const i16) as f32 / 32768.0 },
                SampleKind::I32 => unsafe { (std::ptr::read_unaligned(base.add(c * 4) as *const i32) as f64 / 2147483648.0) as f32 },
            };
            sum += v;
        }
        dst[f] = sum / ch as f32;
    }
}

/// The id of the default sound output.
fn default_output_id() -> Option<String> {
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let id = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?.GetId().ok()?;
        let text = id.to_string().ok();
        CoTaskMemFree(Some(id.0 as *const c_void));
        text
    }
}

unsafe fn open_loopback() -> Option<(IAudioClient, IAudioCaptureClient, u16, u32, u16, SampleKind, CoTaskMemGuard)> {
    let enumerator: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok()?;
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }.ok()?;
    let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }.ok()?;
    let pwfx = unsafe { client.GetMixFormat() }.ok()?;
    let guard = CoTaskMemGuard(pwfx);
    let (ch, sr, bps, kind) = classify_format(pwfx)?;
    // 100ms ring in 100ns units = 1_000_000
    unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 1_000_000, 0, pwfx, None) }.ok()?;
    let capture: IAudioCaptureClient = unsafe { client.GetService() }.ok()?;
    unsafe { client.Start() }.ok()?;
    Some((client, capture, ch, sr, bps, kind, guard))
}

#[cfg(test)]
mod tests {
    use super::{FFT_SIZE, NUM_BANDS, compute_bands};

    #[test]
    fn sine_wave_peaks_in_matching_logarithmic_band() {
        let mut out = [0.0f32; NUM_BANDS];
        // Pure silence produces zeros
        compute_bands(&[0.0f32; FFT_SIZE], 48_000, &mut out);
        assert!(out.iter().all(|&v| v == 0.0));

        // 440 Hz tone peaks in lower-mid band; 5500 Hz peaks in upper band
        let low: Vec<f32> = (0..FFT_SIZE).map(|i| 0.5 * (std::f32::consts::TAU * 440.0 * i as f32 / 48_000.0).sin()).collect();
        let mut low_bands = [0.0f32; NUM_BANDS];
        compute_bands(&low, 48_000, &mut low_bands);
        let low_peak = low_bands.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;

        let high: Vec<f32> = (0..FFT_SIZE).map(|i| 0.5 * (std::f32::consts::TAU * 5500.0 * i as f32 / 48_000.0).sin()).collect();
        let mut high_bands = [0.0f32; NUM_BANDS];
        compute_bands(&high, 48_000, &mut high_bands);
        let high_peak = high_bands.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;

        assert!(low_bands[low_peak] > 0.5, "440 Hz tone should produce strong band energy");
        assert!(high_bands[high_peak] > 0.5, "5500 Hz tone should produce strong band energy");
        assert!(high_peak > low_peak + 4, "5500 Hz peak ({high_peak}) should sit well above 440 Hz peak ({low_peak})");
    }
}
