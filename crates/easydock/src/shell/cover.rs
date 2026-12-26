use gpui_kit::{App, Global, WindowId};
use rf_win::desktop::video_wallpaper::VideoWallpaper;

struct Wallpaper {
    path: String,
    _video: VideoWallpaper,
}

impl Global for Wallpaper {}

/// Ask for a local file without holding the Settings window during the file dialog.
pub fn choose_video(cx: &mut App) {
    let (tx, rx) = futures::channel::oneshot::channel();
    rf_win::sta::run(move |owner| {
        let filters = [("MP4 video", "*.mp4;*.m4v")];
        let _ = tx.send(rf_win::dialogs::pick(owner, "Choose a video wallpaper", rf_win::dialogs::Pick::File { filters: &filters }));
    });
    cx.spawn(async move |cx| {
        if let Ok(Some(path)) = rx.await {
            cx.update(|cx| crate::settings::update(cx, |settings| {
                settings.desktop_video_path = path.to_string_lossy().into_owned();
                settings.desktop_video_paused = false;
            }));
        }
    }).detach();
}

pub fn refresh_dock_windows(_cx: &mut App) {}
pub fn layout_changed(_cx: &mut App) {}
pub fn on_settings(cx: &mut App) {
    let Some(settings) = cx.try_global::<crate::settings::Settings>() else { return };
    let path = settings.desktop_video_path.clone();
    let enabled = !path.is_empty() && !settings.desktop_video_paused;
    if enabled && cx.try_global::<Wallpaper>().is_some_and(|current| current.path == path) {
        return;
    }
    stop(cx);
    if enabled {
        match VideoWallpaper::start(path.clone().into()) {
            Ok(video) => cx.set_global(Wallpaper { path, _video: video }),
            Err(error) => log::warn!("could not start the video wallpaper worker: {error}"),
        }
    }
}

pub fn stop(cx: &mut App) {
    if cx.has_global::<Wallpaper>() {
        cx.remove_global::<Wallpaper>();
    }
}

pub fn shell_changed(cx: &mut App) {
    stop(cx);
    on_settings(cx);
}
pub fn only_these_left(open: &[WindowId], mine: &[WindowId], extra: &[WindowId]) -> bool {
    open.iter().all(|id| mine.contains(id) || extra.contains(id))
}
pub fn window_ids(_cx: &App) -> Vec<WindowId> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::only_these_left;

    #[test]
    fn open_islands_prevent_only_these_left_shutdown() {
        let island_a = gpui_kit::WindowId::from(1u64);
        let widget_b = gpui_kit::WindowId::from(2u64);
        let panel_c = gpui_kit::WindowId::from(3u64);
        assert!(!only_these_left(&[island_a, widget_b], &[widget_b, panel_c], &[]));
        assert!(only_these_left(&[widget_b], &[widget_b, panel_c], &[]));
        assert!(only_these_left(&[], &[widget_b], &[]));
    }
}
