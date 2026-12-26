//! Optional silent local video on the desktop's wallpaper layer.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Media::MediaFoundation::{
    IMFPMediaPlayer, IMFPMediaPlayerCallback, IMFPMediaPlayerCallback_Impl, MF_MT_MAJOR_TYPE,
    MFP_EVENT_HEADER, MFP_EVENT_TYPE_MEDIAITEM_SET, MFP_EVENT_TYPE_PLAYBACK_ENDED,
    MFP_OPTION_FREE_THREADED_CALLBACK, MFP_POSITIONTYPE_100NS, MFPCreateMediaPlayer,
    MFMediaType_Video,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantToGUID};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetClientRect, IsWindow, MSG, PM_REMOVE,
    PeekMessageW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
    ShowWindow, TranslateMessage, WS_CHILD, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
};
use windows::core::{BOOL, PCWSTR, w};
use windows_core::implement;

/// Dropping the handle tells the background player to shut down.
pub struct VideoWallpaper {
    _keep_running: Sender<()>,
}

#[derive(Clone, Copy)]
enum Event {
    Ready,
    Ended,
    Error,
}

#[implement(IMFPMediaPlayerCallback)]
struct Callback(Sender<Event>);

impl IMFPMediaPlayerCallback_Impl for Callback_Impl {
    fn OnMediaPlayerEvent(&self, header: *const MFP_EVENT_HEADER) {
        let Some(header) = (unsafe { header.as_ref() }) else { return };
        let event = if header.hrEvent.is_err() {
            Event::Error
        } else if header.eEventType == MFP_EVENT_TYPE_MEDIAITEM_SET {
            Event::Ready
        } else if header.eEventType == MFP_EVENT_TYPE_PLAYBACK_ENDED {
            Event::Ended
        } else {
            return;
        };
        let _ = self.0.send(event);
    }
}

impl VideoWallpaper {
    pub fn start(path: PathBuf) -> std::io::Result<Self> {
        let (keep_running, stop) = mpsc::channel();
        std::thread::Builder::new().name("video-wallpaper".into()).spawn(move || {
            if let Err(error) = play(&path, &stop) {
                // File names may contain private information.
                log::warn!("video wallpaper stopped: {error:#}");
            }
        })?;
        Ok(Self { _keep_running: keep_running })
    }
}

struct Player(IMFPMediaPlayer);
impl Drop for Player {
    fn drop(&mut self) {
        unsafe { let _ = self.0.Shutdown(); }
    }
}

struct Surface(HWND);
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe { let _ = DestroyWindow(self.0); }
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize(); }
    }
}

fn paused() -> bool {
    use crate::power_lifecycle as power;
    power::is_suspended() || power::in_wake_window(power::Wake::Tray.ms())
        || power::is_energy_saver() || crate::dock::fullscreen::on_primary()
}

fn play(path: &Path, stop: &Receiver<()>) -> Result<()> {
    ensure!(path.is_file(), "the video file is missing");
    while paused() {
        if stop.recv_timeout(Duration::from_millis(500)) == Err(mpsc::RecvTimeoutError::Disconnected) {
            return Ok(());
        }
    }
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _apartment = Apartment;
    let parent = super::wallhost::video_parent().context("no desktop wallpaper layer is available")?;
    let surface = Surface(unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, w!("STATIC"), w!(""),
            WS_CHILD, 0, 0, 1, 1, Some(parent), None, None, None,
        )?
    });
    let (tx, events) = mpsc::channel();
    let callback: IMFPMediaPlayerCallback = Callback(tx).into();
    let mut player = None;
    unsafe { MFPCreateMediaPlayer(PCWSTR::null(), false, MFP_OPTION_FREE_THREADED_CALLBACK, &callback, Some(surface.0), Some(&mut player))? };
    let player = Player(player.context("could not create a media player")?);
    let player = &player.0;
    let wide: Vec<_> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut item = None;
    unsafe {
        // No audio stream is selected. Mute the player as a second layer before loading media.
        player.SetMute(true)?;
        player.CreateMediaItemFromURL(PCWSTR(wide.as_ptr()), true, 0, Some(&mut item))?;
    }
    let item = item.context("the video format could not be opened")?;
    let mut has_video = false;
    unsafe {
        for index in 0..item.GetNumberOfStreams()? {
            let major = item.GetStreamAttribute(index, &MF_MT_MAJOR_TYPE)?;
            let selected = !has_video && PropVariantToGUID(&major)? == MFMediaType_Video;
            has_video |= selected;
            item.SetStreamSelection(index, selected)?;
        }
        ensure!(has_video, "the file has no video stream");
        let mut audio_selected = BOOL::default();
        item.HasAudio(None, Some(&mut audio_selected))?;
        ensure!(!audio_selected.as_bool(), "could not disable the audio stream");
        player.SetMediaItem(&item)?;
    }

    let opening = Instant::now();
    let mut ready = false;
    let mut ended = false;
    let mut playing = false;
    let mut size = (0, 0);
    loop {
        if matches!(stop.try_recv(), Err(TryRecvError::Disconnected)) {
            return Ok(());
        }
        if !unsafe { IsWindow(Some(parent)) }.as_bool() {
            return Ok(());
        }
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        for event in events.try_iter() {
            match event {
                Event::Ready => ready = true,
                Event::Ended => ended = true,
                Event::Error => anyhow::bail!("Windows could not decode the video"),
            }
        }
        if !ready {
            ensure!(opening.elapsed() < Duration::from_secs(10), "the player did not become ready");
        } else if !paused() {
            let mut bounds = RECT::default();
            unsafe { GetClientRect(parent, &mut bounds)? };
            let next_size = (bounds.right, bounds.bottom);
            if next_size.0 > 0 && next_size.1 > 0 && next_size != size {
                unsafe {
                    SetWindowPos(surface.0, None, 0, 0, next_size.0, next_size.1, SWP_NOACTIVATE | SWP_NOZORDER)?;
                    player.UpdateVideo()?;
                }
                size = next_size;
            }
            if ended {
                unsafe {
                    player.SetPosition(&MFP_POSITIONTYPE_100NS, &PROPVARIANT::from(0i64))?;
                    player.Play()?;
                }
                ended = false;
            }
            if !playing {
                unsafe {
                    player.Play()?;
                    let _ = ShowWindow(surface.0, SW_SHOWNOACTIVATE);
                }
                playing = true;
            }
        } else if playing {
            unsafe {
                player.Pause()?;
                let _ = ShowWindow(surface.0, SW_HIDE);
            }
            playing = false;
        }
        if stop.recv_timeout(Duration::from_millis(250)) == Err(mpsc::RecvTimeoutError::Disconnected) {
            return Ok(());
        }
    }
}
