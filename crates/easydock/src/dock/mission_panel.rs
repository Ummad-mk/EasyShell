//! Full-screen macOS 26 Tahoe Mission Control overlay (`EasyMission`):
//! - Dimmed frosted backdrop spanning the active monitor (click empty backdrop or press `Esc` to close).
//! - Top translucent Spaces bar backed by REAL Windows virtual desktops (`rf_win::dock::spaces`):
//!   - Click any Space card to switch via `Win+Ctrl+Arrow` (`spaces::switch_to_index`).
//!   - Circular translucent `+` button to create a new virtual desktop (`Win+Ctrl+D` / `spaces::create_desktop`).
//! - Live DWM window preview thumbnails (`rf_win::switcher::thumbs::ThumbSet<Dwm>`) spread cleanly across
//!   the canvas with `rf_win::mission::spread_layout`. Zero resources kept while closed.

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
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};

use super::host::{self, MonId};
use crate::glass_watch::{self, PopupGlass};

const TOP_BAR_H: f32 = 104.0;
const LABEL_H: f32 = 26.0;

struct MissionHost {
    handle: WindowHandle<MissionView>,
    hwnd: isize,
}
impl Global for MissionHost {}

pub fn is_open(cx: &App) -> bool {
    cx.has_global::<MissionHost>()
}

pub fn toggle_home(cx: &mut App) {
    toggle(MonId::HOME, cx);
}

pub fn toggle(_mon: MonId, cx: &mut App) {
    if is_open(cx) {
        dismiss(cx);
        return;
    }
    let Some(mon) = rf_win::switcher::monitor_at_cursor() else {
        return;
    };
    let dark = host::is_dark(cx);
    let scale = mon.scale().max(1.0);
    let rect = mon.rect;
    let logical_w = (rect.width().max(640) as f32) / scale;
    let logical_h = (rect.height().max(480) as f32) / scale;

    let listing = rf_win::switcher::list(ComRoute::ShellThread, Options::default());
    let space_info = spaces::current();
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
                rect,
                scale,
                logical_w,
                logical_h,
                dark,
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
    cx.set_global(MissionHost { handle, hwnd });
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
    dark: bool,
    items: Vec<SwitchItem>,
    spaces: SpaceInfo,
    group_by_app: bool,
    rects: Vec<(f32, f32, f32, f32)>,
    pictures: Vec<Picture>,
    thumbs: Option<ThumbSet<Dwm>>,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    _esc_watch: Option<Task<()>>,
}

impl MissionView {
    #[allow(clippy::too_many_arguments)]
    fn new(
        hwnd: isize,
        _rect: Rect,
        scale: f32,
        logical_w: f32,
        logical_h: f32,
        dark: bool,
        mut items: Vec<SwitchItem>,
        spaces: SpaceInfo,
        group_by_app: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        if group_by_app {
            let clusters = mission::cluster_by_app(items);
            items = clusters.into_iter().flat_map(|c| c.windows).collect();
        }
        let rects = mission::spread_layout(items.len(), logical_w, logical_h, TOP_BAR_H);

        // Register one live DWM thumbnail per window card (unregistered automatically when `thumbs` is dropped).
        let (thumbs, pictures) = if hwnd != 0 && !items.is_empty() {
            let mut set = ThumbSet::new(Dwm, hwnd);
            let cards: Vec<(isize, bool, Rect)> = items
                .iter()
                .zip(rects.iter())
                .map(|(item, &(x, y, w, h))| {
                    let pic_h = (h - LABEL_H).max(40.0);
                    let r = Rect::from_xywh(
                        (x * scale).round() as i32,
                        (y * scale).round() as i32,
                        (w * scale).round() as i32,
                        (pic_h * scale).round() as i32,
                    );
                    (item.hwnd, item.minimized, r)
                })
                .collect();
            let pics = set.show(&cards);
            (Some(set), pics)
        } else {
            (None, vec![Picture::Icon; items.len()])
        };

        let popup = (hwnd != 0).then(|| PopupGlass::start_dock_panel(hwnd, dark));
        let watch = (hwnd != 0).then(|| glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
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
            scale,
            logical_w,
            logical_h,
            dark,
            items,
            spaces,
            group_by_app,
            rects,
            pictures,
            thumbs,
            popup,
            _watch: watch,
            _esc_watch: esc_watch,
        }
    }

    fn relayout(&mut self) {
        if self.group_by_app {
            let clusters = mission::cluster_by_app(self.items.clone());
            self.items = clusters.into_iter().flat_map(|c| c.windows).collect();
        }
        self.rects = mission::spread_layout(self.items.len(), self.logical_w, self.logical_h, TOP_BAR_H);
        self.thumbs = None;
        if self.hwnd != 0 && !self.items.is_empty() {
            let mut set = ThumbSet::new(Dwm, self.hwnd);
            let cards: Vec<(isize, bool, Rect)> = self
                .items
                .iter()
                .zip(self.rects.iter())
                .map(|(item, &(x, y, w, h))| {
                    let pic_h = (h - LABEL_H).max(40.0);
                    let r = Rect::from_xywh(
                        (x * self.scale).round() as i32,
                        (y * self.scale).round() as i32,
                        (w * self.scale).round() as i32,
                        (pic_h * self.scale).round() as i32,
                    );
                    (item.hwnd, item.minimized, r)
                })
                .collect();
            self.pictures = set.show(&cards);
            self.thumbs = Some(set);
        }
    }
}

impl Render for MissionView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = self.dark;
        let theme = if dark { crate::theme::Palette::dark() } else { crate::theme::Palette::light() };
        let mac_blue: Hsla = rgb(0x0A84FF).into();
        let backdrop = if dark { rgba(0x0A0E18CC) } else { rgba(0x1B2B449E) };
        let bar_bg = if dark { rgba(0x121826B8) } else { rgba(0xFFFFFF44) };
        let bar_border = if dark { rgba(0xFFFFFF26) } else { rgba(0xFFFFFF66) };
        let card_bg = if dark { rgba(0xFFFFFF16) } else { rgba(0xFFFFFF2E) };
        let card_border = if dark { rgba(0xFFFFFF28) } else { rgba(0xFFFFFF55) };
        let fg: Hsla = rgb(0xF8FAFC).into();
        let muted: Hsla = rgba(0xE2E8F0CC).into();

        let current_idx = self.spaces.index;
        let space_names = if self.spaces.names.is_empty() {
            vec!["Desktop 1".to_string()]
        } else {
            self.spaces.names.clone()
        };
        let can_add = space_names.len() < mission::MAX_SPACES;
        let group_on = self.group_by_app;

        let mut root = div()
            .id("mission-fullscreen")
            .relative()
            .size_full()
            .bg(backdrop)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.defer(dismiss));

        // Top translucent macOS 26 Tahoe Spaces bar
        root = root.child(
            h_flex()
                .id("mission-topbar")
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(TOP_BAR_H))
                .px(px(28.0))
                .gap(px(16.0))
                .bg(bar_bg)
                .border_b_1()
                .border_color(bar_border)
                .items_center()
                .justify_between()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                // Left: Mission Control label + Grouped/Spread pill
                .child(
                    h_flex()
                        .gap(px(10.0))
                        .items_center()
                        .child(Icon::new(L::LayoutGrid).size(px(17.0)).text_color(mac_blue))
                        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(fg).child("Mission Control"))
                        .child(
                            div()
                                .id("mission-group-btn")
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded_full()
                                .bg(if group_on { mac_blue } else { card_bg.into() })
                                .border_1()
                                .border_color(if group_on { mac_blue } else { card_border.into() })
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                                    cx.stop_propagation();
                                    me.group_by_app = !me.group_by_app;
                                    me.relayout();
                                    cx.notify();
                                }))
                                .child(if group_on { "Grouped" } else { "Spread" }),
                        ),
                )
                // Center: Real Windows Virtual Desktop Spaces thumbnails
                .child(
                    h_flex()
                        .gap(px(14.0))
                        .items_center()
                        .children(space_names.into_iter().enumerate().map(|(idx, label)| {
                            let active = idx == current_idx;
                            v_flex()
                                .id(("mission-space-thumb", idx))
                                .gap(px(5.0))
                                .items_center()
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                    cx.stop_propagation();
                                    spaces::switch_to_index(current_idx, idx);
                                    cx.defer(dismiss);
                                })
                                .child(
                                    div()
                                        .w(px(116.0))
                                        .h(px(62.0))
                                        .rounded(px(10.0))
                                        .bg(if active { rgba(0x0A84FF38) } else { rgba(0xFFFFFF18) })
                                        .border_2()
                                        .border_color(if active { mac_blue } else { card_border.into() })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(fg)
                                                .child(format!("{}", idx + 1)),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                        .text_color(if active { fg } else { muted })
                                        .child(label),
                                )
                        })),
                )
                // Right: circular + New Desktop button & Close button
                .child(
                    h_flex()
                        .gap(px(10.0))
                        .items_center()
                        .when(can_add, |r| {
                            r.child(
                                div()
                                    .id("mission-new-desktop")
                                    .w(px(36.0))
                                    .h(px(36.0))
                                    .rounded_full()
                                    .bg(card_bg)
                                    .border_1()
                                    .border_color(card_border)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgba(0xFFFFFF38)))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                        spaces::create_desktop();
                                        cx.defer(dismiss);
                                    })
                                    .child(Icon::new(L::Plus).size(px(17.0)).text_color(fg)),
                            )
                        })
                        .child(
                            div()
                                .id("mission-close-btn")
                                .w(px(36.0))
                                .h(px(36.0))
                                .rounded_full()
                                .bg(card_bg)
                                .border_1()
                                .border_color(card_border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgba(0xFFFFFF38)))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                    cx.defer(dismiss);
                                })
                                .child(Icon::new(L::X).size(px(16.0)).text_color(fg)),
                        ),
                ),
        );

        // Spread window cards (DWM paints live previews over each picture box region)
        if self.items.is_empty() {
            root = root.child(
                div()
                    .size_full()
                    .pt(px(TOP_BAR_H))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_base()
                    .text_color(muted)
                    .child("No open windows on this desktop"),
            );
        } else {
            for ((item, &(x, y, w, h)), pic) in self.items.iter().zip(self.rects.iter()).zip(self.pictures.iter()) {
                let hwnd = item.hwnd;
                let title = if item.title.is_empty() {
                    format!("Window {hwnd}")
                } else {
                    item.title.clone()
                };
                let has_live = matches!(pic, Picture::Live(_));
                let pic_h = (h - LABEL_H).max(40.0);
                root = root.child(
                    v_flex()
                        .id(("mission-live-card", hwnd as usize))
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(w))
                        .h(px(h))
                        .rounded(px(14.0))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            let _ = rf_win::switcher::activate::activate(&mut rf_win::switcher::activate::Win32Ops, hwnd);
                            cx.defer(dismiss);
                        })
                        .child(
                            div()
                                .w(px(w))
                                .h(px(pic_h))
                                .rounded(px(12.0))
                                .bg(if has_live { transparent_black() } else { card_bg.into() })
                                .border_1()
                                .border_color(card_border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(!has_live, |d| {
                                    d.child(
                                        v_flex()
                                            .gap(px(6.0))
                                            .items_center()
                                            .child(Icon::new(L::AppWindow).size(px(28.0)).text_color(theme.accent))
                                            .child(div().text_xs().text_color(muted).child(if item.minimized { "Minimized" } else { "Preview unavailable" })),
                                    )
                                }),
                        )
                        .child(
                            h_flex()
                                .h(px(LABEL_H))
                                .px(px(6.0))
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .max_w_full()
                                        .truncate()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(title),
                                ),
                        ),
                );
            }
        }

        root
    }
}
