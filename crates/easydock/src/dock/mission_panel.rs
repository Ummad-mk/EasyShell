//! Full-screen macOS Mission Control overlay (`EasyMission`):
//! - Full-bleed desktop wallpaper background (no muddy dark veil; click empty wallpaper or press `Esc` to close).
//! - Clean frosted top Spaces bar backed by REAL Windows virtual desktops (`rf_win::dock::spaces`):
//!   - Centered real wallpaper thumbnail cards with crisp `#0A84FF` active border and centered label below.
//!   - Single far-right circular translucent `+` button to create a new virtual desktop (`Win+Ctrl+D`).
//!   - No extra header title, toggle pills, or close chrome.
//! - Organic aspect-ratio-preserving Exposé window spread (`rf_win::mission::expose_layout`) with live DWM
//!   thumbnails (`ThumbSet<Dwm>`), soft drop shadows, hover-only `#0A84FF` focus ring & title pill.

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
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

use super::host::MonId;

const TOP_BAR_H: f32 = 112.0;
const BOTTOM_DOCK_PAD: f32 = 76.0;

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

    let hwnd = handle.update(cx, |v, _, _| v.hwnd).unwrap_or(0);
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
    wallpaper_path: Option<PathBuf>,
    items: Vec<SwitchItem>,
    spaces: SpaceInfo,
    display_rects: Vec<(f32, f32, f32, f32)>,
    pictures: Vec<Picture>,
    hovered: Option<usize>,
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
        if group_by_app {
            let clusters = mission::cluster_by_app(items);
            items = clusters.into_iter().flat_map(|c| c.windows).collect();
        }
        let aspects: Vec<f32> = items.iter().map(|i| window_aspect(i.hwnd)).collect();
        let target_rects = mission::expose_layout(&aspects, logical_w, logical_h, TOP_BAR_H, BOTTOM_DOCK_PAD);

        // Register one live DWM thumbnail per window and snap our shadow/hover ring to exact live bounds.
        let (thumbs, pictures, display_rects) = if hwnd != 0 && !items.is_empty() {
            let mut set = ThumbSet::new(Dwm, hwnd);
            let cards: Vec<(isize, bool, Rect)> = items
                .iter()
                .zip(target_rects.iter())
                .map(|(item, &(x, y, w, h))| {
                    let r = Rect::from_xywh(
                        (x * scale).round() as i32,
                        (y * scale).round() as i32,
                        (w * scale).round() as i32,
                        (h * scale).round() as i32,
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
                        r.left as f32 / scale,
                        r.top as f32 / scale,
                        r.width().max(1) as f32 / scale,
                        r.height().max(1) as f32 / scale,
                    ),
                    Picture::Icon => fallback,
                })
                .collect();
            (Some(set), pics, snapped)
        } else {
            (None, vec![Picture::Icon; items.len()], target_rects)
        };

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

        Self {
            hwnd,
            wallpaper_path,
            items,
            spaces,
            display_rects,
            pictures,
            hovered: None,
            thumbs,
            _esc_watch: esc_watch,
        }
    }
}

impl Render for MissionView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mac_blue: Hsla = rgb(0x0A84FF).into();
        let fg: Hsla = rgb(0xFFFFFF).into();
        let muted: Hsla = rgba(0xFFFFFFCC).into();
        let bar_bg = rgba(0x1C1C1E5E);
        let bar_border = rgba(0xFFFFFF38);
        let plus_bg = rgba(0xFFFFFF2E);
        let plus_border = rgba(0xFFFFFF4D);
        let fallback_bg = rgba(0x1A3256FF);
        let hovered = self.hovered;

        let current_idx = self.spaces.index;
        let space_names = if self.spaces.names.is_empty() {
            vec!["Desktop 1".to_string()]
        } else {
            self.spaces.names.clone()
        };
        let can_add = space_names.len() < mission::MAX_SPACES;
        let wallpaper_for_bar = self.wallpaper_path.clone();

        let mut root = div()
            .id("mission-fullscreen")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(fallback_bg)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.defer(dismiss));

        // Full-bleed desktop wallpaper background (no dark veil).
        if let Some(wp) = self.wallpaper_path.clone() {
            root = root.child(
                img(wp)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            );
        }

        // Clean frosted macOS Spaces bar: centered wallpaper thumbnails + single far-right circular `+`.
        root = root.child(
            div()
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
                .child(
                    h_flex()
                        .gap(px(16.0))
                        .items_start()
                        .children(space_names.into_iter().enumerate().map(|(idx, label)| {
                            let active = idx == current_idx;
                            let wp = wallpaper_for_bar.clone();
                            v_flex()
                                .id(("mission-space-thumb", idx))
                                .gap(px(6.0))
                                .items_center()
                                .cursor_pointer()
                                .active(|s| s.opacity(0.78))
                                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                    cx.stop_propagation();
                                    spaces::switch_to_index(current_idx, idx);
                                    cx.defer(dismiss);
                                })
                                .child(
                                    div()
                                        .relative()
                                        .w(px(126.0))
                                        .h(px(70.0))
                                        .rounded(px(7.0))
                                        .overflow_hidden()
                                        .bg(if active { rgba(0x0A84FF44) } else { rgba(0x1E293B99) })
                                        .border_2()
                                        .border_color(if active { mac_blue } else { rgba(0xFFFFFF44).into() })
                                        .shadow(vec![BoxShadow {
                                            color: rgba(0x00000055).into(),
                                            offset: point(px(0.0), px(4.0)),
                                            blur_radius: px(12.0),
                                            spread_radius: px(0.0),
                                            inset: false,
                                        }])
                                        .when_some(wp, |d, p| {
                                            d.child(
                                                img(p)
                                                    .absolute()
                                                    .inset_0()
                                                    .size_full()
                                                    .object_fit(ObjectFit::Cover),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                        .text_color(if active { fg } else { muted })
                                        .child(label),
                                )
                        })),
                )
                .when(can_add, |bar| {
                    bar.child(
                        div()
                            .id("mission-new-desktop")
                            .absolute()
                            .right(px(28.0))
                            .top(px((TOP_BAR_H - 36.0) / 2.0))
                            .w(px(36.0))
                            .h(px(36.0))
                            .rounded_full()
                            .bg(plus_bg)
                            .border_1()
                            .border_color(plus_border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0xFFFFFF4A)))
                            .active(|s| s.opacity(0.72))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                                spaces::create_desktop();
                                cx.defer(dismiss);
                            })
                            .child(Icon::new(L::Plus).size(px(18.0)).text_color(fg)),
                    )
                }),
        );

        // Floating Exposé windows: soft drop shadow, zero permanent borders/labels, hover-only ring & title pill.
        if self.items.is_empty() {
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
                    .child("No open windows on this desktop"),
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

                // Soft shadow under the live DWM thumbnail (and icon fallback if unavailable).
                root = root.child(
                    div()
                        .id(("mission-live-card", hwnd as usize))
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(w))
                        .h(px(h))
                        .rounded(px(9.0))
                        .bg(if has_live { transparent_black() } else { rgba(0x1C1C1ECC).into() })
                        .shadow(vec![BoxShadow {
                            color: rgba(0x00000080).into(),
                            offset: point(px(0.0), px(12.0)),
                            blur_radius: px(28.0),
                            spread_radius: px(0.0),
                            inset: false,
                        }])
                        .cursor_pointer()
                        .active(|s| s.opacity(0.84))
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
                                        .child(Icon::new(L::AppWindow).size(px(28.0)).text_color(mac_blue))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .child(if item.minimized { "Minimized" } else { "Preview unavailable" }),
                                        ),
                                )
                        }),
                );

                // Hover-only blue focus ring + floating title pill.
                if is_hovered {
                    root = root
                        .child(
                            div()
                                .absolute()
                                .left(px(x - 3.0))
                                .top(px(y - 3.0))
                                .w(px(w + 6.0))
                                .h(px(h + 6.0))
                                .rounded(px(12.0))
                                .border(px(2.5))
                                .border_color(mac_blue),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(x))
                                .top(px(y + h + 8.0))
                                .w(px(w))
                                .flex()
                                .justify_center()
                                .child(
                                    div()
                                        .max_w(px(w))
                                        .px(px(12.0))
                                        .py(px(4.0))
                                        .rounded_full()
                                        .bg(rgba(0x141418CC))
                                        .border_1()
                                        .border_color(rgba(0xFFFFFF2E))
                                        .truncate()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(title),
                                ),
                        );
                }
            }
        }

        root
    }
}
