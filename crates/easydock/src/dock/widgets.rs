//! Desktop EasyWidgets orchestrator & Resonance Studio (Spotify / Now Playing desktop widget).
//! Hosts up to 3 independent, replaceable, multi-monitor draggable widgets on the desktop layer:
//! - Clock (9 separate carbon-copy styles in `widgets_clocks.rs`)
//! - Weather (3 separate carbon-copy styles in `widgets_weather.rs`)
//! - Now Playing / Resonance Studio (carbon copy of `72358920`, integrated here)

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::clock;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;
use rf_win::dock::monitors;
use rf_win::dock::panel as geo;
use rf_win::sysstatus::{audio, media::{self, Transport}};

use super::host;
use super::plan;
use super::widgets_clocks::{ClockLayerCache, clock_size, render_clock};
use super::widgets_weather::{WeatherLayerCache, render_weather, weather_size};

#[derive(Clone, Copy, PartialEq, Eq)]
enum WidgetKind {
    Clock,
    Weather,
    NowPlaying,
}

struct WidgetSlot {
    kind: WidgetKind,
    handle: WindowHandle<WidgetView>,
    hwnd: isize,
    size: (f32, f32),
    wx: i32,
    wy: i32,
}

struct WidgetsHost {
    slots: Vec<WidgetSlot>,
    restack_task: Option<Task<()>>,
}
impl Global for WidgetsHost {}

const NOW_PLAYING_SIZE: (f32, f32) = (442.0, 206.0);

pub fn window_ids(cx: &App) -> Vec<WindowId> {
    cx.try_global::<WidgetsHost>()
        .map(|h| h.slots.iter().map(|s| s.handle.window_id()).collect())
        .unwrap_or_default()
}

pub(super) fn on_settings(cx: &mut App) {
    sync(cx);
}

pub(super) fn refresh(cx: &mut App) {
    sync(cx);
}

pub(super) fn stop(cx: &mut App) {
    if !cx.has_global::<WidgetsHost>() {
        return;
    }
    let host = cx.remove_global::<WidgetsHost>();
    for s in host.slots {
        let _ = s.handle.update(cx, |_, window, _| window.remove_window());
    }
}

fn desktop_union(home_work: Rect) -> Rect {
    let displays = monitors::displays();
    if displays.is_empty() {
        return home_work;
    }
    let mut left = home_work.left;
    let mut top = home_work.top;
    let mut right = home_work.right;
    let mut bottom = home_work.bottom;
    for d in displays {
        left = left.min(d.info.rect.left);
        top = top.min(d.info.rect.top);
        right = right.max(d.info.rect.right);
        bottom = bottom.max(d.info.rect.bottom);
    }
    Rect::new(left, top, right, bottom)
}

fn clamp_widget_rect(bounds: Rect, x: i32, y: i32, w: i32, h: i32) -> Rect {
    let max_x = (bounds.right - w).max(bounds.left);
    let max_y = (bounds.bottom - h).max(bounds.top);
    Rect::from_xywh(x.clamp(bounds.left, max_x), y.clamp(bounds.top, max_y), w.max(1), h.max(1))
}

fn sync(cx: &mut App) {
    let cfg = cx
        .try_global::<crate::settings::Settings>()
        .map(|s| s.dock_widgets)
        .unwrap_or_default();

    let mut wanted: Vec<(WidgetKind, (f32, f32), i32, i32)> = Vec::new();
    if cfg.clock_enabled {
        wanted.push((WidgetKind::Clock, clock_size(cfg.clock_style), cfg.clock_x, cfg.clock_y));
    }
    if cfg.weather_enabled {
        wanted.push((WidgetKind::Weather, weather_size(cfg.weather_style), cfg.weather_x, cfg.weather_y));
    }
    if cfg.now_playing_enabled {
        wanted.push((WidgetKind::NowPlaying, NOW_PLAYING_SIZE, cfg.now_playing_x, cfg.now_playing_y));
    }

    if wanted.is_empty() {
        stop(cx);
        return;
    }

    if !cx.has_global::<WidgetsHost>() {
        cx.set_global(WidgetsHost { slots: Vec::new(), restack_task: None });
    }

    // Remove disabled slots cleanly without refreshing unrelated windows.
    let mut removed = Vec::new();
    cx.update_global::<WidgetsHost, _>(|h, _| {
        h.slots.retain(|s| {
            let keep = wanted.iter().any(|(k, _, _, _)| *k == s.kind);
            if !keep {
                removed.push(s.handle);
            }
            keep
        });
    });
    for h in removed {
        let _ = h.update(cx, |_, window, _| window.remove_window());
    }

    let Some((scale, work)) = host::home_work(cx) else { return };
    let bounds = desktop_union(work);
    let display = cx.primary_display().map(|d| d.id());

    for (kind, sz, wx, wy) in wanted {
        let exists = cx.global::<WidgetsHost>().slots.iter().position(|s| s.kind == kind);
        let w_px = (sz.0 * scale).round() as i32;
        let h_px = (sz.1 * scale).round() as i32;
        let raw_x = work.left + (wx as f32 * scale).round() as i32;
        let raw_y = work.top + (wy as f32 * scale).round() as i32;
        let rect = clamp_widget_rect(bounds, raw_x, raw_y, w_px, h_px);

        match exists {
            Some(idx) => {
                let (slot_hwnd, slot_handle, old_sz, old_xy) = {
                    let s = &cx.global::<WidgetsHost>().slots[idx];
                    (s.hwnd, s.handle, s.size, (s.wx, s.wy))
                };
                let size_changed = old_sz != sz;
                let pos_changed = old_xy != (wx, wy);
                if size_changed || pos_changed {
                    cx.update_global::<WidgetsHost, _>(|h, _| {
                        h.slots[idx].size = sz;
                        h.slots[idx].wx = wx;
                        h.slots[idx].wy = wy;
                    });
                }
                let _ = slot_handle.update(cx, |v, _, cx| {
                    v.size = sz;
                    cx.notify();
                });
                if (size_changed || pos_changed) && slot_hwnd != 0 {
                    host::on_message_loop(cx, move || {
                        island::place_desktop(slot_hwnd, rect);
                    });
                }
            }
            None => {
                let (lx, ly, lw, lh) = plan::logical(rect, scale);
                let opts = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(lx), px(ly)), size(px(lw), px(lh))))),
                    window_min_size: Some(size(px(1.0), px(1.0))),
                    display_id: display,
                    titlebar: None,
                    focus: false,
                    show: false, // Zero-blink reveal via `island::show_desktop` after desktop-layer placement!
                    kind: WindowKind::PopUp,
                    is_movable: false,
                    is_resizable: false,
                    is_minimizable: false,
                    window_background: WindowBackgroundAppearance::Transparent,
                    ..Default::default()
                };
                if let Ok(handle) = cx.open_window(opts, move |window, cx| {
                    window.on_window_should_close(cx, |_, _| false);
                    let hwnd = crate::look::window::hwnd_of(window);
                    cx.new(|cx| {
                        cx.observe_global::<super::weather_state::WeatherState>(|_, cx| cx.notify()).detach();
                        cx.observe_global::<super::sysstate::SysState>(|_, cx| cx.notify()).detach();
                        WidgetView::new(kind, hwnd, sz)
                    })
                }) {
                    let hwnd = handle.update(cx, |v, _, _| v.hwnd).unwrap_or(0);
                    if hwnd != 0 {
                        host::on_message_loop(cx, move || {
                            island::show_desktop(hwnd, rect);
                        });
                    }
                    cx.update_global::<WidgetsHost, _>(|h, _| {
                        h.slots.push(WidgetSlot { kind, handle, hwnd, size: sz, wx, wy });
                    });
                }
            }
        }
    }

    // Gentle desktop z-order keepalive (restores below apps cleanly after Win+D).
    let needs_watch = cx.global::<WidgetsHost>().restack_task.is_none();
    if needs_watch {
        let task = cx.spawn(async move |cx| loop {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let hwnds: Vec<isize> = cx.update(|cx| {
                cx.try_global::<WidgetsHost>()
                    .map(|h| h.slots.iter().map(|s| s.hwnd).filter(|&w| w != 0).collect())
                    .unwrap_or_default()
            });
            if hwnds.is_empty() {
                break;
            }
            cx.update(|cx| {
                host::on_message_loop(cx, move || {
                    for hwnd in hwnds {
                        island::restack_desktop(hwnd);
                    }
                });
            });
        });
        cx.update_global::<WidgetsHost, _>(|h, _| h.restack_task = Some(task));
    }
}

struct DragState {
    start_cursor: (i32, i32),
    start_win_xy: (i32, i32),
}

struct WidgetView {
    kind: WidgetKind,
    hwnd: isize,
    size: (f32, f32),
    t0: Instant,
    drag: Option<DragState>,
    art: Option<(u64, Arc<RenderImage>)>,
    shuffle_ui: bool,
    repeat_ui: rf_win::sysstatus::media::RepeatMode,
    clock_cache: ClockLayerCache,
    weather_cache: WeatherLayerCache,
}

impl WidgetView {
    fn new(kind: WidgetKind, hwnd: isize, size: (f32, f32)) -> Self {
        Self {
            kind,
            hwnd,
            size,
            t0: Instant::now(),
            drag: None,
            art: None,
            shuffle_ui: false,
            repeat_ui: rf_win::sysstatus::media::RepeatMode::Off,
            clock_cache: ClockLayerCache::default(),
            weather_cache: WeatherLayerCache::default(),
        }
    }

    fn begin_drag(&mut self, cx: &mut Context<Self>) {
        let Some(c0) = geo::cursor() else { return };
        let Some((scale, work)) = host::home_work(cx) else { return };
        let cfg = cx.try_global::<crate::settings::Settings>().map(|s| s.dock_widgets).unwrap_or_default();
        let (wx, wy) = match self.kind {
            WidgetKind::Clock => (cfg.clock_x, cfg.clock_y),
            WidgetKind::Weather => (cfg.weather_x, cfg.weather_y),
            WidgetKind::NowPlaying => (cfg.now_playing_x, cfg.now_playing_y),
        };
        let sx = work.left + (wx as f32 * scale).round() as i32;
        let sy = work.top + (wy as f32 * scale).round() as i32;
        self.drag = Some(DragState { start_cursor: c0, start_win_xy: (sx, sy) });
        let hwnd = self.hwnd;
        let sz = self.size;
        let kind = self.kind;
        cx.spawn(async move |this, cx| {
            let mut last_xy = (wx, wy);
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let down = geo::any_button_down();
                let cursor = geo::cursor();
                let cont = cx.update(|cx| {
                    let Some((sc, wk)) = host::home_work(cx) else { return false };
                    let bounds = desktop_union(wk);
                    let Some((cx0, cy0, sx0, sy0)) = this
                        .update(cx, |v, _| v.drag.as_ref().map(|d| (d.start_cursor.0, d.start_cursor.1, d.start_win_xy.0, d.start_win_xy.1)))
                        .ok()
                        .flatten()
                    else {
                        return false;
                    };
                    if !down {
                        let _ = this.update(cx, |v, _| v.drag = None);
                        let (lx, ly) = last_xy;
                        // Persist directly without refreshing windows so dropping a widget never blinks the shell.
                        if cx.has_global::<crate::settings::Settings>() {
                            cx.update_global::<crate::settings::Settings, _>(|st, _| match kind {
                                WidgetKind::Clock => {
                                    st.dock_widgets.clock_x = lx;
                                    st.dock_widgets.clock_y = ly;
                                }
                                WidgetKind::Weather => {
                                    st.dock_widgets.weather_x = lx;
                                    st.dock_widgets.weather_y = ly;
                                }
                                WidgetKind::NowPlaying => {
                                    st.dock_widgets.now_playing_x = lx;
                                    st.dock_widgets.now_playing_y = ly;
                                }
                            });
                            if let Some(h) = cx.try_global::<WidgetsHost>() {
                                let _ = h;
                                cx.update_global::<WidgetsHost, _>(|h, _| {
                                    if let Some(slot) = h.slots.iter_mut().find(|s| s.kind == kind) {
                                        slot.wx = lx;
                                        slot.wy = ly;
                                    }
                                });
                            }
                            let snapshot = cx.global::<crate::settings::Settings>().clone();
                            std::thread::spawn(move || snapshot.save());
                        }
                        return false;
                    }
                    if let Some((mx, my)) = cursor {
                        let w_px = (sz.0 * sc).round() as i32;
                        let h_px = (sz.1 * sc).round() as i32;
                        let clamped = clamp_widget_rect(bounds, sx0 + (mx - cx0), sy0 + (my - cy0), w_px, h_px);
                        last_xy = (((clamped.left - wk.left) as f32 / sc).round() as i32, ((clamped.top - wk.top) as f32 / sc).round() as i32);
                        host::on_message_loop(cx, move || {
                            island::place_desktop(hwnd, clamped);
                        });
                    }
                    true
                });
                if !cont {
                    break;
                }
            }
        })
        .detach();
    }

    fn render_now_playing(&mut self, elapsed_s: f32, cx: &mut Context<Self>) -> AnyElement {
        use rf_win::sysstatus::media::RepeatMode;
        let sys = cx.try_global::<super::sysstate::SysState>();
        let media_snap = sys.and_then(|s| s.media.clone()).unwrap_or_default();
        let (session, timeline) = (media_snap.session, media_snap.timeline);
        let sources = media_snap.sources;
        let source_idx = media_snap.source;
        let playing = session.as_ref().is_some_and(|s| s.playing);
        let has_track = session.as_ref().is_some_and(|s| !s.title.trim().is_empty());

        if let Some(a) = session.as_ref().and_then(|s| s.artwork.as_ref()) {
            if self.art.as_ref().map(|(id, _)| *id) != Some(a.id) {
                let buf = image::RgbaImage::from_raw(a.size, a.size, a.bgra.clone());
                self.art = buf.map(|b| (a.id, Arc::new(RenderImage::new(vec![image::Frame::new(b)]))));
            }
        } else {
            self.art = None;
        }
        let art = self.art.as_ref().map(|(_, img)| img.clone());

        let title = session
            .as_ref()
            .filter(|s| !s.title.trim().is_empty())
            .map(|s| s.title.clone())
            .unwrap_or_else(|| String::from("Resonance Studio"));
        let artist = session
            .as_ref()
            .filter(|s| !s.artist.trim().is_empty())
            .map(|s| s.artist.clone())
            .unwrap_or_else(|| String::from("Ready for Spotify, YouTube or Music"));
        let album = session
            .as_ref()
            .map(|s| s.album.trim().to_string())
            .unwrap_or_default();
        let app = session
            .as_ref()
            .filter(|s| !s.app.trim().is_empty())
            .map(|s| s.app.clone())
            .unwrap_or_else(|| String::from("Desktop Audio"));
        let can_prev = session.as_ref().is_some_and(|s| s.can_previous);
        let can_next = session.as_ref().is_some_and(|s| s.can_next);
        let can_seek = session.as_ref().is_some_and(|s| s.can_seek) || timeline.is_some_and(|t| t.duration_ms > 0);
        let rate = session.as_ref().and_then(|s| s.playback_rate).filter(|r| (*r - 1.0).abs() > 0.05);

        let now_inst = Instant::now();
        let pos_ms = timeline.map(|tl| tl.position_at(now_inst, playing));
        let dur_ms = timeline.map(|tl| tl.duration_ms);
        let dur_ms_val = dur_ms.unwrap_or(0);
        let frac = timeline.map_or(0.0, |tl| tl.fraction_at(now_inst, playing)).clamp(0.0, 1.0);

        let audio_snap = sys.and_then(|s| s.audio.clone()).or_else(audio::snapshot);
        let vol_frac = audio_snap.as_ref().map_or(0.65, |a| if a.muted { 0.0 } else { audio::volume_to_slider(a.volume) });
        let vol_pct = audio_snap.as_ref().map_or(65, |a| if a.muted { 0 } else { audio::percent(a.volume) });
        let is_muted = audio_snap.as_ref().is_some_and(|a| a.muted);
        let out_dev = audio_snap
            .as_ref()
            .map(|a| a.device.trim())
            .filter(|d| !d.is_empty())
            .unwrap_or("Output Audio")
            .to_string();

        let cyan: Hsla = rgb(0x67E8F9).into();
        let deep_cyan: Hsla = rgb(0x38BDF8).into();
        let phase = elapsed_s * if playing { 5.2 } else { 0.8 };
        let amp_scale = if playing { 1.0 } else { 0.22 };

        // Live 38-bar cyan spectrum waveform canvas (matching screenshot 72358920)
        let waveform = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let ox = f32::from(bounds.origin.x);
                let oy = f32::from(bounds.origin.y);
                let w = f32::from(bounds.size.width);
                let h = f32::from(bounds.size.height);
                let mid_y = oy + h * 0.5;
                let bars = 38usize;
                let step = w / bars as f32;
                for i in 0..bars {
                    let u = i as f32 / (bars - 1) as f32;
                    let envelope = (u * std::f32::consts::PI).sin().powf(0.65);
                    let cluster = 0.45 + 0.55 * (u * 15.0 - phase * 0.4).sin().abs();
                    let motion = (phase + i as f32 * 0.55).sin() * 0.45 + (phase * 1.7 - i as f32 * 0.9).cos() * 0.55;
                    let h_bar = ((motion.abs() * 0.72 + 0.16) * cluster * envelope * amp_scale * (h - 4.0)).clamp(3.0, h - 3.0);
                    let bx = ox + i as f32 * step + step * 0.45;
                    let mut pb = PathBuilder::stroke(px(2.4));
                    pb.move_to(point(px(bx), px(mid_y - h_bar * 0.5)));
                    pb.line_to(point(px(bx), px(mid_y + h_bar * 0.5)));
                    if let Ok(p) = pb.build() {
                        let col = if i % 4 == 1 { rgb(0xBAE6FD).into() } else { deep_cyan };
                        window.paint_path(p, Hsla { a: 0.45 + 0.50 * envelope, ..col });
                    }
                }
            },
        )
        .w_full()
        .h(px(34.0));

        // Aurora fallback artwork canvas when no external album cover is active
        let aurora_art = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let ox = f32::from(bounds.origin.x);
                let oy = f32::from(bounds.origin.y);
                let w = f32::from(bounds.size.width);
                let h = f32::from(bounds.size.height);
                for ribbon in 0..5 {
                    let mut pb = PathBuilder::stroke(px(14.0));
                    for step in 0..=14 {
                        let u = step as f32 / 14.0;
                        let px_x = ox + u * w;
                        let px_y = oy + h * (0.28 + ribbon as f32 * 0.12) + (u * 5.0 + elapsed_s * 0.6 + ribbon as f32).sin() * 14.0;
                        if step == 0 { pb.move_to(point(px(px_x), px(px_y))); } else { pb.line_to(point(px(px_x), px(px_y))); }
                    }
                    if let Ok(p) = pb.build() {
                        let col: Hsla = match ribbon % 3 {
                            0 => rgba(0x38BDF844).into(),
                            1 => rgba(0x818CF844).into(),
                            _ => rgba(0xA855F744).into(),
                        };
                        window.paint_path(p, col);
                    }
                }
            },
        )
        .size_full();

        let cover_ring = 0.28 + if playing { 0.30 * (elapsed_s * 3.0).sin().abs() } else { 0.0 };
        let cover = div()
            .relative()
            .size(px(130.0))
            .flex_shrink_0()
            .rounded(px(14.0))
            .overflow_hidden()
            .bg(rgb(0x162238))
            .border_1()
            .border_color(Hsla { a: cover_ring, ..cyan })
            .when_some(art.clone(), |d, img| d.child(gpui_kit::img(img).size(px(130.0))))
            .when(art.is_none(), |d| {
                d.child(div().absolute().inset_0().child(aurora_art))
                    .child(
                        v_flex()
                            .p(px(10.0))
                            .gap(px(2.0))
                            .child(div().text_size(px(12.0)).font_weight(FontWeight::BOLD).text_color(rgb(0xF8FAFC)).child("Resonance"))
                            .child(div().text_size(px(9.5)).text_color(rgba(0xE2E8F0AA)).child(app.clone())),
                    )
            })
            // Bottom-right "HQ • 24-bit" frosted capsule
            .child(
                div()
                    .absolute()
                    .bottom(px(8.0))
                    .right(px(8.0))
                    .px(px(7.0))
                    .py(px(2.5))
                    .rounded(px(6.0))
                    .bg(rgba(0x0B101ACC))
                    .border_1()
                    .border_color(rgba(0xFFFFFF2A))
                    .text_size(px(8.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(0xE2E8F0))
                    .child(match (playing, rate) {
                        (_, Some(r)) => format!("{r:.2}x • HQ"),
                        (true, None) => String::from("HQ • 24-bit"),
                        (false, None) => String::from("HQ • Standby"),
                    }),
            );

        let shuffle_on = session.as_ref().and_then(|s| s.shuffle).unwrap_or(self.shuffle_ui);
        let repeat_mode = session.as_ref().and_then(|s| s.repeat).unwrap_or(self.repeat_ui);
        let repeat_on = repeat_mode != RepeatMode::Off;
        let muted_col: Hsla = rgba(0xCBD5E199).into();

        // Shuffle & repeat bespoke vector icons
        let shuffle_glyph = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let ox = f32::from(bounds.origin.x) + 2.0;
                let oy = f32::from(bounds.origin.y) + 3.0;
                let w = f32::from(bounds.size.width) - 4.0;
                let h = f32::from(bounds.size.height) - 6.0;
                let col = if shuffle_on { cyan } else { muted_col };
                let mut a = PathBuilder::stroke(px(1.5));
                a.move_to(point(px(ox), px(oy + h)));
                a.line_to(point(px(ox + w * 0.45), px(oy)));
                a.line_to(point(px(ox + w), px(oy)));
                let mut b = PathBuilder::stroke(px(1.5));
                b.move_to(point(px(ox), px(oy)));
                b.line_to(point(px(ox + w * 0.45), px(oy + h)));
                b.line_to(point(px(ox + w), px(oy + h)));
                if let Ok(p) = a.build() { window.paint_path(p, col); }
                if let Ok(p) = b.build() { window.paint_path(p, col); }
            },
        )
        .size(px(14.0));

        let repeat_glyph = div()
            .relative()
            .size(px(14.0))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let ox = f32::from(bounds.origin.x) + 2.0;
                        let oy = f32::from(bounds.origin.y) + 3.0;
                        let w = f32::from(bounds.size.width) - 4.0;
                        let h = f32::from(bounds.size.height) - 6.0;
                        let col = if repeat_on { cyan } else { muted_col };
                        let mut pb = PathBuilder::stroke(px(1.5));
                        pb.move_to(point(px(ox), px(oy + h * 0.4)));
                        pb.line_to(point(px(ox), px(oy)));
                        pb.line_to(point(px(ox + w), px(oy)));
                        pb.line_to(point(px(ox + w), px(oy + h)));
                        pb.line_to(point(px(ox), px(oy + h)));
                        if let Ok(p) = pb.build() { window.paint_path(p, col); }
                    },
                )
                .size_full(),
            )
            .when(repeat_mode == RepeatMode::Track, |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(-2.0))
                        .top(px(-2.0))
                        .size(px(8.5))
                        .rounded_full()
                        .bg(cyan)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(6.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0x0B101A))
                        .child("1"),
                )
            });

        div()
            .size_full()
            .relative()
            .rounded(px(22.0))
            .overflow_hidden()
            .bg(rgba(0x131924EE))
            .border_2()
            .border_color(rgba(0x94A3B855))
            .p(px(14.0))
            .flex()
            .flex_col()
            .justify_between()
            // Top & bottom subtle sapphire luminescence rim
            .child(div().absolute().top(px(0.0)).left(px(54.0)).right(px(54.0)).h(px(2.0)).bg(rgba(0x7DD3FC88)))
            .child(div().absolute().bottom(px(0.0)).left(px(54.0)).right(px(54.0)).h(px(2.0)).bg(rgba(0x38BDF866)))
            // Top Main Row: Cover + Metadata/Waveform/Transport
            .child(
                h_flex()
                    .w_full()
                    .gap(px(15.0))
                    .items_center()
                    .child(cover)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h(px(136.0))
                            .justify_between()
                            // Title + Spatial Audio / App Pill
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_start()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .w_full()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .text_size(px(16.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(rgb(0xFFFFFF))
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(cyan)
                                                    .child(if album.is_empty() { artist.clone() } else { format!("{artist} • {album}") }),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .id("npw-source")
                                            .flex_shrink_0()
                                            .px(px(8.0))
                                            .py(px(3.5))
                                            .gap(px(4.0))
                                            .rounded_full()
                                            .bg(rgba(0x38BDF81C))
                                            .border_1()
                                            .border_color(rgba(0x7DD3FC66))
                                            .items_center()
                                            .when(sources > 1, |d| {
                                                d.cursor_pointer().hover(|s| s.bg(rgba(0x38BDF833))).on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                    super::sysstate::media_next_source(cx);
                                                })
                                            })
                                            .child(Icon::new(L::Headphones).size(px(10.5)).text_color(cyan))
                                            .child(
                                                div()
                                                    .text_size(px(9.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(0xBAE6FD))
                                                    .child(if sources > 1 { format!("{app} • {}/{sources}", source_idx + 1) } else { format!("{app} • Live") }),
                                            ),
                                    ),
                            )
                            // Spectrum Waveform
                            .child(waveform)
                            // Seekable Progress Track + Clocks
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .id("npw-seek-bar")
                                            .relative()
                                            .w_full()
                                            .h(px(12.0))
                                            .flex()
                                            .items_center()
                                            .when(can_seek && dur_ms_val > 0, |d| {
                                                d.cursor_pointer().on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                                                    cx.stop_propagation();
                                                    let track_left = 159.0;
                                                    let track_w = (f32::from(window.viewport_size().width) - 14.0 - track_left).max(40.0);
                                                    let f = ((f32::from(ev.position.x) - track_left) / track_w).clamp(0.0, 1.0);
                                                    super::sysstate::media_seek((f * dur_ms_val as f32).round() as u64, cx);
                                                })
                                            })
                                            .child(
                                                div()
                                                    .relative()
                                                    .w_full()
                                                    .h(px(4.0))
                                                    .rounded_full()
                                                    .bg(rgba(0xFFFFFF1E))
                                                    .child(div().h_full().w(relative(frac)).rounded_full().bg(cyan))
                                                    .child(
                                                        div()
                                                            .absolute()
                                                            .top(px(-3.0))
                                                            .left(relative(frac))
                                                            .ml(px(-5.0))
                                                            .size(px(10.0))
                                                            .rounded_full()
                                                            .bg(rgb(0xE0F2FE))
                                                            .border_2()
                                                            .border_color(cyan),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .justify_between()
                                            .text_size(px(9.0))
                                            .text_color(muted_col)
                                            .child(pos_ms.map_or_else(|| String::from("0:00"), media::clock))
                                            .child(dur_ms.map_or_else(|| String::from("0:00"), media::clock)),
                                    ),
                            )
                            // Transport Controls + Drag Grip
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .id("npw-shuffle")
                                                    .size(px(24.0))
                                                    .rounded_full()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(rgba(0xFFFFFF14)))
                                                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                                        cx.stop_propagation();
                                                        let next = !shuffle_on;
                                                        me.shuffle_ui = next;
                                                        super::sysstate::media_shuffle(next, cx);
                                                        cx.notify();
                                                    }))
                                                    .child(shuffle_glyph),
                                            )
                                            .child(
                                                div()
                                                    .id("npw-prev")
                                                    .size(px(26.0))
                                                    .rounded_full()
                                                    .bg(rgba(0xFFFFFF12))
                                                    .border_1()
                                                    .border_color(rgba(0xFFFFFF22))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(rgba(0xFFFFFF22)))
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation();
                                                        super::sysstate::media_transport(Transport::Previous, cx);
                                                    })
                                                    .child(Icon::new(L::SkipBack).size(px(12.0)).text_color(if can_prev { rgb(0xFFFFFF).into() } else { muted_col })),
                                            )
                                            .child(
                                                div()
                                                    .id("npw-play")
                                                    .size(px(32.0))
                                                    .rounded_full()
                                                    .bg(rgba(0x38BDF82A))
                                                    .border_2()
                                                    .border_color(cyan)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(rgba(0x38BDF844)))
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation();
                                                        super::sysstate::media_transport(Transport::PlayPause, cx);
                                                    })
                                                    .child(Icon::new(if playing { L::Pause } else { L::Play }).size(px(14.0)).text_color(rgb(0xFFFFFF))),
                                            )
                                            .child(
                                                div()
                                                    .id("npw-next")
                                                    .size(px(26.0))
                                                    .rounded_full()
                                                    .bg(rgba(0xFFFFFF12))
                                                    .border_1()
                                                    .border_color(rgba(0xFFFFFF22))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(rgba(0xFFFFFF22)))
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation();
                                                        super::sysstate::media_transport(Transport::Next, cx);
                                                    })
                                                    .child(Icon::new(L::SkipForward).size(px(12.0)).text_color(if can_next { rgb(0xFFFFFF).into() } else { muted_col })),
                                            )
                                            .child(
                                                div()
                                                    .id("npw-repeat")
                                                    .size(px(24.0))
                                                    .rounded_full()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(rgba(0xFFFFFF14)))
                                                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                                        cx.stop_propagation();
                                                        let next = repeat_mode.next();
                                                        me.repeat_ui = next;
                                                        super::sysstate::media_repeat(next, cx);
                                                        cx.notify();
                                                    }))
                                                    .child(repeat_glyph),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap(px(5.0))
                                            .items_center()
                                            .child(div().text_size(px(9.0)).text_color(muted_col).child("Drag to move"))
                                            .child(
                                                v_flex()
                                                    .gap(px(2.0))
                                                    .children((0..3).map(move |_| {
                                                        h_flex()
                                                            .gap(px(2.0))
                                                            .child(div().size(px(2.0)).rounded_full().bg(muted_col))
                                                            .child(div().size(px(2.0)).rounded_full().bg(muted_col))
                                                    })),
                                            ),
                                    ),
                            ),
                    ),
            )
            // Bottom Divider + Source Note + Interactive Master Volume Slider
            .child(
                h_flex()
                    .w_full()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(rgba(0xFFFFFF1E))
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .items_center()
                            .child(Icon::new(L::Music).size(px(11.0)).text_color(cyan))
                            .child(
                                div()
                                    .max_w(px(265.0))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(9.5))
                                    .text_color(muted_col)
                                    .child(if has_track { format!("{app} • {out_dev} • {vol_pct}%") } else { format!("{out_dev} • {vol_pct}%") }),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .items_center()
                            .child(
                                div()
                                    .id("npw-mute")
                                    .size(px(20.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgba(0xFFFFFF14)))
                                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                        cx.stop_propagation();
                                        audio::set_muted(!is_muted);
                                    })
                                    .child(Icon::new(if is_muted { L::VolumeX } else { L::Volume2 }).size(px(12.0)).text_color(muted_col)),
                            )
                            .child(
                                div()
                                    .id("npw-vol-bar")
                                    .relative()
                                    .w(px(64.0))
                                    .h(px(12.0))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        let width_px = f32::from(window.viewport_size().width);
                                        let bar_right = width_px - 14.0;
                                        let bar_left = bar_right - 64.0;
                                        let frac = ((f32::from(ev.position.x) - bar_left) / 64.0).clamp(0.0, 1.0);
                                        if is_muted && frac > 0.01 {
                                            audio::set_muted(false);
                                        }
                                        audio::set_volume(frac);
                                    })
                                    .child(
                                        div()
                                            .relative()
                                            .w_full()
                                            .h(px(4.0))
                                            .rounded_full()
                                            .bg(rgba(0xFFFFFF22))
                                            .child(div().h_full().w(relative(vol_frac)).rounded_full().bg(cyan))
                                            .child(
                                                div()
                                                    .absolute()
                                                    .top(px(-2.5))
                                                    .left(relative(vol_frac))
                                                    .ml(px(-4.5))
                                                    .size(px(9.0))
                                                    .rounded_full()
                                                    .bg(rgb(0xFFFFFF))
                                                    .border_1()
                                                    .border_color(cyan),
                                            ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for WidgetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.request_animation_frame();
        let s = cx.try_global::<crate::settings::Settings>();
        let cfg = s.map(|st| st.dock_widgets).unwrap_or_default();
        let temp_f = s.is_some_and(|st| st.temp_unit_fahrenheit);
        let city = s.map(|st| st.dock_weather_city.clone()).unwrap_or_default();
        let elapsed_s = self.t0.elapsed().as_secs_f32();
        let scale = window.scale_factor();
        let lt = clock::local_time();

        let body: AnyElement = match self.kind {
            WidgetKind::Clock => {
                let obs = super::weather_state::current(cx);
                let temp_str = obs.map_or_else(|| String::from("--°"), |o| {
                    let t = if temp_f { o.temp_c * 9.0 / 5.0 + 32.0 } else { o.temp_c };
                    format!("{:.0}°{}", t, if temp_f { "F" } else { "C" })
                });
                let bat_pct = cx
                    .try_global::<super::sysstate::SysState>()
                    .and_then(|st| st.battery.percent);
                render_clock(&mut self.clock_cache, cfg.clock_style, scale, lt, elapsed_s, &temp_str, bat_pct)
            }
            WidgetKind::Weather => {
                let ws = cx.try_global::<super::weather_state::WeatherState>();
                let obs = ws.and_then(|w| w.observation);
                let ext = ws.and_then(|w| w.extended.as_ref());
                let coords = ws.and_then(|w| w.coords);
                let updated = ws.and_then(|w| w.updated_at);
                let resolved_city = ws
                    .map(|w| w.city.clone())
                    .filter(|c| !c.is_empty())
                    .unwrap_or(city);
                render_weather(&mut self.weather_cache, cfg.weather_style, scale, obs, ext, coords, updated, &resolved_city, temp_f, lt, elapsed_s)
            }
            WidgetKind::NowPlaying => self.render_now_playing(elapsed_s, cx),
        };

        div()
            .id("easywidget-root")
            .size_full()
            .cursor_grab()
            .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                cx.stop_propagation();
                me.begin_drag(cx);
            }))
            .child(body)
    }
}
