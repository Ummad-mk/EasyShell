//! Full-screen macOS Mission Control overlay (`EasyMission`):
//! - Full-bleed desktop wallpaper background with soft atmospheric vignette (click wallpaper or `Esc` to close).
//! - Clean frosted top Spaces bar backed by REAL Windows virtual desktops (`rf_win::dock::spaces`):
//!   - Minimal mode selector left (`All`, `App Exposé`, `Desktop`).
//!   - Centered wallpaper thumbnail cards with live miniature window silhouettes, window counts,
//!     and soft sky active ring.
//!   - Right circular translucent `+` button to create a new virtual desktop (`Win+Ctrl+D`).
//! - Organic aspect-ratio-preserving Exposé window spread (`rf_win::mission::expose_layout`) with live DWM
//!   thumbnails (`ThumbSet<Dwm>`), dynamic re-layout on filter/close, type-to-filter search pill,
//!   hover-only focus ring, App Exposé isolate button, close `×`, and frosted app/title pill.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::island;
use rf_win::dock::layout::Rect;
use rf_win::dock::spaces::{self, SpaceInfo};
use rf_win::mission;
use rf_win::switcher::thumbs::{Dwm, Picture, ThumbSet};
use rf_win::switcher::{ComRoute, Options, SwitchItem};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, PostMessageW, WM_CLOSE};

use super::host::MonId;

const TOP_BAR_H: f32 = 118.0;
const BOTTOM_DOCK_PAD: f32 = 76.0;
const THUMB_W: f32 = 136.0;
const THUMB_H: f32 = 76.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewFilter {
    All,
    CurrentApp,
    Desktop,
}

fn close_window(hwnd: isize) {
    if hwnd != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn app_label_of(item: &SwitchItem) -> String {
    item.exe
        .as_ref()
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&item.group)
        .to_string()
}

/// Projects open window rects from screen coordinates into miniature silhouettes inside the
/// active macOS Space thumbnail preview. Pure & unit-tested.
fn mini_window_rects(
    rects: &[(f32, f32, f32, f32)],
    screen_w: f32,
    screen_h: f32,
    thumb_w: f32,
    thumb_h: f32,
) -> Vec<(f32, f32, f32, f32)> {
    if screen_w <= 1.0 || screen_h <= 1.0 {
        return Vec::new();
    }
    let sx = thumb_w / screen_w;
    let sy = thumb_h / screen_h;
    rects
        .iter()
        .take(12)
        .map(|&(x, y, w, h)| {
            let mx = (x * sx).clamp(3.0, (thumb_w - 6.0).max(3.0));
            let my = (y * sy).clamp(3.0, (thumb_h - 6.0).max(3.0));
            let mw = (w * sx).clamp(10.0, (thumb_w - mx - 3.0).max(6.0));
            let mh = (h * sy).clamp(7.0, (thumb_h - my - 3.0).max(5.0));
            (mx, my, mw, mh)
        })
        .collect()
}

/// Pure window filter matching `ViewFilter` and live type-to-filter query.
fn filter_items(
    all: &[SwitchItem],
    mode: ViewFilter,
    active_group: Option<&str>,
    query: &str,
) -> Vec<SwitchItem> {
    if mode == ViewFilter::Desktop {
        return Vec::new();
    }
    let q = query.trim().to_ascii_lowercase();
    all.iter()
        .filter(|item| {
            if mode == ViewFilter::CurrentApp
                && let Some(grp) = active_group
                && !item.group.eq_ignore_ascii_case(grp)
            {
                return false;
            }
            if q.is_empty() {
                return true;
            }
            item.title.to_ascii_lowercase().contains(&q)
                || app_label_of(item).to_ascii_lowercase().contains(&q)
        })
        .cloned()
        .collect()
}

struct MissionHost {
    handle: WindowHandle<MissionView>,
    _hwnd: isize,
}
impl Global for MissionHost {}

pub fn is_open(cx: &App) -> bool {
    cx.has_global::<MissionHost>()
}

pub fn toggle_home(cx: &mut App) {
    toggle(MonId::HOME, cx);
}

fn window_aspect(hwnd: isize) -> f32 {
    let mut r = RECT::default();
    let ok = unsafe { GetWindowRect(HWND(hwnd as *mut _), &mut r).is_ok() };
    if ok {
        let w = (r.right - r.left) as f32;
        let h = (r.bottom - r.top) as f32;
        if w > 10.0 && h > 10.0 {
            return (w / h).clamp(0.65, 2.4);
        }
    }
    1.6
}

pub fn toggle(_mon: MonId, cx: &mut App) {
    if is_open(cx) {
        dismiss(cx);
        return;
    }
    let Some(mon) = rf_win::switcher::monitor_at_cursor() else {
        return;
    };
    let scale = mon.scale().max(1.0);
    let rect = mon.rect;
    let logical_w = (rect.width().max(640) as f32) / scale;
    let logical_h = (rect.height().max(480) as f32) / scale;

    let listing = rf_win::switcher::list(ComRoute::ShellThread, Options::default());
    let space_info = spaces::current();
    let wallpaper_path = mission::current_wallpaper_path();
    let group_by_app = cx
        .try_global::<crate::settings::Settings>()
        .is_none_or(|s| s.mission_settings.group_windows_by_app);

    let display = DisplayId::new(mon.handle as u64);
    let bounds = Bounds::new(
        point(px(rect.left as f32 / scale), px(rect.top as f32 / scale)),
        size(px(logical_w), px(logical_h)),
    );
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: Some(display),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };

    let items = listing.items;
    let Ok(handle) = cx.open_window(opts, move |window, cx| {
        let hwnd = crate::look::window::hwnd_of(window);
        if hwnd != 0 {
            let _ = island::place(hwnd, rect);
            island::set_visible(hwnd, true);
            rf_win::dock::launch::activate(hwnd);
        }
        cx.new(|cx| {
            MissionView::new(
                hwnd,
                scale,
                logical_w,
                logical_h,
                wallpaper_path,
                items,
                space_info,
                group_by_app,
                cx,
            )
        })
    }) else {
        return;
    };

    let hwnd = handle
        .update(cx, |v, window, cx| {
            window.focus(&v.focus, cx);
            v.hwnd
        })
        .unwrap_or(0);
    cx.set_global(MissionHost { handle, _hwnd: hwnd });
}

pub fn dismiss(cx: &mut App) {
    if let Some(h) = cx.try_global::<MissionHost>().map(|g| g.handle) {
        let _ = cx.remove_global::<MissionHost>();
        let _ = h.update(cx, |v, window, _| {
            v.thumbs = None;
            window.remove_window();
        });
    }
}

pub fn stop(cx: &mut App) {
    dismiss(cx);
}

struct MissionView {
    hwnd: isize,
    scale: f32,
    logical_w: f32,
    logical_h: f32,
    wallpaper_path: Option<PathBuf>,
    all_items: Vec<SwitchItem>,
    active_group: Option<String>,
    items: Vec<SwitchItem>,
    mode: ViewFilter,
    query: String,
    spaces: SpaceInfo,
    display_rects: Vec<(f32, f32, f32, f32)>,
    pictures: Vec<Picture>,
    hovered: Option<usize>,
    focus: FocusHandle,
    thumbs: Option<ThumbSet<Dwm>>,
    _esc_watch: Option<Task<()>>,
}

impl MissionView {
    #[allow(clippy::too_many_arguments)]
    fn new(
        hwnd: isize,
        scale: f32,
        logical_w: f32,
        logical_h: f32,
        wallpaper_path: Option<PathBuf>,
        mut items: Vec<SwitchItem>,
        spaces: SpaceInfo,
        group_by_app: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let active_group = items.first().map(|i| i.group.clone());
        if group_by_app {
            let clusters = mission::cluster_by_app(items);
            items = clusters.into_iter().flat_map(|c| c.windows).collect();
        }
        let esc_watch = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(Duration::from_millis(160)).await;
            let mut prev_esc = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
            loop {
                cx.background_executor().timer(Duration::from_millis(30)).await;
                let esc = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
                let edge = esc && !prev_esc;
                prev_esc = esc;
                if edge {
                    let _ = cx.update(dismiss);
                    break;
                }
            }
        }));

        let mut view = Self {
            hwnd,
            scale,
            logical_w,
            logical_h,
            wallpaper_path,
            all_items: items.clone(),
            active_group,
            items,
            mode: ViewFilter::All,
            query: String::new(),
            spaces,
            display_rects: Vec::new(),
            pictures: Vec::new(),
            hovered: None,
            focus: cx.focus_handle(),
            thumbs: None,
            _esc_watch: esc_watch,
        };
        view.relayout_thumbs();
        view
    }

    fn relayout_thumbs(&mut self) {
        self.items = filter_items(
            &self.all_items,
            self.mode,
            self.active_group.as_deref(),
            &self.query,
        );
        let aspects: Vec<f32> = self.items.iter().map(|i| window_aspect(i.hwnd)).collect();
        let target_rects = mission::expose_layout(
            &aspects,
            self.logical_w,
            self.logical_h,
            TOP_BAR_H,
            BOTTOM_DOCK_PAD,
        );
        // Drop previous DWM thumbnail registrations cleanly before re-laying out.
        self.thumbs = None;
        if self.hwnd != 0 && !self.items.is_empty() {
            let mut set = ThumbSet::new(Dwm, self.hwnd);
            let cards: Vec<(isize, bool, Rect)> = self
                .items
                .iter()
                .zip(target_rects.iter())
                .map(|(item, &(x, y, w, h))| {
                    let r = Rect::from_xywh(
                        (x * self.scale).round() as i32,
                        (y * self.scale).round() as i32,
                        (w * self.scale).round() as i32,
                        (h * self.scale).round() as i32,
                    );
                    (item.hwnd, item.minimized, r)
                })
                .collect();
            let pics = set.show(&cards);
            let snapped: Vec<(f32, f32, f32, f32)> = pics
                .iter()
                .zip(target_rects.iter())
                .map(|(pic, &fallback)| match pic {
                    Picture::Live(r) => (
                        r.left as f32 / self.scale,
                        r.top as f32 / self.scale,
                        r.width().max(1) as f32 / self.scale,
                        r.height().max(1) as f32 / self.scale,
                    ),
                    Picture::Icon => fallback,
                })
                .collect();
            self.thumbs = Some(set);
            self.pictures = pics;
            self.display_rects = snapped;
        } else {
            self.pictures = vec![Picture::Icon; self.items.len()];
            self.display_rects = target_rects;
        }
        self.hovered = self.hovered.filter(|&i| i < self.items.len());
    }

    fn set_mode(&mut self, mode: ViewFilter, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.relayout_thumbs();
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let mods = &ev.keystroke.modifiers;
        let n = self.items.len();
        match key {
            "escape" => {
                if !self.query.is_empty() {
                    self.query.clear();
                    self.relayout_thumbs();
                    cx.notify();
                } else {
                    cx.defer(dismiss);
                }
            }
            "backspace" => {
                if self.query.pop().is_some() {
                    self.relayout_thumbs();
                    cx.notify();
                }
            }
            "right" | "down" | "tab" if n > 0 => {
                self.hovered = Some(match self.hovered {
                    Some(i) => (i + 1) % n,
                    None => 0,
                });
                cx.notify();
            }
            "left" | "up" if n > 0 => {
                self.hovered = Some(match self.hovered {
                    Some(0) | None => n - 1,
                    Some(i) => i - 1,
                });
                cx.notify();
            }
            "enter" => {
                if let Some(i) = self.hovered.or((n > 0).then_some(0))
                    && let Some(item) = self.items.get(i)
                {
                    let hwnd = item.hwnd;
                    let _ = rf_win::switcher::activate::activate(
                        &mut rf_win::switcher::activate::Win32Ops,
                        hwnd,
                    );
                    cx.defer(dismiss);
                }
            }
            "delete" => self.close_hovered(cx),
            "w" if mods.control => self.close_hovered(cx),
            // Quick mode shortcuts when query is empty
            "a" if self.query.is_empty() && !mods.control && !mods.alt => {
                let next = if self.mode == ViewFilter::CurrentApp {
                    ViewFilter::All
                } else {
                    ViewFilter::CurrentApp
                };
                self.set_mode(next, cx);
            }
            "d" if self.query.is_empty() && !mods.control && !mods.alt => {
                let next = if self.mode == ViewFilter::Desktop {
                    ViewFilter::All
                } else {
                    ViewFilter::Desktop
                };
                self.set_mode(next, cx);
            }
            d if self.query.is_empty() && d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
                let idx = (d.as_bytes()[0] - b'0') as usize;
                if (1..=self.spaces.names.len()).contains(&idx) {
                    spaces::switch_to_index(self.spaces.index, idx - 1);
                    cx.defer(dismiss);
                }
            }
            s if s.len() == 1 && !mods.control && !mods.alt && s.chars().all(|c| c.is_ascii_graphic() || c == ' ') => {
                self.query.push_str(s);
                self.relayout_thumbs();
                cx.notify();
            }
            "space" if !self.query.is_empty() => {
                self.query.push(' ');
                self.relayout_thumbs();
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn close_hovered(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.hovered
            && let Some(item) = self.items.get(i)
        {
            let hwnd = item.hwnd;
            close_window(hwnd);
            self.all_items.retain(|it| it.hwnd != hwnd);
            self.relayout_thumbs();
            cx.notify();
        }
    }
}

impl Render for MissionView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let soft_blue: Hsla = rgba(0x7CC4FFEA).into();
        let fg: Hsla = rgb(0xFFFFFF).into();
        let muted: Hsla = rgba(0xFFFFFFCC).into();
        let bar_bg = rgba(0x0E152248);
        let bar_border = rgba(0xFFFFFF2E);
        let chip_bg = rgba(0xFFFFFF1C);
        let chip_active = rgba(0x0A84FFD8);
        let plus_bg = rgba(0xFFFFFF26);
        let plus_border = rgba(0xFFFFFF44);
        let fallback_bg = rgba(0x162A4CFF);
        let hovered = self.hovered;

        let current_idx = self.spaces.index;
        let space_names = if self.spaces.names.is_empty() {
            vec!["Desktop 1".to_string()]
        } else {
            self.spaces.names.clone()
        };
        let can_add = space_names.len() < mission::MAX_SPACES;
        let wallpaper_for_bar = self.wallpaper_path.clone();
        let mini_rects = mini_window_rects(&self.display_rects, self.logical_w, self.logical_h, THUMB_W, THUMB_H);
        let total_windows = self.all_items.len();

        let mut root = div()
            .id("mission-fullscreen")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|me, ev: &KeyDownEvent, _, cx| me.on_key(ev, cx)))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(fallback_bg)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.defer(dismiss));

        // Full-bleed desktop wallpaper background with subtle macOS atmospheric gradient scrim.
        if let Some(wp) = self.wallpaper_path.clone() {
            root = root.child(
                img(wp)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            );
        }
        root = root.child(
            div()
                .absolute()
                .inset_0()
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(rgba(0x08101E38), 0.0),
                    linear_color_stop(rgba(0x08101E1E), 1.0),
                )),
        );

        // Minimal frosted top Spaces bar: mode selector (left), wallpaper Spaces strip (center), `+` (right).
        let mode_cur = self.mode;
        let top_bar = div()
            .id("mission-topbar")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(TOP_BAR_H))
            .bg(bar_bg)
            .border_b_1()
            .border_color(bar_border)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // Subtle segmented mode pill (All / App Exposé / Desktop)
            .child(
                h_flex()
                    .absolute()
                    .left(px(26.0))
                    .top(px((TOP_BAR_H - 30.0) / 2.0))
                    .p(px(2.5))
                    .gap(px(2.0))
                    .rounded_full()
                    .bg(chip_bg)
                    .border_1()
                    .border_color(rgba(0xFFFFFF2A))
                    .children([
                        (ViewFilter::All, "All", L::LayoutGrid),
                        (ViewFilter::CurrentApp, "App", L::Layers),
                        (ViewFilter::Desktop, "Desktop", L::Monitor),
                    ].into_iter().map(|(m, lbl, icon)| {
                        let sel = mode_cur == m;
                        h_flex()
                            .id(("mission-mode", m as usize))
                            .px(px(9.0))
                            .py(px(4.0))
                            .gap(px(4.0))
                            .items_center()
                            .rounded_full()
                            .bg(if sel { chip_active } else { transparent_black().into() })
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if sel { fg } else { muted })
                            .cursor_pointer()
                            .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                cx.stop_propagation();
                                me.set_mode(m, cx);
                            }))
                            .child(Icon::new(icon).size(px(11.0)))
                            .child(lbl)
                    })),
            )
            .child(
                h_flex()
                    .gap(px(18.0))
                    .items_start()
                    .children(space_names.into_iter().enumerate().map(|(idx, label)| {
                        let active = idx == current_idx;
                        let wp = wallpaper_for_bar.clone();
                        let minis = if active { mini_rects.clone() } else { Vec::new() };
                        let chip_lbl = if active && total_windows > 0 {
                            format!("{label} · {total_windows}")
                        } else {
                            label
                        };
                        v_flex()
                            .id(("mission-space-thumb", idx))
                            .gap(px(6.0))
                            .items_center()
                            .cursor_pointer()
                            .active(|s| s.opacity(super::motion::PRESS_CARD_OPACITY))
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                cx.stop_propagation();
                                spaces::switch_to_index(current_idx, idx);
                                cx.defer(dismiss);
                            })
                            .child(
                                div()
                                    .relative()
                                    .w(px(THUMB_W))
                                    .h(px(THUMB_H))
                                    .rounded(px(9.0))
                                    .overflow_hidden()
                                    .bg(if active { rgba(0x3B82F632) } else { rgba(0x1E293B88) })
                                    .border(px(if active { 2.0 } else { 1.0 }))
                                    .border_color(if active { soft_blue } else { rgba(0xFFFFFF44).into() })
                                    .shadow(vec![
                                        BoxShadow {
                                            color: rgba(0x00000058).into(),
                                            offset: point(px(0.0), px(6.0)),
                                            blur_radius: px(16.0),
                                            spread_radius: px(0.0),
                                            inset: false,
                                        },
                                        BoxShadow {
                                            color: rgba(0x00000028).into(),
                                            offset: point(px(0.0), px(1.0)),
                                            blur_radius: px(3.0),
                                            spread_radius: px(0.0),
                                            inset: false,
                                        },
                                    ])
                                    .when_some(wp, |d, p| {
                                        d.child(
                                            img(p)
                                                .absolute()
                                                .inset_0()
                                                .size_full()
                                                .object_fit(ObjectFit::Cover),
                                        )
                                    })
                                    .children(minis.into_iter().map(|(mx, my, mw, mh)| {
                                        div()
                                            .absolute()
                                            .left(px(mx))
                                            .top(px(my))
                                            .w(px(mw))
                                            .h(px(mh))
                                            .rounded(px(2.0))
                                            .bg(rgba(0xFFFFFFD4))
                                            .border_1()
                                            .border_color(rgba(0x00000026))
                                    })),
                            )
                            .child(
                                div()
                                    .px(px(7.0))
                                    .py(px(1.5))
                                    .rounded_full()
                                    .when(active, |d| d.bg(rgba(0x00000038)))
                                    .text_size(px(11.0))
                                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                    .text_color(if active { fg } else { muted })
                                    .child(chip_lbl),
                            )
                    })),
            )
            .when(can_add, |bar| {
                bar.child(
                    div()
                        .id("mission-new-desktop")
                        .absolute()
                        .right(px(28.0))
                        .top(px((TOP_BAR_H - 34.0) / 2.0))
                        .w(px(34.0))
                        .h(px(34.0))
                        .rounded_full()
                        .bg(plus_bg)
                        .border_1()
                        .border_color(plus_border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgba(0xFFFFFF44)))
                        .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                            spaces::create_desktop();
                            cx.defer(dismiss);
                        })
                        .child(Icon::new(L::Plus).size(px(16.0)).text_color(fg)),
                )
            });

        let top_bar_el = if crate::settings::animations() {
            let anim = Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint());
            top_bar
                .with_animation("mission-topbar-enter", anim, |d, t| {
                    d.top(px((1.0 - t) * -16.0)).opacity(0.35 + 0.65 * t)
                })
                .into_any_element()
        } else {
            top_bar.into_any_element()
        };
        root = root.child(top_bar_el);

        // Live floating search pill whenever user starts typing inside Mission Control.
        if !self.query.is_empty() {
            root = root.child(
                div()
                    .absolute()
                    .top(px(TOP_BAR_H + 10.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        h_flex()
                            .px(px(14.0))
                            .py(px(6.0))
                            .gap(px(8.0))
                            .items_center()
                            .rounded_full()
                            .bg(rgba(0x101827DC))
                            .border_1()
                            .border_color(rgba(0xFFFFFF3A))
                            .shadow(vec![BoxShadow::new(px(0.0), px(8.0), rgba(0x00000055).into()).blur_radius(px(22.0))])
                            .child(Icon::new(L::Search).size(px(13.0)).text_color(soft_blue))
                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(self.query.clone()))
                            .child(div().text_size(px(10.5)).text_color(muted).child(format!("{} match{}", self.items.len(), if self.items.len() == 1 { "" } else { "es" }))),
                    ),
            );
        }

        // Floating Exposé windows.
        if self.mode == ViewFilter::Desktop {
            // Pure unobstructed wallpaper view matching macOS "Show Desktop".
        } else if self.items.is_empty() {
            root = root.child(
                div()
                    .size_full()
                    .pt(px(TOP_BAR_H))
                    .pb(px(BOTTOM_DOCK_PAD))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .text_color(muted)
                    .child(if !self.query.is_empty() {
                        format!("No windows matching \"{}\"", self.query)
                    } else if self.mode == ViewFilter::CurrentApp {
                        "No matching windows for the active app".into()
                    } else {
                        "No open windows on this desktop".into()
                    }),
            );
        } else {
            for (idx, ((item, &(x, y, w, h)), pic)) in self
                .items
                .iter()
                .zip(self.display_rects.iter())
                .zip(self.pictures.iter())
                .enumerate()
            {
                let hwnd = item.hwnd;
                let has_live = matches!(pic, Picture::Live(_));
                let is_hovered = hovered == Some(idx);
                let title = if item.title.is_empty() {
                    format!("Window {hwnd}")
                } else {
                    item.title.clone()
                };
                let app_name = app_label_of(item);

                root = root.child(
                    div()
                        .id(("mission-live-card", hwnd as usize))
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(w))
                        .h(px(h))
                        .rounded(px(10.0))
                        .bg(if has_live { transparent_black() } else { rgba(0x1C1C1ECC).into() })
                        .shadow(vec![
                            BoxShadow {
                                color: rgba(0x00000078).into(),
                                offset: point(px(0.0), px(16.0)),
                                blur_radius: px(36.0),
                                spread_radius: px(0.0),
                                inset: false,
                            },
                            BoxShadow {
                                color: rgba(0x00000044).into(),
                                offset: point(px(0.0), px(2.0)),
                                blur_radius: px(6.0),
                                spread_radius: px(0.0),
                                inset: false,
                            },
                        ])
                        .cursor_pointer()
                        .active(|s| s.opacity(super::motion::PRESS_CARD_OPACITY))
                        .on_hover(cx.listener(move |me, on: &bool, _, cx| {
                            if *on {
                                me.hovered = Some(idx);
                                cx.notify();
                            } else if me.hovered == Some(idx) {
                                me.hovered = None;
                                cx.notify();
                            }
                        }))
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            let _ = rf_win::switcher::activate::activate(
                                &mut rf_win::switcher::activate::Win32Ops,
                                hwnd,
                            );
                            cx.defer(dismiss);
                        })
                        .when(!has_live, |d| {
                            d.flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    v_flex()
                                        .gap(px(6.0))
                                        .items_center()
                                        .child(Icon::new(L::AppWindow).size(px(28.0)).text_color(soft_blue))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .child(if item.minimized { "Minimized" } else { "Preview unavailable" }),
                                        ),
                                )
                        }),
                );

                // Hover-only soft sky focus ring, close button, optional next-Space button, and frosted app/title pill.
                if is_hovered {
                    root = root
                        .child(
                            div()
                                .absolute()
                                .left(px(x - 3.5))
                                .top(px(y - 3.5))
                                .w(px(w + 7.0))
                                .h(px(h + 7.0))
                                .rounded(px(13.0))
                                .border(px(2.0))
                                .border_color(soft_blue),
                        )
                        .child(
                            h_flex()
                                .absolute()
                                .left(px((x + w - 38.0).max(x)))
                                .top(px((y - 12.0).max(TOP_BAR_H + 4.0)))
                                .gap(px(5.0))
                                .child({
                                    let grp = item.group.clone();
                                    div()
                                        .id(("mission-win-isolate", hwnd as usize))
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .rounded_full()
                                        .bg(rgba(0x1C1C1EE4))
                                        .border_1()
                                        .border_color(rgba(0xFFFFFF44))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgba(0x0A84FFE8)))
                                        .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                        .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                            cx.stop_propagation();
                                            if me.mode == ViewFilter::CurrentApp && me.active_group.as_deref() == Some(grp.as_str()) {
                                                me.mode = ViewFilter::All;
                                            } else {
                                                me.active_group = Some(grp.clone());
                                                me.mode = ViewFilter::CurrentApp;
                                            }
                                            me.relayout_thumbs();
                                            cx.notify();
                                        }))
                                        .child(Icon::new(L::Layers).size(px(11.0)).text_color(fg))
                                })
                                .child(
                                    div()
                                        .id(("mission-win-close", hwnd as usize))
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .rounded_full()
                                        .bg(rgba(0x1C1C1EE4))
                                        .border_1()
                                        .border_color(rgba(0xFFFFFF44))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgba(0xFF453AE8)))
                                        .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                        .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                            cx.stop_propagation();
                                            me.hovered = Some(idx);
                                            me.close_hovered(cx);
                                        }))
                                        .child(Icon::new(L::X).size(px(11.0)).text_color(fg)),
                                ),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(x))
                                .top(px(y + h + 9.0))
                                .w(px(w))
                                .flex()
                                .justify_center()
                                .child(
                                    h_flex()
                                        .max_w(px(w))
                                        .px(px(11.0))
                                        .py(px(4.5))
                                        .gap(px(6.0))
                                        .items_center()
                                        .rounded_full()
                                        .bg(rgba(0x101622DC))
                                        .border_1()
                                        .border_color(rgba(0xFFFFFF36))
                                        .child(
                                            div()
                                                .px(px(6.0))
                                                .py(px(1.0))
                                                .rounded_full()
                                                .bg(rgba(0x0A84FF38))
                                                .text_size(px(10.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(soft_blue)
                                                .flex_shrink_0()
                                                .child(app_name),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(fg)
                                                .child(title),
                                        ),
                                ),
                        );
                }
            }
        }

        // Ultra-subtle frosted keyboard hint capsule along the bottom.
        if self.query.is_empty() {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(18.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .px(px(14.0))
                            .py(px(4.5))
                            .rounded_full()
                            .bg(rgba(0x0D142288))
                            .border_1()
                            .border_color(rgba(0xFFFFFF22))
                            .text_size(px(10.5))
                            .text_color(rgba(0xFFFFFFBA))
                            .child("Click to focus  ·  Type to filter  ·  A app exposé  ·  D desktop  ·  1–9 spaces  ·  Esc"),
                    ),
            );
        }

        root
    }
}

#[cfg(test)]
mod tests {
    use super::{ViewFilter, filter_items, mini_window_rects};
    use rf_win::switcher::SwitchItem;

    fn fake_win(hwnd: isize, title: &str, group: &str) -> SwitchItem {
        SwitchItem {
            hwnd,
            title: title.into(),
            pid: hwnd as u32,
            exe: None,
            app_id: None,
            group: group.into(),
            minimized: false,
            suspended: false,
            other_desktop: false,
        }
    }

    #[::core::prelude::v1::test]
    fn mini_window_rects_scale_and_clamp_inside_space_thumbnail() {
        let rects = vec![(100.0, 150.0, 800.0, 600.0), (1000.0, 200.0, 700.0, 500.0)];
        let minis = mini_window_rects(&rects, 1920.0, 1080.0, 136.0, 76.0);
        assert_eq!(minis.len(), 2);
        for (mx, my, mw, mh) in minis {
            assert!(mx >= 3.0 && my >= 3.0);
            assert!(mw >= 10.0 && mh >= 7.0);
            assert!(mx + mw <= 136.0 && my + mh <= 76.0);
        }
        assert!(mini_window_rects(&rects, 0.0, 1080.0, 136.0, 76.0).is_empty());
    }

    #[::core::prelude::v1::test]
    fn filter_items_supports_app_expose_desktop_and_query() {
        let items = vec![
            fake_win(1, "Docs - Chrome", "chrome"),
            fake_win(2, "EasySpace - Code", "code"),
            fake_win(3, "GitHub - Chrome", "chrome"),
        ];
        assert_eq!(filter_items(&items, ViewFilter::All, Some("chrome"), "").len(), 3);
        assert_eq!(filter_items(&items, ViewFilter::CurrentApp, Some("chrome"), "").len(), 2);
        assert_eq!(filter_items(&items, ViewFilter::All, Some("chrome"), "github").len(), 1);
        assert!(filter_items(&items, ViewFilter::Desktop, Some("chrome"), "").is_empty());
    }
}
