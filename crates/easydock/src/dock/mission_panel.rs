//! EasyMission panel: overview of open windows and virtual desktops using `rf_win::mission`.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::mission::{self, MissionSnapshot};
use rf_win::switcher::{ComRoute, Options};

use super::backdrop::IslandGlass;
use super::card::{self, Card};
use super::host::{self, MonId};
use crate::glass_watch::{self, PopupGlass};

const CARD_W: f32 = 420.0;
const CARD_H: f32 = 380.0;

pub fn toggle(mon: MonId, cx: &mut App) {
    card::toggle::<MissionView>(mon, cx);
}

pub fn dismiss(cx: &mut App) {
    card::dismiss::<MissionView>(cx);
}

struct MissionView {
    hwnd: isize,
    island: Rc<RefCell<IslandGlass>>,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    open: bool,
    group_by_app: bool,
    spaces: Vec<String>,
    active_space: usize,
    snapshot: MissionSnapshot,
}

impl MissionView {
    fn refresh(&mut self) {
        let listing = rf_win::switcher::list(ComRoute::ShellThread, Options::default());
        self.snapshot = mission::build_snapshot(listing.items, self.active_space, &self.spaces);
    }

    fn add_space(&mut self, cx: &mut Context<Self>) {
        if self.spaces.len() < mission::MAX_SPACES {
            self.spaces.push(format!("Desktop {}", self.spaces.len() + 1));
            self.refresh();
            cx.notify();
        }
    }
}

impl Card for MissionView {
    const SIZE: (f32, f32) = (CARD_W, CARD_H);
    const TYPES: bool = false;

    fn make(hwnd: isize, island: Rc<RefCell<IslandGlass>>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self {
            hwnd,
            island,
            popup: None,
            _watch: None,
            open: false,
            group_by_app: true,
            spaces: vec!["Desktop 1".to_string(), "Desktop 2".to_string()],
            active_space: 0,
            snapshot: MissionSnapshot::default(),
        }
    }

    fn opened(&mut self, dark: bool, _window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.refresh();
        if self.popup.is_none() && self.hwnd != 0 {
            self.popup = Some(PopupGlass::start_dock_panel(self.hwnd, dark));
            self._watch = Some(glass_watch::watch(cx, |this: &mut Self| this.popup.as_mut()));
        }
        cx.notify();
    }

    fn closed(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self._watch = None;
        self.popup = None;
        cx.notify();
    }
}

impl Render for MissionView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().size_full().into_any_element();
        }
        let (pal, _) = host::frame_palette_raw(&self.island, window);
        let dark = pal.mix < 0.5;
        let theme = if dark { crate::theme::Palette::dark() } else { crate::theme::Palette::light() };
        let fallback = self.popup.as_ref().is_none_or(|g| g.fallback());
        let fill = glass_watch::dock_panel_fill(dark, fallback);
        let (btn, hover) = card::buttons(dark);
        let sep = pal.separator().hsla();
        let text = pal.text().hsla();
        let secondary = pal.text_secondary().hsla();

        let desktops = self.snapshot.desktops.clone();
        let current = self.snapshot.current_windows.clone();
        let minimized = self.snapshot.minimized_windows.clone();
        let group_by_app = self.group_by_app;
        let can_add_space = self.spaces.len() < mission::MAX_SPACES;

        let body = v_flex()
            .size_full()
            .p(px(14.0))
            .gap(px(12.0))
            .rounded(crate::theme::RADIUS)
            .bg(fill)
            .border_1()
            .border_color(sep)
            .text_color(text)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(Icon::new(L::LayoutGrid).size(px(15.0)).text_color(theme.accent))
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Mission Control")),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .items_center()
                            .child(
                                div()
                                    .id("mission-group-toggle")
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded_full()
                                    .bg(if group_by_app { theme.selection } else { btn })
                                    .border_1()
                                    .border_color(if group_by_app { theme.accent } else { sep })
                                    .text_size(px(11.0))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                                        cx.stop_propagation();
                                        me.group_by_app = !me.group_by_app;
                                        cx.notify();
                                    }))
                                    .child("Group"),
                            )
                            .child(
                                div()
                                    .id("mission-close")
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded_full()
                                    .bg(btn)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.defer(dismiss))
                                    .child(Icon::new(L::X).size(px(12.0)).text_color(secondary)),
                            ),
                    ),
            )
            // Virtual desktops strip with + New Space button (up to 16 Spaces)
            .child(
                h_flex()
                    .gap(px(6.0))
                    .items_center()
                    .children(desktops.into_iter().map(|d| {
                        let idx = d.index;
                        h_flex()
                            .id(("mission-space", idx))
                            .flex_1()
                            .min_w_0()
                            .px(px(9.0))
                            .py(px(6.0))
                            .rounded(px(9.0))
                            .bg(if d.active { theme.selection } else { btn })
                            .border_1()
                            .border_color(if d.active { theme.accent } else { sep })
                            .justify_between()
                            .items_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                cx.stop_propagation();
                                me.active_space = idx;
                                me.refresh();
                                cx.notify();
                            }))
                            .child(div().truncate().text_xs().font_weight(FontWeight::SEMIBOLD).child(d.name))
                            .child(div().text_size(px(10.5)).text_color(secondary).child(d.window_count.to_string()))
                    }))
                    .when(can_add_space, |row| {
                        row.child(
                            div()
                                .id("mission-add-space")
                                .px(px(9.0))
                                .py(px(6.0))
                                .rounded(px(9.0))
                                .bg(btn)
                                .border_1()
                                .border_color(sep)
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                                    cx.stop_propagation();
                                    me.add_space(cx);
                                }))
                                .child(Icon::new(L::Plus).size(px(13.0)).text_color(text)),
                        )
                    }),
            )
            // Open windows list
            .child(
                v_flex()
                    .id("mission-windows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap(px(6.0))
                    .when(current.is_empty() && minimized.is_empty(), |d| {
                        d.child(div().text_xs().text_color(secondary).py(px(24.0)).child("No open windows"))
                    })
                    .children(current.into_iter().chain(minimized).map(|w| {
                        let hwnd = w.hwnd;
                        let title = if w.title.is_empty() { format!("Window {hwnd}") } else { w.title };
                        let state = if w.minimized { "Minimized" } else { "Open" };
                        h_flex()
                            .id(("mission-win", hwnd as usize))
                            .w_full()
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(9.0))
                            .bg(btn)
                            .border_1()
                            .border_color(sep)
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                cx.stop_propagation();
                                let _ = rf_win::switcher::activate::activate(&mut rf_win::switcher::activate::Win32Ops, hwnd);
                                cx.defer(dismiss);
                            })
                            .child(div().flex_1().min_w_0().truncate().text_xs().child(title))
                            .child(div().text_size(px(10.5)).text_color(secondary).child(state))
                    })),
            );

        card::appear::<MissionView>(body, cx)
    }
}
