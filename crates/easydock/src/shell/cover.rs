use gpui_kit::{App, WindowId};

pub fn refresh_dock_windows(_cx: &mut App) {}
pub fn layout_changed(_cx: &mut App) {}
pub fn on_settings(_cx: &mut App) {}
pub fn stop(_cx: &mut App) {}
pub fn shell_changed(_cx: &mut App) {}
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
