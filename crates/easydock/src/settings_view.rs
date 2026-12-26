use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::select_box::{Choice, select_box};
use crate::settings::{self, Settings};
use crate::t;
use crate::theme::{self, Palette};

#[derive(Default)]
struct UiState {
    hg_focus: Vec<FocusHandle>,
}

impl Global for UiState {}

fn ui(cx: &mut App) -> &mut UiState {
    if !cx.has_global::<UiState>() {
        cx.set_global(UiState::default());
    }
    cx.global_mut::<UiState>()
}

// ---------------------------------------------------------------- controls

pub(crate) fn switch(
    id: impl Into<ElementId>,
    p: &Palette,
    on: bool,
    toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let id: ElementId = id.into();
    let track: AnyElement = if p.liquid {
        crate::liquid::switch_track(id.into(), p, on, false, toggle)
    } else {
        let knob = if on { p.accent_text } else { p.text_secondary };
        h_flex()
            .id(id)
            .w(px(40.))
            .h(px(20.))
            .px(px(3.))
            .items_center()
            .rounded_full()
            .border_1()
            .tab_index(0)
            .focus_visible(|s| s.border_color(p.text))
            .when(on, |d| d.bg(p.accent).border_color(p.accent).justify_end())
            .when(!on, |d| d.border_color(p.text_secondary).hover(|s| s.bg(p.hover)))
            .child(div().size(px(12.)).rounded_full().bg(knob))
            .on_click(move |_, window, cx| toggle(window, cx))
            .into_any_element()
    };
    h_flex()
        .gap_3()
        .items_center()
        .child(div().text_sm().text_color(p.text_secondary).child(if on { t!("Açık") } else { t!("Kapalı") }))
        .child(track)
        .into_any_element()
}

pub(crate) fn sw(id: &'static str, p: &Palette, on: bool, set: fn(&mut Settings, bool)) -> AnyElement {
    switch(id, p, on, move |_, cx| settings::update(cx, |s| set(s, !on)))
}

pub(crate) fn dropdown<T: Copy + PartialEq + 'static>(
    id: &'static str,
    p: &Palette,
    current: T,
    options: Vec<(T, String)>,
    set: fn(&mut Settings, T),
) -> AnyElement {
    dropdown_with_disabled(id, p, current, options, |_| false, set)
}

pub(crate) fn dropdown_with_disabled<T: Copy + PartialEq + 'static>(
    id: &'static str,
    p: &Palette,
    current: T,
    options: Vec<(T, String)>,
    is_disabled: impl Fn(T) -> bool + Copy + 'static,
    set: fn(&mut Settings, T),
) -> AnyElement {
    let label = options
        .iter()
        .find(|(v, _)| *v == current)
        .map(|(_, l)| l.clone())
        .unwrap_or_default();
    select_box(id, p, label, move |_| {
        options
            .iter()
            .map(|(v, l)| {
                let v = *v;
                let disabled = is_disabled(v);
                Choice::new(l.clone(), v == current, move |_, cx| {
                    if !disabled {
                        settings::update(cx, |s| set(s, v));
                    }
                })
                .disabled(disabled)
            })
            .collect()
    })
}

pub(crate) fn button(
    id: impl Into<ElementId>,
    p: &Palette,
    label: impl Into<SharedString>,
    run: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .h(px(32.))
        .px_4()
        .flex()
        .items_center()
        .rounded(theme::RADIUS_SM)
        .bg(p.hover)
        .border_1()
        .border_color(p.border)
        .text_sm()
        .cursor_pointer()
        .tab_index(0)
            .focus_visible(|s| s.border_color(p.text))
        .hover(|s| s.bg(p.pressed))
        .active(|s| s.opacity(0.8))
        .child(label.into())
        .on_click(move |_, window, cx| run(window, cx))
        .into_any_element()
}

pub(crate) const WORDS_MIN: f32 = 120.0;

pub(crate) fn beside(control: AnyElement) -> Div {
    h_flex().flex_shrink_0().max_w_full().ml_auto().child(control)
}

pub(crate) fn card_body(
    p: &Palette,
    icon: L,
    title: SharedString,
    desc: Option<SharedString>,
    control: Option<AnyElement>,
) -> Div {
    h_flex()
        .min_h(px(64.))
        .px_4()
        .py_3()
        .gap_x_4()
        .gap_y_2()
        .items_center()
        .flex_wrap()
        .child(
            h_flex()
                .flex_1()
                .min_w(px(WORDS_MIN + 34.))
                .gap_3p5()
                .items_center()
                .child(
                    div()
                        .w(px(34.))
                        .h(px(34.))
                        .rounded(px(9.))
                        .bg(p.content_bg)
                        .border_1()
                        .border_color(p.divider)
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(Icon::new(icon).size(px(16.5)).text_color(p.accent)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(p.text).child(title))
                        .children(desc.map(|d| div().text_xs().text_color(p.text_secondary).child(d))),
                ),
        )
        .children(control.map(beside))
}

pub(crate) fn shell(p: &Palette) -> Div {
    v_flex()
        .w_full()
        .rounded(px(12.))
        .bg(p.card_bg)
        .border_1()
        .border_color(p.border)
}

pub(crate) fn card(
    p: &Palette,
    icon: L,
    title: &str,
    desc: Option<&str>,
    control: AnyElement,
) -> AnyElement {
    shell(p)
        .child(card_body(
            p,
            icon,
            title.to_string().into(),
            desc.map(|d| d.to_string().into()),
            Some(control),
        ))
        .into_any_element()
}

pub(crate) fn pill_tag(p: &Palette, text: impl Into<SharedString>, active: bool) -> AnyElement {
    div()
        .px_2p5()
        .py(px(2.5))
        .rounded_full()
        .bg(if active { p.selection } else { p.hover })
        .border_1()
        .border_color(if active { p.selection_border } else { p.border })
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if active { p.accent } else { p.text_secondary })
        .child(text.into())
        .into_any_element()
}

pub(crate) fn bento_toggle(
    id: &'static str,
    p: &Palette,
    icon: L,
    title: &str,
    desc: &str,
    on: bool,
    toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let icon_bg = if on { p.selection } else { p.content_bg };
    let icon_border = if on { p.selection_border } else { p.divider };
    let track: AnyElement = if p.liquid {
        crate::liquid::switch_track(id.into(), p, on, false, toggle)
    } else {
        let knob = if on { p.accent_text } else { p.text_secondary };
        h_flex()
            .id(id)
            .w(px(38.))
            .h(px(20.))
            .px(px(3.))
            .items_center()
            .rounded_full()
            .border_1()
            .cursor_pointer()
            .tab_index(0)
            .focus_visible(|s| s.border_color(p.text))
            .when(on, |d| d.bg(p.accent).border_color(p.accent).justify_end())
            .when(!on, |d| d.border_color(p.text_secondary).hover(|s| s.bg(p.hover)))
            .child(div().size(px(12.)).rounded_full().bg(knob))
            .on_click(move |_, window, cx| toggle(window, cx))
            .into_any_element()
    };
    v_flex()
        .size_full()
        .min_h(px(94.))
        .p_3p5()
        .gap_2()
        .justify_between()
        .rounded(px(12.))
        .bg(p.card_bg)
        .border_1()
        .border_color(if on { p.selection_border } else { p.border })
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .w(px(30.))
                        .h(px(30.))
                        .rounded(px(8.))
                        .bg(icon_bg)
                        .border_1()
                        .border_color(icon_border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(Icon::new(icon).size(px(15.)).text_color(if on { p.accent } else { p.text_secondary })),
                )
                .child(track),
        )
        .child(
            v_flex()
                .gap_0p5()
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(title.to_string()))
                .child(div().text_xs().text_color(p.text_secondary).child(desc.to_string())),
        )
        .into_any_element()
}

pub(crate) fn bento_sw(
    id: &'static str,
    p: &Palette,
    icon: L,
    title: &str,
    desc: &str,
    on: bool,
    set: fn(&mut Settings, bool),
) -> AnyElement {
    bento_toggle(id, p, icon, title, desc, on, move |_, cx| {
        settings::update(cx, |s| set(s, !on));
    })
}

pub(crate) fn bento_pairs(items: Vec<AnyElement>) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    let mut iter = items.into_iter();
    while let Some(first) = iter.next() {
        let mut row = h_flex().w_full().gap_3().items_stretch().child(div().flex_1().min_w_0().child(first));
        if let Some(second) = iter.next() {
            row = row.child(div().flex_1().min_w_0().child(second));
        } else {
            row = row.child(div().flex_1().min_w_0());
        }
        rows.push(row.into_any_element());
    }
    rows
}

pub(crate) fn section(p: &Palette, title: &str) -> AnyElement {
    h_flex()
        .pt_3()
        .pb_1()
        .gap_2()
        .items_center()
        .child(div().w(px(3.5)).h(px(12.)).rounded_full().bg(p.accent))
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::BOLD)
                .text_color(p.text_secondary)
                .child(title.to_string()),
        )
        .into_any_element()
}

// ---------------------------------------------------------------- sliders

const SLIDER_W: f32 = 180.0;
const THUMB: f32 = 16.0;

static SLIDER_HELD: AtomicUsize = AtomicUsize::new(usize::MAX);
static HG_DRAG: AtomicUsize = AtomicUsize::new(usize::MAX);

#[derive(Clone)]
struct SliderDrag(usize);

struct SliderGhost;
impl Render for SliderGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn slider_position_at(x: f32, left: f32, width: f32, thumb_w: f32, max: u8) -> u8 {
    let usable = (width - thumb_w).max(1.0);
    let frac = ((x - left - thumb_w / 2.0) / usable).clamp(0.0, 1.0);
    (frac * f32::from(max)).round() as u8
}

fn slider_key_in(now: u8, key: &str, shift: bool, max: u8, big: u8) -> Option<u8> {
    let step = if shift { big } else { 1 };
    match key {
        "left" | "down" => Some(now.saturating_sub(step)),
        "right" | "up" => Some(now.saturating_add(step).min(max)),
        "home" => Some(0),
        "end" => Some(max),
        "pageup" => Some(now.saturating_add(big).min(max)),
        "pagedown" => Some(now.saturating_sub(big)),
        _ => None,
    }
}

pub(crate) type SliderStep = Rc<dyn Fn(u8, &mut App)>;
pub(crate) type SliderEnd = Rc<dyn Fn(&mut App)>;

#[derive(Clone)]
pub(crate) struct SliderSpec {
    pub id: usize,
    pub max: u8,
    pub big: u8,
    pub get: Rc<dyn Fn(&App) -> u8>,
    pub apply: SliderStep,
    pub release: Option<SliderEnd>,
}

pub(crate) fn slider_for(
    spec: SliderSpec,
    p: &Palette,
    value: u8,
    focus: FocusHandle,
    dragging: bool,
) -> AnyElement {
    let id = spec.id;
    let max = spec.max.max(1);
    let value = value.min(max);
    let frac = f32::from(value) / f32::from(max);
    let liquid = p.liquid;
    let thumb_w = if liquid { crate::liquid::SL_REST_W } else { THUMB };
    let group: Option<SharedString> = liquid.then(|| format!("hg-slider-{id}").into());
    let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let (apply_down, apply_drag, apply_key) = (spec.apply.clone(), spec.apply.clone(), spec.apply.clone());
    let (b_down, f_down) = (bounds.clone(), focus.clone());
    let (b_drag, b_probe) = (bounds.clone(), bounds.clone());
    let root = div()
        .id(("hg-slider", id))
        .when_some(group.clone(), |d, g| d.group(g))
        .relative()
        .w(px(SLIDER_W))
        .h(px(24.))
        .flex_shrink_0()
        .cursor_pointer()
        .rounded(px(12.))
        .border_1()
        .border_color(transparent_black())
        .track_focus(&focus)
        .focus(|s| s.border_color(p.accent))
        .child(canvas(move |b, _, _| b_probe.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full());
    let root = if let Some(group) = group {
        let (track, lane) = crate::liquid::slider_parts(id, group, p, SLIDER_W - 2.0 * crate::liquid::SL_BORDER, frac, dragging);
        root.child(track).child(lane)
    } else {
        root.child(
            div()
                .absolute()
                .left(px(THUMB / 2.0))
                .right(px(THUMB / 2.0))
                .top(px(10.))
                .h(px(4.))
                .rounded_full()
                .bg(p.pressed)
                .child(div().h_full().rounded_full().bg(p.accent).w(relative(frac))),
        )
        .child(
            div().absolute().top(px(3.)).left_0().right(px(THUMB)).h(px(THUMB)).child(
                div()
                    .absolute()
                    .top_0()
                    .left(relative(frac))
                    .size(px(THUMB))
                    .rounded_full()
                    .bg(p.card_bg)
                    .border_1()
                    .border_color(p.border)
                    .child(div().m(px(4.)).size(px(8.)).rounded_full().bg(p.accent)),
            ),
        )
    };
    let root = root
        .on_mouse_down(MouseButton::Left, move |e, window, cx| {
            window.focus(&f_down, cx);
            SLIDER_HELD.store(id, Ordering::Relaxed);
            let b = b_down.get();
            apply_down(slider_position_at(f32::from(e.position.x), f32::from(b.left()), f32::from(b.size.width), thumb_w, max), cx);
            cx.stop_propagation();
        })
        .on_drag(SliderDrag(id), |_, _, _, cx| cx.new(|_| SliderGhost))
        .on_drag_move(move |e: &DragMoveEvent<SliderDrag>, window, cx| {
            if e.drag(cx).0 == id {
                if liquid && HG_DRAG.swap(id, Ordering::Relaxed) != id {
                    window.refresh();
                }
                let b = b_drag.get();
                apply_drag(slider_position_at(f32::from(e.event.position.x), f32::from(b.left()), f32::from(b.size.width), thumb_w, max), cx);
            }
        })
        .capture_key_down({
            let get = spec.get.clone();
            let big = spec.big;
            move |ev: &KeyDownEvent, _, cx| {
                let now = get(cx);
                if let Some(v) = slider_key_in(now, ev.keystroke.key.as_str(), ev.keystroke.modifiers.shift, max, big) {
                    apply_key(v, cx);
                    cx.stop_propagation();
                }
            }
        });
    let release = spec.release.clone();
    if !liquid && release.is_none() {
        return root.into_any_element();
    }
    let (release_in, release_out) = (release.clone(), release);
    root.on_mouse_up(MouseButton::Left, move |_, window, cx| {
        HG_DRAG.store(usize::MAX, Ordering::Relaxed);
        window.refresh();
        if let Some(r) = &release_in
            && SLIDER_HELD.swap(usize::MAX, Ordering::Relaxed) == id
        {
            r(cx);
        }
    })
    .on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
        HG_DRAG.store(usize::MAX, Ordering::Relaxed);
        window.refresh();
        if let Some(r) = &release_out
            && SLIDER_HELD.swap(usize::MAX, Ordering::Relaxed) == id
        {
            r(cx);
        }
    })
    .into_any_element()
}

pub(crate) fn slider_dragged(cx: &App, id: usize) -> bool {
    if !cx.has_active_drag() {
        HG_DRAG.store(usize::MAX, Ordering::Relaxed);
        return false;
    }
    HG_DRAG.load(Ordering::Relaxed) == id
}

pub(crate) fn hg_focus(cx: &mut App, i: usize) -> FocusHandle {
    while ui(cx).hg_focus.len() <= i {
        let h = cx.focus_handle();
        ui(cx).hg_focus.push(h);
    }
    ui(cx).hg_focus[i].clone()
}
