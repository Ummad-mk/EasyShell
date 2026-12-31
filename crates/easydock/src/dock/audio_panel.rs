//! EasyAudio panel: unified per-app volume mixer, output switcher, and media controls.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::easy_audio::{AudioAction, AudioDevice, AudioSnapshot, apply_action};

use super::backdrop::IslandGlass;
use super::card::{self, Card};
use super::host::{self, MonId};
use crate::glass_watch::{self, PopupGlass};

const CARD_W: f32 = 360.0;
const CARD_H: f32 = 380.0;

pub fn toggle(mon: MonId, cx: &mut App) {
    card::toggle::<AudioView>(mon, cx);
}

pub fn dismiss(cx: &mut App) {
    card::dismiss::<AudioView>(cx);
}

struct AudioView {
    hwnd: isize,
    island: Rc<RefCell<IslandGlass>>,
    popup: Option<PopupGlass>,
    _watch: Option<Task<()>>,
    open: bool,
    snapshot: AudioSnapshot,
}

impl AudioView {
    fn dispatch(&mut self, action: AudioAction, cx: &mut Context<Self>) {
        apply_action(&mut self.snapshot, &action);
        cx.notify();
    }
}

impl Card for AudioView {
    const SIZE: (f32, f32) = (CARD_W, CARD_H);
    const TYPES: bool = false;

    fn make(hwnd: isize, island: Rc<RefCell<IslandGlass>>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        let snapshot = AudioSnapshot {
            master_volume: 0.75,
            master_muted: false,
            outputs: vec![AudioDevice {
                id: "default".into(),
                name: "System Default Output".into(),
                is_default: true,
            }],
            apps: Vec::new(),
            media: None,
        };
        Self { hwnd, island, popup: None, _watch: None, open: false, snapshot }
    }

    fn opened(&mut self, dark: bool, _window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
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

impl Render for AudioView {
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
        let pct = (self.snapshot.master_volume * 100.0).round() as i32;
        let muted = self.snapshot.master_muted;

        let body = v_flex()
            .w(px(CARD_W))
            .h(px(CARD_H))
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
                            .child(Icon::new(L::Volume2).size(px(15.0)).text_color(theme.accent))
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("EasyAudio")),
                    )
                    .child(
                        div()
                            .id("audio-close")
                            .px(px(7.0))
                            .py(px(3.0))
                            .rounded_full()
                            .bg(btn)
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.defer(dismiss))
                            .child(Icon::new(L::X).size(px(12.0)).text_color(secondary)),
                    ),
            )
            // Master volume bar
            .child(
                v_flex()
                    .p(px(10.0))
                    .gap(px(8.0))
                    .rounded(px(10.0))
                    .bg(btn)
                    .border_1()
                    .border_color(sep)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child("Master Output"))
                            .child(div().text_xs().text_color(secondary).child(if muted { "Muted".into() } else { format!("{pct}%") })),
                    )
                    .child(
                        h_flex()
                            .gap(px(8.0))
                            .items_center()
                            .child(
                                div()
                                    .id("audio-mute")
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded_full()
                                    .bg(if muted { theme.selection } else { hover })
                                    .cursor_pointer()
                                    .active(|s| s.opacity(super::motion::PRESS_OPACITY))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|me, _, _, cx| {
                                        me.dispatch(AudioAction::ToggleMasterMute, cx);
                                    }))
                                    .child(Icon::new(if muted { L::VolumeX } else { L::Volume2 }).size(px(14.0))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(6.0))
                                    .rounded_full()
                                    .bg(sep)
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(if muted { 0.0 } else { self.snapshot.master_volume }))
                                            .rounded_full()
                                            .bg(theme.accent),
                                    ),
                            ),
                    ),
            )
            // Outputs
            .child(
                v_flex()
                    .gap(px(6.0))
                    .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(secondary).child("OUTPUT DEVICES"))
                    .children(self.snapshot.outputs.clone().into_iter().map(|dev| {
                        let id = dev.id.clone();
                        h_flex()
                            .id(("audio-dev", dev.id.len()))
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(9.0))
                            .bg(if dev.is_default { theme.selection } else { btn })
                            .border_1()
                            .border_color(if dev.is_default { theme.accent } else { sep })
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .active(|s| s.opacity(super::motion::PRESS_CARD_OPACITY))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |me, _, _, cx| {
                                me.dispatch(AudioAction::SelectOutput { device_id: id.clone() }, cx);
                            }))
                            .child(div().text_xs().child(dev.name))
                            .when(dev.is_default, |d| d.child(Icon::new(L::Check).size(px(13.0)).text_color(theme.accent)))
                    })),
            )
            // Per-app sessions
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(6.0))
                    .child(div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).text_color(secondary).child("APPLICATIONS"))
                    .when(self.snapshot.apps.is_empty(), |d| {
                        d.child(div().text_xs().text_color(secondary).child("No active app audio sessions"))
                    }),
            );

        card::appear::<AudioView>(body, cx)
    }
}
