//! EasyBar's Now Playing, as on macOS: a small pill that always sits at the exact centre of the bar, and (a click on it) a player
//! card that grows out of it, with a spring, to show ONLY what is playing: the cover, the title, the artist, where the track is
//! and previous / play-pause / next. It is not the Control Centre.
//!
//! The card is a pop-up window made when first needed (`popup_win`), kept afterwards and shown / hidden by `rf_win::dock::island`.
//! The window is as big as the open card; the growing is drawn inside it (a rounded, clipped box that goes from the pill's size
//! to the card's), so nothing is resized while it moves. Clicks outside close it (the same watch EasyStats Menus uses).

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

/// The pill on the bar (logical px): the same width wherever the track is long or short, so it never moves anything.
pub const PILL_W: f32 = 250.0;
pub const PILL_H: f32 = 22.0;
const CARD_W: f32 = 340.0;
const CARD_H: f32 = 176.0;
const WATCH_EVERY: Duration = Duration::from_millis(45);
const CLOSE_MS: u64 = 260;

struct NpHost {
    handle: Option<WindowHandle<NpView>>,
    hwnd: isize,
    mon: MonId,
    card_rect: Rect,
    pill_rect: Rect,
    shown: bool,
    /// Bumped at every open and close, so a hide that waits for the closing motion knows it was opened again meanwhile.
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

/// The pill was clicked: the card opens out of it, or goes back into it.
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
        // the window is put away when the card has gone back into the pill (unless it was opened again meanwhile)
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_millis(CLOSE_MS)).await;
            cx.update(|cx| {
                if cx.try_global::<NpHost>().is_some_and(|h| h.serial == serial && !h.shown) {
                    host::on_message_loop(cx, move || island::set_visible(hwnd, false));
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
    let centre = glass.left + glass.width() / 2;
    let left = (centre - cw / 2).clamp(work.left, (work.right - cw).max(work.left));
    // flush with the bar's lower edge: the card grows out of the pill, down
    let top = glass.bottom.min((work.bottom - ch).max(work.top));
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
    let _ = handle.update(cx, |v, window, cx| {
        v.island = island_glass;
        v.open(cx);
        window.refresh();
    });
    if hwnd != 0 {
        host::on_message_loop(cx, move || {
            island::place(hwnd, card);
            island::set_visible(hwnd, true);
            island::raise(hwnd);
        });
    }

    // a click anywhere but on the card or the pill puts the card away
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

/// The cover as a picture GPUI draws.
fn art_image(a: &media::Artwork) -> Option<Arc<RenderImage>> {
    let buf = image::RgbaImage::from_raw(a.size, a.size, a.bgra.clone())?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smooth(x: f32) -> f32 {
    let u = x.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

struct NpView {
    hwnd: isize,
    island: Rc<RefCell<IslandGlass>>,
    spring: SpringTrack,
    spring_gen: u32,
    t0: Instant,
    open: bool,
    art: Option<(u64, Arc<RenderImage>)>,
    tick: Option<Task<()>>,
}

impl NpView {
    fn new(hwnd: isize, island: Rc<RefCell<IslandGlass>>) -> Self {
        NpView { hwnd, island, spring: SpringTrack::settled(0.0), spring_gen: 0, t0: Instant::now(), open: false, art: None, tick: None }
    }

    fn now_ms(&self) -> u64 {
        self.t0.elapsed().as_millis() as u64
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        self.open = true;
        let now = self.now_ms();
        // a little bounce on the way out, as the system's own cards have
        let (g, _, _) = self.spring.retarget(1.0, 380.0, 0.14, crate::settings::animations(), now);
        self.spring_gen = g;
        // the position of the track moves while it plays: look again twice a second while the card is open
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
        let (g, _, _) = self.spring.retarget(0.0, 240.0, 0.0, crate::settings::animations(), now);
        self.spring_gen = g;
        cx.notify();
    }
}

fn control(id: &'static str, icon: L, size: f32, glyph: f32, fg: Hsla, hover: Hsla, on: impl Fn(&mut App) + 'static) -> impl IntoElement {
    div()
        .id(id)
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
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

        let (pal, _) = host::frame_palette(&self.island, window);
        let dark = pal.mix < 0.5;
        let emperor = super::look::emperor();
        let gold: Hsla = gpui_kit::rgb(super::look::EMPEROR_GOLD).into();
        let fg: Hsla = if emperor { gpui_kit::rgb(0xC59B27).into() } else { pal.text().hsla() };
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();
        let hover = pal.hover_fill().hsla();
        let fill: Hsla = if emperor {
            crate::glass_watch::dock_panel_fill(dark, true)
        } else if dark {
            gpui_kit::rgb(0x1C1C1E).into()
        } else {
            gpui_kit::rgb(0xF5F5F7).into()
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

        // the card: from the pill's size to the open size
        let e = smooth(t);
        let (w, h) = (lerp(PILL_W, CARD_W, e), lerp(0.0, CARD_H, e));
        let radius = lerp(8.0, 22.0, e);
        let content_a = smooth((t - 0.40) / 0.60);

        let elapsed = timeline.map(|tl| tl.position_at(Instant::now(), playing));
        let total = timeline.map(|tl| tl.duration_ms);
        let frac = timeline.map_or(0.0, |tl| tl.fraction_at(Instant::now(), playing)).clamp(0.0, 1.0);

        let (title, artist, app) = session
            .as_ref()
            .map_or((String::from("Nothing playing"), String::new(), String::new()), |s| (s.title.clone(), s.artist.clone(), s.app.clone()));
        let can_prev = session.as_ref().is_some_and(|s| s.can_previous);
        let can_next = session.as_ref().is_some_and(|s| s.can_next);
        let art = self.art.as_ref().map(|(_, img)| img.clone());

        let cover = div()
            .size(px(72.0))
            .flex_shrink_0()
            .rounded(px(12.0))
            .overflow_hidden()
            .bg(hover)
            .flex()
            .items_center()
            .justify_center()
            .when_some(art.clone(), |d, img| d.child(gpui_kit::img(img).size(px(72.0))))
            .when(art.is_none(), |d| d.child(Icon::new(L::Music).size(px(28.0)).text_color(secondary)));

        let content = v_flex()
            .absolute()
            .top(px(0.0))
            .left(px((w - CARD_W) / 2.0))
            .w(px(CARD_W))
            .h(px(CARD_H))
            .p(px(16.0))
            .gap(px(12.0))
            .opacity(content_a)
            .child(
                h_flex()
                    .gap(px(14.0))
                    .items_center()
                    .child(cover)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.0))
                            .child(div().text_size(px(10.5)).text_color(secondary).child(app.to_uppercase()))
                            .child(div().w_full().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(15.5)).font_weight(FontWeight::SEMIBOLD).text_color(text).child(title.clone()))
                            .child(div().w_full().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.5)).text_color(secondary).child(artist.clone())),
                    ),
            )
            .child(
                v_flex()
                    .gap(px(5.0))
                    .child(
                        div().w_full().h(px(4.0)).rounded_full().bg(hover).child(
                            div().h_full().w(relative(frac)).rounded_full().bg(if emperor { gold } else { fg }),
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
                    .gap(px(18.0))
                    .child(control("np-prev", L::SkipBack, 36.0, 18.0, if can_prev { fg } else { secondary }, hover, |cx| {
                        super::sysstate::media_transport(Transport::Previous, cx)
                    }))
                    .child(control("np-play", if playing { L::Pause } else { L::Play }, 44.0, 22.0, fg, hover, |cx| {
                        super::sysstate::media_transport(Transport::PlayPause, cx)
                    }))
                    .child(control("np-next", L::SkipForward, 36.0, 18.0, if can_next { fg } else { secondary }, hover, |cx| {
                        super::sysstate::media_transport(Transport::Next, cx)
                    })),
            );

        div()
            .size_full()
            .flex()
            .justify_center()
            .items_start()
            .child(
                div()
                    .relative()
                    .w(px(w))
                    .h(px(h))
                    .rounded_b(px(radius))
                    .overflow_hidden()
                    .bg(fill)
                    .when(emperor, |d| d.border_1().border_color(gold))
                    .child(content),
            )
            .into_any_element()
    }
}
