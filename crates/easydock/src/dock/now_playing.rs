//! EasyBar's Now Playing dialog: centered pill in EasyBar opens a dedicated rich media control card styled identically to Control
//! Centre & Start Menu (`PopupGlass::start_dock_panel`, `glass_watch::dock_panel_fill`, `crate::theme::RADIUS`, Emperor gold outline).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;
use rf_win::dock::panel as geo;
use rf_win::sysstatus::audio;
use rf_win::sysstatus::media::{self, RepeatMode, Transport};
use rf_win::sysstatus::spectrum::{self, SpectrumTap};

use super::backdrop::IslandGlass;
use super::host::{self, Kind, MonId};
use super::popup_win;
use super::split_motion::SpringTrack;
use crate::glass_watch::{self, PopupGlass};

/// The pill on the bar (logical px): fixed width so switching tracks never shifts EasyBar controls.
pub const PILL_W: f32 = 248.0;
pub const PILL_H: f32 = 22.0;
const CARD_W: f32 = 408.0;
const CARD_H: f32 = 290.0;
const CARD_PAD: f32 = 18.0;
const VOL_BAR_W: f32 = 96.0;
const WATCH_EVERY: Duration = Duration::from_millis(45);
const CLOSE_MS: u64 = 140;

struct NpHost {
    handle: Option<WindowHandle<NpView>>,
    hwnd: isize,
    mon: MonId,
    card_rect: Rect,
    pill_rect: Rect,
    shown: bool,
    serial: u64,
    watch: Option<Task<()>>,
}
impl Global for NpHost {}

fn host_mut(cx: &mut App) -> &mut NpHost {
    if !cx.has_global::<NpHost>() {
        cx.set_global(NpHost {
            handle: None,
            hwnd: 0,
            mon: MonId::HOME,
            card_rect: Rect::new(0, 0, 0, 0),
            pill_rect: Rect::new(0, 0, 0, 0),
            shown: false,
            serial: 0,
            watch: None,
        });
    }
    cx.global_mut::<NpHost>()
}

pub fn is_open(cx: &App) -> bool {
    cx.try_global::<NpHost>().is_some_and(|h| h.shown)
}

pub fn window_ids(cx: &App) -> Vec<WindowId> {
    cx.try_global::<NpHost>().and_then(|h| h.handle).map(|h| vec![h.window_id()]).unwrap_or_default()
}

/// The pill was clicked: opens or dismisses the Now Playing popup card.
pub fn toggle(mon: MonId, cx: &mut App) {
    if is_open(cx) {
        hide(cx);
    } else if has_active_media(cx) {
        show(mon, cx);
    }
}

/// True when SMTC currently has an actively playing session (never shown when paused/idle).
pub fn has_active_media(cx: &App) -> bool {
    cx.try_global::<super::sysstate::SysState>()
        .and_then(|s| s.media.as_ref())
        .and_then(|m| m.session.as_ref())
        .is_some_and(|s| s.playing && !s.title.trim().is_empty())
}

/// Dismisses the popup automatically if playback stopped past the pause grace window.
pub fn dismiss_if_idle(cx: &mut App) {
    if is_open(cx) && !has_active_media(cx) {
        hide(cx);
    }
}

pub fn hide(cx: &mut App) {
    let Some(h) = cx.try_global::<NpHost>() else { return };
    if !h.shown {
        return;
    }
    let (hwnd, handle) = (h.hwnd, h.handle);
    let host = host_mut(cx);
    host.shown = false;
    host.watch = None;
    host.serial += 1;
    let serial = host.serial;
    if let Some(handle) = handle {
        let _ = handle.update(cx, |v, window, cx| {
            v.close(cx);
            window.refresh();
        });
    }
    if hwnd != 0 {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_millis(CLOSE_MS)).await;
            cx.update(|cx| {
                if cx.try_global::<NpHost>().is_some_and(|h| h.serial == serial && !h.shown) {
                    if let Some(handle) = cx.try_global::<NpHost>().and_then(|h| h.handle) {
                        let _ = handle.update(cx, |v, _, _| v.release_glass());
                    }
                    host::on_message_loop(cx, move || geo::hide(hwnd));
                }
            });
        })
        .detach();
    }
}

fn show(mon: MonId, cx: &mut App) {
    let Some(glass) = host::visible_glass_rect_on(mon, Kind::Right, cx) else { return };
    let Some((scale, work)) = host::home_work(cx) else { return };
    let island_glass = host::island_glass(Kind::Right, cx).unwrap_or_else(|| Rc::new(RefCell::new(IslandGlass::new())));

    let (cw, ch) = ((CARD_W * scale).round() as i32, (CARD_H * scale).round() as i32);
    let (pw, ph) = ((PILL_W * scale).round() as i32, (PILL_H * scale).round() as i32);
    let gap = (8.0 * scale).round() as i32;
    let centre = glass.left + glass.width() / 2;
    let left = (centre - cw / 2).clamp(work.left + gap, (work.right - gap - cw).max(work.left));
    let top = (glass.bottom + gap).min((work.bottom - gap - ch).max(work.top));
    let card = Rect::from_xywh(left, top, cw.max(1), ch.max(1));
    let pill = Rect::from_xywh(centre - pw / 2, glass.top + (glass.height() - ph) / 2, pw, ph);

    let handle = match host_mut(cx).handle {
        Some(h) => h,
        None => {
            let display = cx.primary_display().map(|d| d.id());
            let ig = island_glass.clone();
            let Some(h) = popup_win::open_hidden(
                (CARD_W, CARD_H),
                display,
                card,
                scale,
                hide,
                move |window, _cx| {
                    let hwnd = crate::look::window::hwnd_of(window);
                    let _ = island::make_popup(hwnd);
                    NpView::new(hwnd, ig)
                },
                cx,
            ) else {
                return;
            };
            let hwnd = h.update(cx, |v, _, _| v.hwnd).unwrap_or(0);
            let st = host_mut(cx);
            st.handle = Some(h);
            st.hwnd = hwnd;
            h
        }
    };

    let hwnd = host_mut(cx).hwnd;
    {
        let st = host_mut(cx);
        st.shown = true;
        st.mon = mon;
        st.card_rect = card;
        st.pill_rect = pill;
        st.serial += 1;
    }

    let (emp, emp_dark) = super::host::effective_panel_emperor(cx);
    let _ = handle.update(cx, |v, window, cx| {
        v.island = island_glass;
        let dark = if emp { emp_dark } else { v.island.borrow().dark() };
        v.open(dark, cx);
        window.refresh();
    });
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            island::place(hwnd, card);
            island::set_visible(hwnd, true);
            island::raise(hwnd);
        });
    }

    let watch = cx.spawn(async move |cx| {
        let mut was_down = geo::any_button_down();
        loop {
            cx.background_executor().timer(WATCH_EVERY).await;
            if rf_win::power_lifecycle::is_suspended() {
                continue;
            }
            let keep = cx.update(|cx| {
                let Some((shown, card, pill)) = cx.try_global::<NpHost>().map(|h| (h.shown, h.card_rect, h.pill_rect)) else { return false };
                if !shown {
                    return false;
                }
                let down = geo::any_button_down();
                let outside = geo::cursor().is_some_and(|c| geo::outside_click(was_down, down, c, card, pill));
                was_down = down;
                if outside {
                    hide(cx);
                    false
                } else {
                    true
                }
            });
            if !keep {
                break;
            }
        }
    });
    host_mut(cx).watch = Some(watch);
}

fn art_image(a: &media::Artwork) -> Option<Arc<RenderImage>> {
    let buf = image::RgbaImage::from_raw(a.size, a.size, a.bgra.clone())?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
}

struct NpView {
    hwnd: isize,
    island: Rc<RefCell<IslandGlass>>,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    spring: SpringTrack,
    spring_gen: u32,
    t0: Instant,
    open: bool,
    art: Option<(u64, Arc<RenderImage>)>,
    shuffle_ui: bool,
    repeat_ui: RepeatMode,
    tick: Option<Task<()>>,
    spectrum: Option<SpectrumTap>,
}

impl NpView {
    fn new(hwnd: isize, island: Rc<RefCell<IslandGlass>>) -> Self {
        NpView {
            hwnd,
            island,
            popup: None,
            _watch: None,
            spring: SpringTrack::settled(0.0),
            spring_gen: 0,
            t0: Instant::now(),
            open: false,
            art: None,
            shuffle_ui: false,
            repeat_ui: RepeatMode::Off,
            tick: None,
            spectrum: None,
        }
    }

    fn now_ms(&self) -> u64 {
        self.t0.elapsed().as_millis() as u64
    }

    fn release_glass(&mut self) {
        self._watch = None;
        self.popup = None;
        self.spectrum = None;
    }

    fn open(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.open = true;
        if self.spectrum.is_none() {
            self.spectrum = Some(SpectrumTap::start());
        }
        if self.popup.is_none() && self.hwnd != 0 {
            self.popup = Some(PopupGlass::start_dock_panel(self.hwnd, dark));
            self._watch = Some(glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
        }
        let now = self.now_ms();
        let (g, _, _) = self.spring.retarget(1.0, 220.0, 0.08, crate::settings::animations(), now);
        self.spring_gen = g;
        self.tick = Some(cx.spawn(async move |this, cx| loop {
            let wait = rf_win::power_lifecycle::tier_duration(
                Duration::from_millis(33),
                Duration::from_millis(66),
                Duration::from_millis(120),
            );
            cx.background_executor().timer(wait).await;
            if rf_win::power_lifecycle::is_suspended() {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                continue;
            }
            if !matches!(this.update(cx, |v, cx| {
                if v.open {
                    cx.notify();
                }
                v.open
            }), Ok(true)) {
                break;
            }
        }));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.tick = None;
        self.spectrum = None;
        let now = self.now_ms();
        let (g, _, _) = self.spring.retarget(0.0, 140.0, 0.0, crate::settings::animations(), now);
        self.spring_gen = g;
        cx.notify();
    }
}

fn control_btn(
    id: &'static str,
    icon: L,
    size: f32,
    glyph: f32,
    fg: Hsla,
    bg: Hsla,
    hover: Hsla,
    border: Hsla,
    on: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            on(cx);
        })
        .child(Icon::new(icon).size(px(glyph)).text_color(fg))
}

fn shuffle_vector(color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let ox = f32::from(bounds.origin.x) + 2.0;
            let oy = f32::from(bounds.origin.y) + 3.0;
            let w = f32::from(bounds.size.width) - 4.0;
            let h = f32::from(bounds.size.height) - 6.0;
            let mut a = PathBuilder::stroke(px(1.5));
            a.move_to(point(px(ox), px(oy + h)));
            a.line_to(point(px(ox + w * 0.45), px(oy)));
            a.line_to(point(px(ox + w), px(oy)));
            let mut b = PathBuilder::stroke(px(1.5));
            b.move_to(point(px(ox), px(oy)));
            b.line_to(point(px(ox + w * 0.45), px(oy + h)));
            b.line_to(point(px(ox + w), px(oy + h)));
            if let Ok(p) = a.build() {
                window.paint_path(p, color);
            }
            if let Ok(p) = b.build() {
                window.paint_path(p, color);
            }
        },
    )
    .size(px(14.0))
}

fn repeat_vector(color: Hsla, one: bool) -> impl IntoElement {
    div()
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
                    let mut pb = PathBuilder::stroke(px(1.5));
                    pb.move_to(point(px(ox), px(oy + h * 0.42)));
                    pb.line_to(point(px(ox), px(oy)));
                    pb.line_to(point(px(ox + w), px(oy)));
                    pb.line_to(point(px(ox + w), px(oy + h)));
                    pb.line_to(point(px(ox), px(oy + h)));
                    if let Ok(p) = pb.build() {
                        window.paint_path(p, color);
                    }
                },
            )
            .size_full(),
        )
        .when(one, |d| {
            d.child(
                div()
                    .absolute()
                    .right(px(-2.0))
                    .top(px(-2.0))
                    .size(px(9.0))
                    .rounded_full()
                    .bg(color)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(6.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0x09090B))
                    .child("1"),
            )
        })
}

fn skip_step_btn(
    id: &'static str,
    label: &'static str,
    fg: Hsla,
    bg: Hsla,
    hover: Hsla,
    border: Hsla,
    on: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(28.0))
        .px(px(8.0))
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .text_size(px(10.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            on(cx);
        })
        .child(label)
}

impl Render for NpView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = self.now_ms();
        if self.spring.tick(self.spring_gen, now) == Some(false) {
            window.request_animation_frame();
        }
        let t = self.spring.value.clamp(0.0, 1.0);
        if t <= 0.001 && !self.open {
            return div().size_full().into_any_element();
        }

        // Full 8-theme palette & glass computation matching Control Centre & EasyBar
        let theme_pref = super::host::effective_panel_theme(cx);
        let opacity = super::host::effective_panel_opacity(cx);
        let (emperor, emp_dark) = super::host::effective_panel_emperor(cx);
        let (pal, _) = host::frame_palette_raw(&self.island, window);
        let pal = match theme_pref {
            crate::settings::ThemePref::Light | crate::settings::ThemePref::Emperor => super::look::Palette { mix: 1.0 },
            crate::settings::ThemePref::Dark | crate::settings::ThemePref::Black | crate::settings::ThemePref::EmperorDark => super::look::Palette { mix: 0.0 },
            _ => if emperor {
                super::look::Palette { mix: if emp_dark { 0.0 } else { 1.0 } }
            } else {
                pal
            },
        };
        let dark = match theme_pref {
            crate::settings::ThemePref::Light | crate::settings::ThemePref::Emperor => false,
            crate::settings::ThemePref::Dark | crate::settings::ThemePref::Black | crate::settings::ThemePref::EmperorDark => true,
            _ => if emperor { emp_dark } else { pal.mix < 0.5 },
        };
        let theme = match theme_pref {
            crate::settings::ThemePref::Emperor => crate::theme::Palette::emperor(),
            crate::settings::ThemePref::EmperorDark => crate::theme::Palette::emperor_dark(),
            crate::settings::ThemePref::Black => crate::theme::Palette::black(),
            crate::settings::ThemePref::Light => crate::theme::Palette::light(),
            crate::settings::ThemePref::Dark => crate::theme::Palette::dark(),
            crate::settings::ThemePref::Translucent => crate::theme::Palette::translucent(dark, opacity),
            crate::settings::ThemePref::Acrylic => crate::theme::Palette::acrylic(dark, opacity),
            crate::settings::ThemePref::System => {
                if dark { crate::theme::Palette::dark() } else { crate::theme::Palette::light() }
            }
        };
        let fallback = self.popup.as_ref().is_none_or(|g| g.fallback());
        let card_bg: Hsla = match theme_pref {
            crate::settings::ThemePref::Black => gpui_kit::rgb(0x000000).into(),
            crate::settings::ThemePref::Emperor => gpui_kit::rgb(0xFFFFFF).into(),
            crate::settings::ThemePref::EmperorDark => gpui_kit::rgb(0x09090B).into(),
            _ => glass_watch::dock_panel_fill(dark, fallback),
        };
        let gold: Hsla = gpui_kit::rgb(super::look::EMPEROR_GOLD).into();
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let hover = pal.hover_fill().hsla();
        let field_surface = pal.field_fill().hsla();
        let card_surface: Hsla = if dark { rgba(0xFFFFFF0D).into() } else { rgba(0x00000009).into() };
        let sep = if emperor {
            Hsla { a: 0.45, ..gold }
        } else if theme_pref == crate::settings::ThemePref::Black {
            rgba(0xFFFFFF22).into()
        } else {
            pal.separator().hsla()
        };
        let accent: Hsla = if emperor { gold } else { theme.accent };
        let accent_fg: Hsla = if emperor {
            if emp_dark { gpui_kit::rgb(0x09090B).into() } else { gpui_kit::rgb(0xFFFFFF).into() }
        } else {
            theme.accent_text
        };

        let sys = cx.try_global::<super::sysstate::SysState>();
        let media_snap = sys.and_then(|s| s.media.clone()).unwrap_or_default();
        let (session, timeline) = (media_snap.session, media_snap.timeline);
        let sources = media_snap.sources;
        let source_idx = media_snap.source;
        let playing = session.as_ref().is_some_and(|s| s.playing);
        let elapsed_s = self.t0.elapsed().as_secs_f32();

        if let Some(a) = session.as_ref().and_then(|s| s.artwork.as_ref()) {
            if self.art.as_ref().map(|(id, _)| *id) != Some(a.id) {
                self.art = art_image(a).map(|img| (a.id, img));
            }
        } else {
            self.art = None;
        }

        let elapsed = timeline.map(|tl| tl.position_at(Instant::now(), playing));
        let total = timeline.map(|tl| tl.duration_ms);
        let frac = timeline.map_or(0.0, |tl| tl.fraction_at(Instant::now(), playing)).clamp(0.0, 1.0);

        let (title, artist, album, app, rate) = session.as_ref().map_or(
            (
                String::from("Nothing playing"),
                String::from("Play music, YouTube, or Spotify to control it here"),
                String::new(),
                String::from("Media"),
                None,
            ),
            |s| {
                let app_name = if s.app.trim().is_empty() { String::from("Media") } else { s.app.clone() };
                (s.title.clone(), s.artist.clone(), s.album.clone(), app_name, s.playback_rate)
            },
        );
        let has_track = session.as_ref().is_some_and(|s| !s.title.trim().is_empty());
        let can_prev = session.as_ref().is_some_and(|s| s.can_previous);
        let can_next = session.as_ref().is_some_and(|s| s.can_next);
        let can_seek = session.as_ref().is_some_and(|s| s.can_seek) || total.is_some_and(|d| d > 0);
        let shuffle_on = session.as_ref().and_then(|s| s.shuffle).unwrap_or(self.shuffle_ui);
        let repeat_mode = session.as_ref().and_then(|s| s.repeat).unwrap_or(self.repeat_ui);
        let art = self.art.as_ref().map(|(_, img)| img.clone());

        let scrub_on = cx.try_global::<crate::settings::Settings>().is_none_or(|st| st.dock_media_scrub);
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

        // Animated artwork stage + peeking spinning vinyl record when playing
        let vinyl_spin = elapsed_s * if playing { 1.6 } else { 0.15 };
        let glow_alpha = if playing { 0.35 + 0.18 * (elapsed_s * 3.0).sin().abs() } else { 0.12 };
        let vinyl = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                let r = (f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5) - 2.0;
                for ring in 0..3 {
                    let rr = r * (0.86 - ring as f32 * 0.22);
                    let mut pb = PathBuilder::stroke(px(1.2));
                    let a0 = vinyl_spin + ring as f32 * 0.9;
                    for step in 0..=12 {
                        let th = a0 + (step as f32 / 12.0) * 4.2;
                        let px_x = cx_p + th.cos() * rr;
                        let px_y = cy_p + th.sin() * rr;
                        if step == 0 {
                            pb.move_to(point(px(px_x), px(px_y)));
                        } else {
                            pb.line_to(point(px(px_x), px(px_y)));
                        }
                    }
                    if let Ok(p) = pb.build() {
                        window.paint_path(p, Hsla { a: 0.45 + 0.25 * (1.0 - ring as f32 * 0.25), ..accent });
                    }
                }
            },
        )
        .size(px(62.0));

        let cover_stage = div()
            .relative()
            .w(px(if has_track { 98.0 } else { 82.0 }))
            .h(px(82.0))
            .flex_shrink_0()
            .when(has_track, |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(0.0))
                        .top(px(9.0))
                        .size(px(64.0))
                        .rounded_full()
                        .bg(rgb(0x111319))
                        .border_1()
                        .border_color(Hsla { a: 0.58, ..accent })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(vinyl)
                        .child(div().size(px(13.0)).rounded_full().bg(accent).border_2().border_color(rgb(0x0B0E14))),
                )
            })
            .child(
                div()
                    .relative()
                    .size(px(82.0))
                    .rounded(px(14.0))
                    .overflow_hidden()
                    .bg(field_surface)
                    .border_1()
                    .border_color(Hsla { a: glow_alpha, ..accent })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_some(art.clone(), |d, img| d.child(gpui_kit::img(img).size(px(82.0))))
                    .when(art.is_none(), |d| {
                        d.child(Icon::new(L::Music).size(px(28.0)).text_color(if emperor { gold } else { secondary }))
                    }),
            );

        // Live 24-band WASAPI loopback FFT capsule spectrum visualizer inside a subtle recessed tray
        let (fft_bands, fft_live) = self.spectrum.as_ref().map_or(([0.0; spectrum::NUM_BANDS], false), |tap| tap.latest());
        let spectrum_phase = elapsed_s * if playing { 5.8 } else { 0.85 };
        let amp_mul = if playing { 1.0 } else { 0.25 };
        let spectrum = div()
            .w_full()
            .h(px(34.0))
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(10.0))
            .bg(card_surface)
            .border_1()
            .border_color(sep)
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let ox = f32::from(bounds.origin.x);
                        let oy = f32::from(bounds.origin.y);
                        let w = f32::from(bounds.size.width);
                        let h = f32::from(bounds.size.height);
                        let mid = oy + h * 0.5;
                        let bars = spectrum::NUM_BANDS;
                        let step = w / bars as f32;
                        let bw = (step * 0.42).clamp(2.5, 4.5);
                        for i in 0..bars {
                            let u = i as f32 / (bars - 1) as f32;
                            let env = (u * std::f32::consts::PI).sin().powf(0.55);
                            let lvl = if fft_live {
                                fft_bands[i]
                            } else {
                                let pulse = (spectrum_phase + i as f32 * 0.62).sin() * 0.5
                                    + (spectrum_phase * 1.65 - i as f32 * 0.88).cos() * 0.5;
                                (pulse.abs() * 0.72 + 0.22) * env * amp_mul
                            };
                            let bh = (lvl * (h - 2.0)).clamp(5.0, h);
                            let bx = ox + i as f32 * step + (step - bw) * 0.5;
                            let by = mid - bh * 0.5;
                            let col = Hsla { a: 0.36 + 0.60 * lvl.clamp(0.0, 1.0), ..accent };
                            window.paint_quad(
                                fill(Bounds::new(point(px(bx), px(by)), size(px(bw), px(bh))), col)
                                    .corner_radii(Corners::all(px(bw * 0.5))),
                            );
                        }
                    },
                )
                .size_full(),
            );

        let artist_album = match (artist.trim().is_empty(), album.trim().is_empty()) {
            (false, false) => format!("{artist}  •  {album}"),
            (false, true) => artist.clone(),
            (true, false) => album.clone(),
            (true, true) => app.clone(),
        };
        let remaining = match (elapsed, total) {
            (Some(e), Some(tot)) if tot >= e => format!("-{}", media::clock(tot - e)),
            _ => String::from("-:--"),
        };
        let source_label = if sources > 1 {
            format!("{} • {}/{} Switch", app.to_uppercase(), source_idx + 1, sources)
        } else {
            app.to_uppercase()
        };
        let track_inner_w = CARD_W - CARD_PAD * 2.0;
        let cur_pos = elapsed.unwrap_or(0);
        let dur_ms_val = total.unwrap_or(0);
        let slide_y = (1.0 - t) * -6.0;

        let border_col = if emperor {
            gold
        } else if theme_pref == crate::settings::ThemePref::Black {
            rgba(0xFFFFFF2A).into()
        } else {
            sep
        };
        div()
            .id("now-playing-dialog-card")
            .size_full()
            .bg(card_bg)
            .border_1()
            .border_color(border_col)
            .rounded(crate::theme::RADIUS)
            .child(
                v_flex()
                    .size_full()
                    .p(px(CARD_PAD))
                    .gap(px(10.0))
                    .opacity(t)
                    .mt(px(slide_y))
                    // Header: Artwork stage + Source switcher + Title/Artist/Album + Studio Widget pin
                    .child(
                        h_flex()
                            .gap(px(13.0))
                            .items_center()
                            .child(cover_stage)
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(4.0))
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .justify_between()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                h_flex()
                                                    .id("np-source-btn")
                                                    .px(px(7.0))
                                                    .py(px(2.0))
                                                    .gap(px(4.0))
                                                    .rounded_full()
                                                    .bg(card_surface)
                                                    .border_1()
                                                    .border_color(sep)
                                                    .items_center()
                                                    .when(sources > 1, |d| {
                                                        d.cursor_pointer().hover(|s| s.bg(hover)).on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                            cx.stop_propagation();
                                                            super::sysstate::media_next_source(cx);
                                                        })
                                                    })
                                                    .child(
                                                        div()
                                                            .size(px(6.0))
                                                            .rounded_full()
                                                            .bg(if playing { accent } else { secondary }),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(9.5))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(if emperor { gold } else { secondary })
                                                            .child(source_label),
                                                    ),
                                            )
                                            .child(
                                                h_flex()
                                                    .gap(px(4.0))
                                                    .items_center()
                                                    .when_some(rate.filter(|r| (*r - 1.0).abs() > 0.05), |d, r| {
                                                        d.child(
                                                            div()
                                                                .px(px(5.0))
                                                                .py(px(1.5))
                                                                .rounded(px(5.0))
                                                                .bg(field_surface)
                                                                .text_size(px(9.0))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(secondary)
                                                                .child(format!("{r:.2}x")),
                                                        )
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(15.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(text)
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(11.5))
                                            .text_color(secondary)
                                            .child(artist_album),
                                    ),
                            ),
                    )
                    // Reactive waveform equalizer strip
                    .child(spectrum)
                    // Seekable interactive timeline scrubber
                    .child(
                        v_flex()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .id("np-seek-bar")
                                    .relative()
                                    .w_full()
                                    .h(px(14.0))
                                    .flex()
                                    .items_center()
                                    .when(scrub_on && can_seek && dur_ms_val > 0, |d| {
                                        d.cursor_pointer().on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            let f = ((f32::from(ev.position.x) - CARD_PAD) / track_inner_w).clamp(0.0, 1.0);
                                            let target = (f * dur_ms_val as f32).round() as u64;
                                            super::sysstate::media_seek(target, cx);
                                        })
                                    })
                                    .child(
                                        div()
                                            .relative()
                                            .w_full()
                                            .h(px(5.0))
                                            .rounded_full()
                                            .bg(field_surface)
                                            .child(div().h_full().w(relative(frac)).rounded_full().bg(accent))
                                            .when(has_track, |d| {
                                                d.child(
                                                    div()
                                                        .absolute()
                                                        .top(px(-3.0))
                                                        .left(relative(frac))
                                                        .ml(px(-5.5))
                                                        .size(px(11.0))
                                                        .rounded_full()
                                                        .bg(rgb(0xFFFFFF))
                                                        .border_2()
                                                        .border_color(accent),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .justify_between()
                                    .text_size(px(10.0))
                                    .text_color(secondary)
                                    .child(elapsed.map_or(String::from("0:00"), media::clock))
                                    .child(if has_track {
                                        format!("{}  ({remaining})", total.map_or(String::from("0:00"), media::clock))
                                    } else {
                                        String::from("-:--")
                                    }),
                            ),
                    )
                    // 7-control transport row: Shuffle, Prev, -15s, Play/Pause, +15s, Next, Repeat
                    .child(
                        h_flex()
                            .w_full()
                            .justify_center()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("np-shuffle")
                                    .size(px(30.0))
                                    .rounded_full()
                                    .bg(if shuffle_on { Hsla { a: 0.16, ..accent } } else { card_surface })
                                    .border_1()
                                    .border_color(if shuffle_on { accent } else { sep })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hover))
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                        cx.stop_propagation();
                                        let next = !shuffle_on;
                                        me.shuffle_ui = next;
                                        super::sysstate::media_shuffle(next, cx);
                                        cx.notify();
                                    }))
                                    .child(shuffle_vector(if shuffle_on { accent } else { secondary })),
                            )
                            .child(control_btn(
                                "np-prev",
                                L::SkipBack,
                                34.0,
                                15.0,
                                if can_prev { text } else { secondary },
                                card_surface,
                                hover,
                                sep,
                                |cx| super::sysstate::media_transport(Transport::Previous, cx),
                            ))
                            .when(scrub_on, |d| {
                                d.child(skip_step_btn(
                                    "np-rw15",
                                    "-15s",
                                    if can_seek && has_track { text } else { secondary },
                                    card_surface,
                                    hover,
                                    sep,
                                    move |cx| super::sysstate::media_seek(cur_pos.saturating_sub(15_000), cx),
                                ))
                            })
                            .child(control_btn(
                                "np-play",
                                if playing { L::Pause } else { L::Play },
                                44.0,
                                20.0,
                                if has_track { accent_fg } else { text },
                                if has_track { accent } else { card_surface },
                                if has_track { Hsla { a: 0.85, ..accent } } else { hover },
                                sep,
                                |cx| super::sysstate::media_transport(Transport::PlayPause, cx),
                            ))
                            .when(scrub_on, |d| {
                                d.child(skip_step_btn(
                                    "np-ff15",
                                    "+15s",
                                    if can_seek && has_track { text } else { secondary },
                                    card_surface,
                                    hover,
                                    sep,
                                    move |cx| {
                                        let limit = if dur_ms_val > 0 { dur_ms_val } else { cur_pos + 15_000 };
                                        super::sysstate::media_seek((cur_pos + 15_000).min(limit), cx);
                                    },
                                ))
                            })
                            .child(control_btn(
                                "np-next",
                                L::SkipForward,
                                34.0,
                                15.0,
                                if can_next { text } else { secondary },
                                card_surface,
                                hover,
                                sep,
                                |cx| super::sysstate::media_transport(Transport::Next, cx),
                            ))
                            .child(
                                div()
                                    .id("np-repeat")
                                    .size(px(30.0))
                                    .rounded_full()
                                    .bg(if repeat_mode != RepeatMode::Off { Hsla { a: 0.16, ..accent } } else { card_surface })
                                    .border_1()
                                    .border_color(if repeat_mode != RepeatMode::Off { accent } else { sep })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hover))
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                        cx.stop_propagation();
                                        let next = repeat_mode.next();
                                        me.repeat_ui = next;
                                        super::sysstate::media_repeat(next, cx);
                                        cx.notify();
                                    }))
                                    .child(repeat_vector(
                                        if repeat_mode != RepeatMode::Off { accent } else { secondary },
                                        repeat_mode == RepeatMode::Track,
                                    )),
                            ),
                    )
                    // Bottom integrated Master Volume & Output Device strip
                    .child(
                        h_flex()
                            .w_full()
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(sep)
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(6.0))
                                    .items_center()
                                    .child(Icon::new(L::Headphones).size(px(12.0)).text_color(accent))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(10.0))
                                            .text_color(secondary)
                                            .child(out_dev),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .gap(px(6.0))
                                    .items_center()
                                    .child(
                                        div()
                                            .id("np-mute")
                                            .size(px(22.0))
                                            .rounded(px(5.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(hover))
                                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                                cx.stop_propagation();
                                                audio::set_muted(!is_muted);
                                            })
                                            .child(Icon::new(if is_muted { L::VolumeX } else { L::Volume2 }).size(px(13.0)).text_color(if is_muted { accent } else { text })),
                                    )
                                    .child(
                                        div()
                                            .id("np-vol-bar")
                                            .relative()
                                            .w(px(VOL_BAR_W))
                                            .h(px(14.0))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                                                cx.stop_propagation();
                                                let width_px = f32::from(window.viewport_size().width);
                                                let bar_right = width_px - CARD_PAD - 30.0;
                                                let bar_left = bar_right - VOL_BAR_W;
                                                let frac = ((f32::from(ev.position.x) - bar_left) / VOL_BAR_W).clamp(0.0, 1.0);
                                                if is_muted && frac > 0.01 {
                                                    audio::set_muted(false);
                                                }
                                                audio::set_volume(frac);
                                            })
                                            .child(
                                                div()
                                                    .relative()
                                                    .w_full()
                                                    .h(px(4.5))
                                                    .rounded_full()
                                                    .bg(field_surface)
                                                    .child(div().h_full().w(relative(vol_frac)).rounded_full().bg(accent))
                                                    .child(
                                                        div()
                                                            .absolute()
                                                            .top(px(-2.5))
                                                            .left(relative(vol_frac))
                                                            .ml(px(-4.5))
                                                            .size(px(9.5))
                                                            .rounded_full()
                                                            .bg(rgb(0xFFFFFF))
                                                            .border_1()
                                                            .border_color(accent),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w(px(24.0))
                                            .text_size(px(9.5))
                                            .text_color(secondary)
                                            .child(format!("{vol_pct}%")),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
