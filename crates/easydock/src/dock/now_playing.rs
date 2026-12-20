//! EasyBar's Now Playing dialog: centered pill in EasyBar opens a dedicated media control card styled identically to Control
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
use rf_win::sysstatus::media::{self, Transport};

use super::backdrop::IslandGlass;
use super::host::{self, Kind, MonId};
use super::popup_win;
use super::split_motion::SpringTrack;
use crate::glass_watch::{self, PopupGlass};

/// The pill on the bar (logical px): fixed width so switching tracks never shifts EasyBar controls.
pub const PILL_W: f32 = 228.0;
pub const PILL_H: f32 = 22.0;
const CARD_W: f32 = 348.0;
const CARD_H: f32 = 186.0;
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
    } else {
        show(mon, cx);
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

    let emp = super::look::emperor();
    let emp_dark = super::look::emperor_dark();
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
    tick: Option<Task<()>>,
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
            tick: None,
        }
    }

    fn now_ms(&self) -> u64 {
        self.t0.elapsed().as_millis() as u64
    }

    fn release_glass(&mut self) {
        self._watch = None;
        self.popup = None;
    }

    fn open(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.open = true;
        if self.popup.is_none() && self.hwnd != 0 {
            self.popup = Some(PopupGlass::start_dock_panel(self.hwnd, dark));
            self._watch = Some(glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
        }
        let now = self.now_ms();
        let (g, _, _) = self.spring.retarget(1.0, 220.0, 0.08, crate::settings::animations(), now);
        self.spring_gen = g;
        self.tick = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(500)).await;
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

        // Exact same palette & glass computation as Control Centre & Start Menu
        let emperor = super::look::emperor();
        let emp_dark = super::look::emperor_dark();
        let (pal, _) = host::frame_palette(&self.island, window);
        let pal = if emperor {
            super::look::Palette { mix: if emp_dark { 0.0 } else { 1.0 } }
        } else {
            pal
        };
        let dark = if emperor { emp_dark } else { pal.mix < 0.5 };
        let theme = if emperor {
            if emp_dark { crate::theme::Palette::emperor_dark() } else { crate::theme::Palette::emperor() }
        } else if dark {
            crate::theme::Palette::dark()
        } else {
            crate::theme::Palette::light()
        };
        let fallback = self.popup.as_ref().is_none_or(|g| g.fallback());
        let fill = glass_watch::dock_panel_fill(dark, fallback);
        let gold: Hsla = gpui_kit::rgb(super::look::EMPEROR_GOLD).into();
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let hover = pal.hover_fill().hsla();
        let field_surface = pal.field_fill().hsla();
        let card_surface = field_surface;
        let sep = if emperor { Hsla { a: 0.45, ..gold } } else { pal.separator().hsla() };
        let accent: Hsla = if emperor { gold } else { theme.accent };
        let accent_fg: Hsla = if emperor {
            if emp_dark { gpui_kit::rgb(0x09090B).into() } else { gpui_kit::rgb(0xFFFFFF).into() }
        } else {
            theme.accent_text
        };

        let (session, timeline) = cx
            .try_global::<super::sysstate::SysState>()
            .and_then(|s| s.media.clone())
            .map_or((None, None), |m| (m.session, m.timeline));
        let playing = session.as_ref().is_some_and(|s| s.playing);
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

        let (title, artist, app) = session.as_ref().map_or(
            (String::from("Nothing playing"), String::from("Play music or video to control it here"), String::from("Media")),
            |s| {
                let app_name = if s.app.trim().is_empty() { String::from("Media") } else { s.app.clone() };
                (s.title.clone(), s.artist.clone(), app_name)
            },
        );
        let has_track = session.as_ref().is_some_and(|s| !s.title.trim().is_empty());
        let can_prev = session.as_ref().is_some_and(|s| s.can_previous);
        let can_next = session.as_ref().is_some_and(|s| s.can_next);
        let art = self.art.as_ref().map(|(_, img)| img.clone());

        let cover = div()
            .size(px(74.0))
            .flex_shrink_0()
            .rounded(px(11.0))
            .overflow_hidden()
            .bg(field_surface)
            .border_1()
            .border_color(sep)
            .flex()
            .items_center()
            .justify_center()
            .when_some(art.clone(), |d, img| d.child(gpui_kit::img(img).size(px(74.0))))
            .when(art.is_none(), |d| d.child(Icon::new(L::Music).size(px(28.0)).text_color(if emperor { gold } else { secondary })));

        let slide_y = (1.0 - t) * -6.0;

        div()
            .id("now-playing-dialog-card")
            .size_full()
            .bg(fill)
            .when(emperor, |d| d.border_1().border_color(gold).rounded(crate::theme::RADIUS))
            .child(
                v_flex()
                    .size_full()
                    .p(px(15.0))
                    .gap(px(11.0))
                    .opacity(t)
                    .mt(px(slide_y))
                    .child(
                        h_flex()
                            .gap(px(13.0))
                            .items_center()
                            .child(cover)
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(3.0))
                                    .child(
                                        h_flex()
                                            .gap(px(5.0))
                                            .items_center()
                                            .child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(1.5))
                                                    .rounded_full()
                                                    .bg(card_surface)
                                                    .border_1()
                                                    .border_color(sep)
                                                    .text_size(px(9.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(if emperor { gold } else { secondary })
                                                    .child(app.to_uppercase()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(14.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(text)
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(12.0))
                                            .text_color(secondary)
                                            .child(artist),
                                    ),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap(px(5.0))
                            .child(
                                div().w_full().h(px(5.0)).rounded_full().bg(field_surface).child(
                                    div().h_full().w(relative(frac)).rounded_full().bg(accent),
                                ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .justify_between()
                                    .text_size(px(10.5))
                                    .text_color(secondary)
                                    .child(elapsed.map_or(String::from("-:--"), media::clock))
                                    .child(total.map_or(String::from("-:--"), media::clock)),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_center()
                            .items_center()
                            .gap(px(16.0))
                            .child(control_btn(
                                "np-prev",
                                L::SkipBack,
                                36.0,
                                16.0,
                                if can_prev { text } else { secondary },
                                card_surface,
                                hover,
                                sep,
                                |cx| super::sysstate::media_transport(Transport::Previous, cx),
                            ))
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
                            .child(control_btn(
                                "np-next",
                                L::SkipForward,
                                36.0,
                                16.0,
                                if can_next { text } else { secondary },
                                card_surface,
                                hover,
                                sep,
                                |cx| super::sysstate::media_transport(Transport::Next, cx),
                            )),
                    ),
            )
            .into_any_element()
    }
}
