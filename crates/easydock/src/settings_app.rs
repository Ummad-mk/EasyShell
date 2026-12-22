//! EasyShell Hub desktop cockpit: sidebar navigation across Interface, Telemetry & Power,
//! and System categories with live visual theme swatches, EasyBar surface parity controls,
//! Bento feature cards, live global search, and instant Windows hardware/shell controls.

use std::rc::Rc;
use std::sync::atomic::Ordering;

use futures::StreamExt;
use gpui_kit::assets::IconName as L;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Icon, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::settings::{
    self, AnimPref, BackdropPref, DockAppsWhere, DockLayoutMode, DockMagnify, DockPosition, DockSearch,
    EdgePanelSide, MacWidgetId, Settings, ThemePref, TopPillIdleStyle,
};
use crate::settings_view::{
    SliderSpec, bento_pairs, bento_sw, bento_toggle, button, card, card_body, dropdown, hg_focus, pill_tag, section,
    shell, slider_dragged, slider_for, sw, switch,
};
use crate::theme::{self, Palette};

pub const SETTINGS_APP: &str = "easydock-hub";

fn world_city_options() -> Vec<(u8, String)> {
    rf_win::sysstatus::world_clock::preset_cities()
        .into_iter()
        .enumerate()
        .map(|(i, c)| (i as u8, c.city))
        .collect()
}

fn theme_options() -> Vec<(ThemePref, String)> {
    vec![
        (ThemePref::System, "System".into()),
        (ThemePref::Light, "Light".into()),
        (ThemePref::Dark, "Dark".into()),
        (ThemePref::Black, "Black (OLED)".into()),
        (ThemePref::Emperor, "Emperor (White & Gold)".into()),
        (ThemePref::EmperorDark, "Emperor Dark (Obsidian & Gold)".into()),
        (ThemePref::Translucent, "Translucent Glass".into()),
        (ThemePref::Acrylic, "Acrylic Frosted".into()),
    ]
}

fn bar_theme_options() -> Vec<(Option<ThemePref>, String)> {
    let mut out = vec![(None, "Follow Shell Theme".into())];
    for (t, lbl) in theme_options() {
        out.push((Some(t), lbl));
    }
    out
}

fn app_logo_image() -> Option<std::sync::Arc<gpui::RenderImage>> {
    static LOGO: std::sync::OnceLock<Option<std::sync::Arc<gpui::RenderImage>>> = std::sync::OnceLock::new();
    LOGO.get_or_init(|| {
        let bytes = include_bytes!("../../../assests/EasyShell_logo.png");
        let dyn_img = image::load_from_memory(bytes).ok()?;
        let resized = dyn_img.resize_exact(128, 128, image::imageops::FilterType::Lanczos3);
        let mut rgba = resized.into_rgba8();
        for p in rgba.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        Some(std::sync::Arc::new(gpui::RenderImage::new(vec![image::Frame::new(rgba)])))
    })
    .clone()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Layout,
    Appearance,
    EdgePanel,
    TopPill,
    Widgets,
    PowerStats,
    System,
    Help,
}

impl Category {
    const ALL: [Category; 8] = [
        Category::Layout,
        Category::Appearance,
        Category::EdgePanel,
        Category::TopPill,
        Category::Widgets,
        Category::PowerStats,
        Category::System,
        Category::Help,
    ];

    fn group(self) -> &'static str {
        match self {
            Category::Layout | Category::Appearance | Category::EdgePanel | Category::TopPill | Category::Widgets => "INTERFACE",
            Category::PowerStats => "TELEMETRY & POWER",
            Category::System | Category::Help => "SYSTEM & GUIDE",
        }
    }

    fn tab_label(self) -> &'static str {
        match self {
            Category::Layout => "Layout & Mode",
            Category::Appearance => "Appearance",
            Category::EdgePanel => "Edge Panel",
            Category::TopPill => "EasyBar & Pill",
            Category::Widgets => "EasyWidgets",
            Category::PowerStats => "Power & Stats",
            Category::System => "System & Boot",
            Category::Help => "Help & Guide",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Category::Layout => "Layout & Workspace",
            Category::Appearance => "Themes & Surfaces",
            Category::EdgePanel => "Apps Edge Panel",
            Category::TopPill => "EasyBar & Top Pill",
            Category::Widgets => "Desktop EasyWidgets",
            Category::PowerStats => "EasyStats, EasyBattery & Awake",
            Category::System => "System, Startup & Motion",
            Category::Help => "EasyShell Guide",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Category::Layout => "Choose Split Shell (Edge Panel + EasyBar) or Classic 3-Island Dock, and tune edge handle geometry.",
            Category::Appearance => "Live material presets, visual theme swatches for Dock & Hub, glass opacity, Seasonal Snow, and magnification.",
            Category::EdgePanel => "Tune pinned shortcuts, hover window previews, app ordering, and multi-monitor app rules.",
            Category::TopPill => "Configure edge-to-edge EasyBar with full Dock theme/glass parity, or customize the hover Top Pill & modules.",
            Category::Widgets => "Drag & swap 9 Clock designs, 3 Weather Stations, and the interactive Resonance Studio Now Playing deck.",
            Category::PowerStats => "Control Lenovo 80% Bypass/Conservation Mode, Rapid Charge, EasyAwake, Temperature Units, and EasyStats Modules.",
            Category::System => "Zero-delay Windows logon startup, taskbar recovery, spring physics speed, and factory reset.",
            Category::Help => "Quick reference covering EasyBar themes, Now Playing controls, instant boot, EasyWidgets, and troubleshooting.",
        }
    }

    fn icon(self) -> L {
        match self {
            Category::Layout => L::LayoutGrid,
            Category::Appearance => L::Palette,
            Category::EdgePanel => L::PanelRight,
            Category::TopPill => L::PanelTop,
            Category::Widgets => L::Sparkles,
            Category::PowerStats => L::Gauge,
            Category::System => L::Settings,
            Category::Help => L::Info,
        }
    }
}

fn bar_core_items() -> Vec<(
    &'static str,
    L,
    &'static str,
    &'static str,
    &'static str,
    fn(&crate::settings::TopPillSettings) -> bool,
    fn(&mut Settings, bool),
)> {
    vec![
        ("sa-bar-c-start", L::LayoutGrid, "Start Grid Icon", "Show the Start menu grid trigger on left of EasyBar.", "easybar start grid left", |t| t.bar_show_start, |s, v| s.dock_top_pill.bar_show_start = v),
        ("sa-bar-c-brand", L::AppWindow, "EasyShell Brand", "Show the bold EasyShell Hub shortcut on EasyBar.", "easybar easyshell brand title left", |t| t.bar_show_brand, |s, v| s.dock_top_pill.bar_show_brand = v),
        ("sa-bar-c-search", L::Search, "Search Trigger", "Show the quick Search button on left of EasyBar.", "easybar search button left", |t| t.bar_show_search, |s, v| s.dock_top_pill.bar_show_search = v),
        ("sa-bar-c-cpu", L::Activity, "CPU Stats Icon", "Show the CPU gauge button in EasyStats cluster.", "easybar stats cpu icon", |t| t.bar_show_stats_cpu, |s, v| s.dock_top_pill.bar_show_stats_cpu = v),
        ("sa-bar-c-mem", L::HardDrive, "Memory Stats Icon", "Show the Memory usage icon in EasyStats cluster.", "easybar stats memory ram icon", |t| t.bar_show_stats_mem, |s, v| s.dock_top_pill.bar_show_stats_mem = v),
        ("sa-bar-c-sens", L::Thermometer, "Sensors Temp Icon", "Show the Sensors thermal icon in EasyBar.", "easybar stats sensors temp icon", |t| t.bar_show_stats_sensors, |s, v| s.dock_top_pill.bar_show_stats_sensors = v),
        ("sa-bar-c-bat", L::Zap, "EasyBattery Icon", "Show the EasyBattery lightning bolt icon.", "easybar stats battery power icon", |t| t.bar_show_stats_battery, |s, v| s.dock_top_pill.bar_show_stats_battery = v),
        ("sa-bar-c-tray", L::ChevronUp, "System Tray Area", "Show Windows tray icons & overflow chevron.", "easybar system tray icons", |t| t.bar_show_tray, |s, v| s.dock_top_pill.bar_show_tray = v),
        ("sa-bar-c-awake", L::Coffee, "EasyAwake Coffee", "Show the Keep-Screen-Awake Coffee button.", "easybar easyawake coffee icon", |t| t.bar_show_awake, |s, v| s.dock_top_pill.bar_show_awake = v),
        ("sa-bar-c-status", L::Wifi, "Status Cluster", "Show Wi-Fi, Volume, Battery %, and Language buttons.", "easybar wifi volume battery status", |t| t.bar_show_status_icons, |s, v| s.dock_top_pill.bar_show_status_icons = v),
        ("sa-bar-c-clock", L::Clock, "Date & Clock", "Show the fixed-width inline Date & Time readout.", "easybar clock time date", |t| t.bar_show_clock, |s, v| s.dock_top_pill.bar_show_clock = v),
        ("sa-bar-c-bell", L::Bell, "Notification Bell", "Show the notification bell & DND badge.", "easybar bell notifications dnd", |t| t.bar_show_bell, |s, v| s.dock_top_pill.bar_show_bell = v),
    ]
}

fn swatch_colors(t: Option<ThemePref>) -> (u32, u32, u32, &'static str, &'static str) {
    match t {
        None => (0x252B3B, 0x38BDF8, 0x64748B, "Follow Shell", "Inherits Dock theme & surface"),
        Some(ThemePref::System) => (0x2A3244, 0x60CDFF, 0x94A3B8, "System", "Adaptive Liquid Glass"),
        Some(ThemePref::Light) => (0xF5F5F7, 0x0066CC, 0xCBD5E1, "Light", "Crisp bright daylight tint"),
        Some(ThemePref::Dark) => (0x18181E, 0x60CDFF, 0x3F3F46, "Dark", "Deep slate smoked glass"),
        Some(ThemePref::Black) => (0x000000, 0xFFFFFF, 0x27272A, "Black (OLED)", "Pure #000000 contrast"),
        Some(ThemePref::Translucent) => (0x161B26, 0x7DD3FC, 0x94A3B8, "Translucent", "Flat see-through tint"),
        Some(ThemePref::Acrylic) => (0x1E2430, 0xA5B4FC, 0x64748B, "Acrylic", "Dense frosted blur"),
        Some(ThemePref::Emperor) => (0xFFFFFF, 0xD4AF37, 0xD4AF37, "Emperor", "Pure White & Royal Gold"),
        Some(ThemePref::EmperorDark) => (0x09090B, 0xD4AF37, 0xD4AF37, "Emperor Dark", "Obsidian & Royal Gold"),
    }
}

fn theme_swatch_tile<T: Copy + PartialEq + 'static>(
    id: (&'static str, usize),
    p: &Palette,
    value: T,
    selected: bool,
    swatch: Option<ThemePref>,
    on_pick: impl Fn(&mut Settings, T) + 'static,
) -> AnyElement {
    let (bg_hex, accent_hex, ring_hex, label, sub) = swatch_colors(swatch);
    v_flex()
        .id(id)
        .flex_1()
        .min_w(px(155.))
        .p_2p5()
        .gap_2()
        .rounded(px(11.))
        .bg(if selected { p.selection } else { p.card_bg })
        .border_1()
        .border_color(if selected { p.selection_border } else { p.border })
        .cursor_pointer()
        .hover(|st| st.bg(p.tile_hover))
        .on_click(move |_, _, cx| settings::update(cx, |st| on_pick(st, value)))
        .child(
            h_flex()
                .w_full()
                .h(px(28.))
                .px_2()
                .items_center()
                .justify_between()
                .rounded(px(7.))
                .bg(rgb(bg_hex))
                .border_1()
                .border_color(rgb(ring_hex))
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(div().size(px(7.)).rounded_full().bg(rgb(accent_hex)))
                        .child(div().w(px(22.)).h(px(4.)).rounded_full().bg(rgb(accent_hex))),
                )
                .when(selected, |d| d.child(Icon::new(L::Check).size(px(12.)).text_color(rgb(accent_hex)))),
        )
        .child(
            v_flex()
                .gap(px(1.))
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(label))
                .child(div().text_size(px(10.)).text_color(p.text_secondary).child(sub)),
        )
        .into_any_element()
}

fn theme_swatch_grid<T: Copy + PartialEq + 'static>(
    id_prefix: &'static str,
    p: &Palette,
    current: T,
    items: Vec<(T, Option<ThemePref>)>,
    on_pick: fn(&mut Settings, T),
) -> AnyElement {
    let tiles: Vec<AnyElement> = items
        .into_iter()
        .enumerate()
        .map(|(ix, (val, swatch))| theme_swatch_tile((id_prefix, ix), p, val, val == current, swatch, on_pick))
        .collect();
    let mut rows = v_flex().w_full().gap_2();
    let mut it = tiles.into_iter();
    while let Some(a) = it.next() {
        let b = it.next();
        let c = it.next();
        let d = it.next();
        let mut row = h_flex().w_full().gap_2().items_stretch().child(div().flex_1().min_w_0().child(a));
        row = row.child(if let Some(el) = b { div().flex_1().min_w_0().child(el) } else { div().flex_1().min_w_0() });
        row = row.child(if let Some(el) = c { div().flex_1().min_w_0().child(el) } else { div().flex_1().min_w_0() });
        row = row.child(if let Some(el) = d { div().flex_1().min_w_0().child(el) } else { div().flex_1().min_w_0() });
        rows = rows.child(row);
    }
    rows.into_any_element()
}

fn layout_mode_cards(p: &Palette, s: &Settings) -> AnyElement {
    let split = s.dock_layout_mode == DockLayoutMode::EdgeAndTopPill;
    let card_fn = |id: &'static str, active: bool, mode: DockLayoutMode, title: &'static str, desc: &'static str, is_split: bool| {
        v_flex()
            .id(id)
            .flex_1()
            .min_w_0()
            .p_3p5()
            .gap_3()
            .rounded(px(12.))
            .bg(if active { p.selection } else { p.card_bg })
            .border_1()
            .border_color(if active { p.selection_border } else { p.border })
            .cursor_pointer()
            .hover(|st| st.bg(p.tile_hover))
            .on_click(move |_, _, cx| settings::update(cx, |st| st.dock_layout_mode = mode))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(62.))
                    .rounded(px(9.))
                    .bg(p.content_bg)
                    .border_1()
                    .border_color(p.divider)
                    .overflow_hidden()
                    .when(is_split, |d| {
                        d.child(div().w_full().h(px(8.)).bg(p.accent))
                            .child(div().absolute().right(px(3.)).top(px(18.)).w(px(4.)).h(px(26.)).rounded_full().bg(p.accent))
                            .child(div().absolute().left(px(14.)).top(px(20.)).w(px(44.)).h(px(18.)).rounded(px(4.)).border_1().border_color(p.border))
                    })
                    .when(!is_split, |d| {
                        d.child(
                            h_flex()
                                .absolute()
                                .bottom(px(6.))
                                .left(px(16.))
                                .right(px(16.))
                                .gap_2()
                                .justify_center()
                                .child(div().w(px(26.)).h(px(9.)).rounded_full().bg(p.border))
                                .child(div().w(px(68.)).h(px(11.)).rounded_full().bg(p.accent))
                                .child(div().w(px(32.)).h(px(9.)).rounded_full().bg(p.border)),
                        )
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(p.text).child(title))
                    .child(pill_tag(p, if active { "Selected" } else { "Switch" }, active)),
            )
            .child(div().text_xs().text_color(p.text_secondary).child(desc))
    };
    h_flex()
        .w_full()
        .gap_3()
        .items_stretch()
        .child(card_fn(
            "sa-mode-split",
            split,
            DockLayoutMode::EdgeAndTopPill,
            "Split Shell (Edge Panel + EasyBar)",
            "Modern Android-style edge app launcher + edge-to-edge EasyBar or Dynamic Top Pill.",
            true,
        ))
        .child(card_fn(
            "sa-mode-classic",
            !split,
            DockLayoutMode::Classic,
            "Classic 3-Island Dock",
            "Floating macOS-inspired 3-island taskbar pinned to Bottom or Right edge.",
            false,
        ))
        .into_any_element()
}

fn surface_preset_row(id_prefix: &'static str, p: &Palette, s: &Settings) -> AnyElement {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Surface {
        Glass,
        Translucent,
        Acrylic,
        Solid,
        Emperor,
        EmperorDark,
    }
    let active = if s.dock_theme == ThemePref::EmperorDark {
        Surface::EmperorDark
    } else if s.dock_theme == ThemePref::Emperor {
        Surface::Emperor
    } else if s.dock_opaque {
        Surface::Solid
    } else if s.dock_theme == ThemePref::Acrylic {
        Surface::Acrylic
    } else if s.dock_theme == ThemePref::Translucent {
        Surface::Translucent
    } else {
        Surface::Glass
    };
    let pills = [
        (Surface::Glass, "Liquid Glass"),
        (Surface::Translucent, "Translucent"),
        (Surface::Acrylic, "Acrylic"),
        (Surface::Solid, "Solid"),
        (Surface::Emperor, "Emperor Gold"),
        (Surface::EmperorDark, "Obsidian Gold"),
    ];
    let row = h_flex().gap_1p5().flex_wrap().children(pills.into_iter().enumerate().map(|(ix, (mode, label))| {
        let on = mode == active;
        div()
            .id((id_prefix, ix))
            .h(px(28.))
            .px_3()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(if on { p.accent } else { p.border })
            .bg(if on { p.accent } else { p.hover })
            .text_xs()
            .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .text_color(if on { p.accent_text } else { p.text })
            .cursor_pointer()
            .when(!on, |d| d.hover(|st| st.bg(p.pressed)))
            .child(label)
            .on_click(move |_, _, cx| {
                settings::update(cx, |st| match mode {
                    Surface::Glass => {
                        st.dock_opaque = false;
                        if matches!(
                            st.dock_theme,
                            ThemePref::Translucent | ThemePref::Acrylic | ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark
                        ) {
                            st.dock_theme = ThemePref::System;
                        }
                    }
                    Surface::Translucent => {
                        st.dock_opaque = false;
                        st.dock_theme = ThemePref::Translucent;
                    }
                    Surface::Acrylic => {
                        st.dock_opaque = false;
                        st.dock_theme = ThemePref::Acrylic;
                    }
                    Surface::Solid => {
                        st.dock_opaque = true;
                        if matches!(st.dock_theme, ThemePref::Emperor | ThemePref::EmperorDark) {
                            st.dock_theme = ThemePref::Dark;
                        }
                    }
                    Surface::Emperor => {
                        st.dock_theme = ThemePref::Emperor;
                        st.dock_opaque = true;
                        st.theme = ThemePref::Emperor;
                        st.backdrop = BackdropPref::Solid;
                        st.dock_top_pill.menu_bar_theme = Some(ThemePref::Emperor);
                    }
                    Surface::EmperorDark => {
                        st.dock_theme = ThemePref::EmperorDark;
                        st.dock_opaque = true;
                        st.theme = ThemePref::EmperorDark;
                        st.backdrop = BackdropPref::Solid;
                        st.dock_top_pill.menu_bar_theme = Some(ThemePref::EmperorDark);
                    }
                });
            })
    }));
    card(
        p,
        L::Layers,
        "1-Click Material Presets",
        Some("Instantly apply Liquid Glass, Frosted Acrylic, Solid, Emperor White & Gold, or Obsidian & Gold across the shell."),
        row.into_any_element(),
    )
}

fn live_slider_row(
    p: &Palette,
    id: usize,
    icon: L,
    title: &str,
    desc: &str,
    value_label: String,
    pos: u8,
    max: u8,
    big: u8,
    get: Rc<dyn Fn(&App) -> u8>,
    apply: Rc<dyn Fn(u8, &mut App)>,
    cx: &mut App,
) -> AnyElement {
    let focus = hg_focus(cx, id);
    let dragging = slider_dragged(cx, id);
    let slider = slider_for(SliderSpec { id, max, big, get, apply, release: None }, p, pos, focus, dragging);
    let control = h_flex()
        .gap_3()
        .items_center()
        .child(slider)
        .child(
            div()
                .w(px(62.))
                .flex_shrink_0()
                .text_right()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_secondary)
                .child(value_label),
        )
        .into_any_element();
    card(p, icon, title, Some(desc), control)
}

/// Builds LIVE interactive setting cards matching `query` across every Hub tab —
/// giving direct toggle/dropdown/slider access right inside search results without page-jumping.
fn build_live_search_cards(
    query: &str,
    p: &Palette,
    s: &Settings,
    run_at_startup: bool,
    on_startup_toggle: impl Fn(&mut Window, &mut App) + 'static,
    cons: rf_win::dock::sysmon::ConservationState,
    view: WeakEntity<SettingsAppView>,
    cx: &mut App,
) -> Vec<AnyElement> {
    let words: Vec<&str> = query.split_whitespace().collect();
    let matches_q = |hay: &str| words.iter().all(|w| hay.contains(w));
    let mut out: Vec<AnyElement> = Vec::new();
    let ep = s.dock_edge_panel;
    let tp = s.dock_top_pill;

    if matches_q("surface preset theme liquid glass translucent acrylic solid emperor dark obsidian white gold") {
        out.push(surface_preset_row("sa-srch-surface", p, s));
    }
    if matches_q("dock pill theme system light dark black oled translucent acrylic emperor obsidian white gold") {
        out.push(card(
            p,
            L::Palette,
            "Dock & Pill Theme",
            Some("Applies to Dock, Edge Panel, Top Pill, and flyouts."),
            dropdown("sa-srch-dock-theme", p, s.dock_theme, theme_options(), |st, v| {
                st.dock_theme = v;
                st.dock_opaque = matches!(v, ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark);
            }),
        ));
    }
    if matches_q("hub theme easyshell window system light dark black oled translucent acrylic emperor obsidian white gold") {
        out.push(card(
            p,
            L::Palette,
            "EasyShell Hub Theme",
            Some("Applies only to the EasyShell Hub window."),
            dropdown("sa-srch-hub-theme", p, s.theme, theme_options(), |st, v| {
                st.theme = v;
                st.backdrop = match v {
                    ThemePref::Translucent | ThemePref::Acrylic => BackdropPref::Acrylic,
                    ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark => BackdropPref::Solid,
                    ThemePref::System | ThemePref::Light | ThemePref::Dark => BackdropPref::Glass,
                };
            }),
        ));
    }
    if matches_q("easybar theme system light dark black oled translucent acrylic emperor obsidian white gold follow") {
        out.push(card(
            p,
            L::PanelTop,
            "EasyBar Theme",
            Some("Set any Dock theme independently for EasyBar, or Follow Shell Theme."),
            dropdown("sa-srch-bar-theme", p, tp.menu_bar_theme, bar_theme_options(), |st, v| {
                st.dock_top_pill.menu_bar_theme = v;
            }),
        ));
    }
    if matches_q("easybar surface glass solid opaque mode") {
        out.push(card(
            p,
            L::Layers,
            "EasyBar Surface (Glass / Solid)",
            Some("Choose Live Glass or Solid fill for EasyBar independently of the Dock."),
            dropdown(
                "sa-srch-bar-surface",
                p,
                tp.bar_opaque,
                vec![
                    (None, "Automatic / Follow Shell".into()),
                    (Some(false), "Live Liquid Glass".into()),
                    (Some(true), "Solid Surface".into()),
                ],
                |st, v| st.dock_top_pill.bar_opaque = v,
            ),
        ));
    }
    if matches_q("easybar opacity translucent acrylic alpha") {
        let bar_op = tp.bar_opacity.unwrap_or(s.translucent_opacity).clamp(0.15, 0.85);
        let pos = (((bar_op * 100.0 - 15.0) / 5.0).round()) as u8;
        out.push(live_slider_row(
            p,
            24,
            L::Eye,
            "EasyBar Glass Opacity",
            "Surface opacity for Translucent/Acrylic EasyBar (15% to 85%).",
            format!("{}%", (bar_op * 100.0).round() as u32),
            pos,
            14,
            2,
            Rc::new(|cx| {
                let s = cx.global::<Settings>();
                let op = s.dock_top_pill.bar_opacity.unwrap_or(s.translucent_opacity).clamp(0.15, 0.85);
                ((op * 100.0 - 15.0) / 5.0).round() as u8
            }),
            Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_top_pill.bar_opacity = Some((f32::from(pos) * 5.0 + 15.0) / 100.0))),
            cx,
        ));
    }
    if matches_q("easybar macos menu bar top bar edge to edge reserve space") {
        out.push(card(p, L::Monitor, "EasyBar (Edge-to-Edge Top Bar)", Some("Replace the floating Top Pill with a sharp, edge-to-edge EasyBar."), sw("sa-srch-menubar", p, tp.menu_bar_mode, |st, v| st.dock_top_pill.menu_bar_mode = v)));
    }
    if matches_q("easybar active app name window menu foreground") {
        out.push(card(p, L::AppWindow, "EasyBar: Active App & Window Menu", Some("Show focused app name & quick window actions on EasyBar."), sw("sa-srch-bar-app", p, tp.bar_show_app_name, |st, v| st.dock_top_pill.bar_show_app_name = v)));
    }
    if matches_q("easybar now playing media music play pause center") {
        out.push(card(p, L::Music, "EasyBar: Now Playing Media Pill", Some("Show centered Now Playing pill with Prev/Play/Next & popup deck."), sw("sa-srch-bar-media", p, tp.bar_show_media, |st, v| st.dock_top_pill.bar_show_media = v)));
    }
    if matches_q("easybar live stats numbers cpu ram temperature power") {
        out.push(card(p, L::Activity, "EasyBar: Live Stats Numbers", Some("Show CPU %, RAM %, temp, and wattage next to EasyBar stats icons."), sw("sa-srch-bar-stats-num", p, tp.bar_show_stats_numbers, |st, v| st.dock_top_pill.bar_show_stats_numbers = v)));
    }
    if matches_q("easybar weather temperature chip") {
        out.push(card(p, L::Sun, "EasyBar: Weather Chip", Some("Show inline weather icon & temperature on EasyBar."), sw("sa-srch-bar-weather", p, tp.bar_show_weather, |st, v| st.dock_top_pill.bar_show_weather = v)));
    }
    if matches_q("easybar privacy mic camera indicator") {
        out.push(card(p, L::Mic, "EasyBar: Mic & Camera Privacy Indicator", Some("Show indicator when an app accesses mic or camera."), sw("sa-srch-bar-privacy", p, tp.bar_show_privacy, |st, v| st.dock_top_pill.bar_show_privacy = v)));
    }
    if matches_q("easybar awake countdown timer coffee") {
        out.push(card(p, L::Coffee, "EasyBar: Keep-Awake Timer Readout", Some("Show remaining minutes beside Coffee icon when timed EasyAwake is active."), sw("sa-srch-bar-awake", p, tp.bar_show_awake_timer, |st, v| st.dock_top_pill.bar_show_awake_timer = v)));
    }
    if matches_q("easybar quick snip screenshot button") {
        out.push(card(p, L::Scissors, "EasyBar: Quick Screen Snip Button", Some("Add 1-click Screen Snip trigger to EasyBar."), sw("sa-srch-bar-snip", p, tp.bar_show_quick_snip, |st, v| st.dock_top_pill.bar_show_quick_snip = v)));
    }
    if matches_q("easybar quick dark light theme toggle") {
        out.push(card(p, L::Moon, "EasyBar: Quick Dark/Light Toggle", Some("Add 1-click Windows Dark/Light mode button to EasyBar."), sw("sa-srch-bar-dark", p, tp.bar_show_quick_dark, |st, v| st.dock_top_pill.bar_show_quick_dark = v)));
    }
    if matches_q("easybar battery power mode cycler balanced performance") {
        out.push(card(p, L::Zap, "EasyBar: Power Mode Toggle (Balanced <-> Performance)", Some("1-click Balanced <-> Performance Power Mode button directly on EasyBar."), sw("sa-srch-bar-pwr", p, tp.bar_show_power_cycler, |st, v| st.dock_top_pill.bar_show_power_cycler = v)));
    }
    if matches_q("easybar clock details uptime week") {
        out.push(card(p, L::Clock, "EasyBar: Clock Uptime & Week Tooltip", Some("Hover/middle-click EasyBar clock for uptime & week number."), sw("sa-srch-bar-clk", p, tp.bar_show_clock_details, |st, v| st.dock_top_pill.bar_show_clock_details = v)));
    }
    for (id, icon, title, desc, kw, get, set) in bar_core_items() {
        if matches_q(kw) {
            out.push(card(p, icon, &format!("EasyBar: {title}"), Some(desc), sw(id, p, get(&tp), set)));
        }
    }
    if matches_q("do not disturb dnd focus notifications mute") {
        out.push(card(p, L::BellOff, "Do Not Disturb (DND)", Some("Mute notification badges across EasyBar, Notifications, and Control Centre."), sw("sa-srch-dnd", p, s.dock_dnd, |st, v| st.dock_dnd = v)));
    }
    if matches_q("app mixer mute per app audio control centre") {
        out.push(card(p, L::VolumeX, "Per-App Mute in Control Centre Mixer", Some("Show 1-click mute toggle beside each app in Control Centre App Mixer."), sw("sa-srch-mixer-mute", p, s.dock_mixer_mute, |st, v| st.dock_mixer_mute = v)));
    }
    if matches_q("easystats gpu fan multi drive end task network speed") {
        out.push(card(p, L::Fan, "EasyStats: GPU Fan %", Some("Show NVIDIA GPU fan percentage in EasyStats Sensors tab."), sw("sa-srch-gpu-fan", p, s.dock_sysmon_gpu_fan, |st, v| st.dock_sysmon_gpu_fan = v)));
        out.push(card(p, L::HardDrive, "EasyStats: Show All Drives", Some("Show all fixed drives instead of C:\\ only in EasyStats."), sw("sa-srch-all-drives", p, s.dock_sysmon_all_drives, |st, v| st.dock_sysmon_all_drives = v)));
        out.push(card(p, L::X, "EasyStats: End Task on Process Rows", Some("Show End Task button on top CPU/Memory processes."), sw("sa-srch-end-task", p, s.dock_sysmon_end_task, |st, v| st.dock_sysmon_end_task = v)));
        out.push(card(p, L::Wifi, "EasyStats: Live Network Speed", Some("Display real-time Rx/Tx throughput in EasyStats & Control Centre."), sw("sa-srch-net-spd", p, s.dock_sysmon_net_speed, |st, v| st.dock_sysmon_net_speed = v)));
    }
    if matches_q("mac widgets desktop notification center clock calendar batteries world clock screen time weather") {
        let items: [(MacWidgetId, &'static str, fn(&mut Settings, bool)); 6] = [
            (MacWidgetId::DigitalClock, "sa-srch-mw-clk", |st, v| st.dock_widgets.set_desktop(MacWidgetId::DigitalClock, v)),
            (MacWidgetId::MonthCalendar, "sa-srch-mw-cal", |st, v| st.dock_widgets.set_desktop(MacWidgetId::MonthCalendar, v)),
            (MacWidgetId::Batteries, "sa-srch-mw-bat", |st, v| st.dock_widgets.set_desktop(MacWidgetId::Batteries, v)),
            (MacWidgetId::WorldClock, "sa-srch-mw-wld", |st, v| st.dock_widgets.set_desktop(MacWidgetId::WorldClock, v)),
            (MacWidgetId::ScreenTime, "sa-srch-mw-sct", |st, v| st.dock_widgets.set_desktop(MacWidgetId::ScreenTime, v)),
            (MacWidgetId::Weather, "sa-srch-mw-wx", |st, v| st.dock_widgets.set_desktop(MacWidgetId::Weather, v)),
        ];
        for (id, sid, set_fn) in items {
            out.push(card(p, L::LayoutGrid, &format!("Mac Widget: {} (Desktop)", id.title()), Some(id.subtitle()), sw(sid, p, s.dock_widgets.on_desktop(id), set_fn)));
        }
    }
    if matches_q("opacity translucent acrylic transparency") {
        let op_pos = (((s.translucent_opacity.clamp(0.15, 0.85) * 100.0 - 15.0) / 5.0).round()) as u8;
        let op_pct = (s.translucent_opacity.clamp(0.15, 0.85) * 100.0).round() as u32;
        out.push(live_slider_row(
            p,
            15,
            L::Eye,
            "Translucent / Acrylic Opacity",
            "Surface tint opacity for Dock Translucent and Acrylic themes (15% to 85%).",
            format!("{op_pct}%"),
            op_pos,
            14,
            2,
            Rc::new(|cx| ((cx.global::<Settings>().translucent_opacity.clamp(0.15, 0.85) * 100.0 - 15.0) / 5.0).round() as u8),
            Rc::new(|pos, cx| settings::update_live(cx, |st| st.translucent_opacity = (f32::from(pos) * 5.0 + 15.0) / 100.0)),
            cx,
        ));
    }
    if matches_q("temperature unit celsius fahrenheit") {
        out.push(card(
            p,
            L::Thermometer,
            "Temperature Unit (°C / °F)",
            Some("Switch CPU/GPU sensors, battery temperature, and Heat Guard between Celsius and Fahrenheit."),
            dropdown("sa-srch-temp-unit", p, s.temp_unit_fahrenheit, vec![(false, "Celsius (°C)".into()), (true, "Fahrenheit (°F)".into())], |st, v| st.temp_unit_fahrenheit = v),
        ));
    }
    if matches_q("layout mode classic split edge panel top pill") {
        out.push(card(
            p,
            L::LayoutGrid,
            "Layout Mode",
            Some("Switch between Classic 3-island dock and Edge Panel + EasyBar/Top Pill."),
            dropdown("sa-srch-layout-mode", p, s.dock_layout_mode, vec![(DockLayoutMode::EdgeAndTopPill, "Edge Panel + Top Pill".into()), (DockLayoutMode::Classic, "Classic Dock".into())], |st, v| st.dock_layout_mode = v),
        ));
    }
    if matches_q("edge handle visible invisible hide strip trigger") {
        out.push(card(p, L::EyeOff, "Show Edge Panel Handle", Some("Turn off to make collapsed Edge Panel strip invisible until hovered."), sw("sa-srch-edge-vis", p, ep.handle_visible, |st, v| st.dock_edge_panel.handle_visible = v)));
    }
    if matches_q("edge handle width thickness 1px pixel size") {
        let hw = (ep.handle_width.round().clamp(1.0, 24.0) - 1.0) as u8;
        out.push(live_slider_row(
            p,
            10,
            L::SlidersHorizontal,
            "Edge Handle Width",
            "Thickness of the collapsed edge trigger strip (1 to 24 logical px, default 4 px).",
            format!("{} px", ep.handle_width.round() as u32),
            hw,
            23,
            3,
            Rc::new(|cx| (cx.global::<Settings>().dock_edge_panel.handle_width.round().clamp(1.0, 24.0) - 1.0) as u8),
            Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.handle_width = f32::from(pos) + 1.0)),
            cx,
        ));
    }
    if matches_q("snow seasonal winter theme decorations cap") {
        out.push(card(p, L::CloudSnow, "Seasonal Snow Theme", Some("Show or hide the winter snow cap decorations on dock islands."), sw("sa-srch-snow", p, s.seasonal_decor, |st, v| st.seasonal_decor = v)));
    }
    if matches_q("bypass conservation battery 80 limit charge vantage lenovo rapid") {
        let v1 = view.clone();
        let v2 = view;
        out.push(card(
            p,
            L::ShieldCheck,
            "Bypass / Conservation Mode (80% Limit)",
            Some("Limit battery charging to ~80% via Lenovo EnergyDrv without Lenovo Vantage."),
            switch("sa-srch-cons", p, cons.conservation_on, move |_, cx| {
                let target = !cons.conservation_on;
                let v = v1.clone();
                cx.spawn(async move |cx| {
                    let next = cx.background_executor().spawn(async move {
                        rf_win::dock::sysmon::set_conservation(target).unwrap_or_else(|_| rf_win::dock::sysmon::query_conservation())
                    }).await;
                    let _ = cx.update(|cx| {
                        let _ = v.update(cx, |me, cx| {
                            me.conservation = next;
                            cx.notify();
                        });
                    });
                }).detach();
            }),
        ));
        out.push(card(
            p,
            L::Zap,
            "Rapid Charge Mode",
            Some("Enable Lenovo Rapid Charge for faster charging when Conservation Mode is off."),
            switch("sa-srch-rapid", p, cons.rapid_charge_on, move |_, cx| {
                let target = !cons.rapid_charge_on;
                let v = v2.clone();
                cx.spawn(async move |cx| {
                    let next = cx.background_executor().spawn(async move {
                        rf_win::dock::sysmon::set_rapid_charge(target).unwrap_or_else(|_| rf_win::dock::sysmon::query_conservation())
                    }).await;
                    let _ = cx.update(|cx| {
                        let _ = v.update(cx, |me, cx| {
                            me.conservation = next;
                            cx.notify();
                        });
                    });
                }).detach();
            }),
        ));
    }
    if matches_q("awake easyawake sleep display screen") {
        let awake = rf_win::sysstatus::toggles::is_awake();
        out.push(card(p, L::Coffee, "EasyAwake (Keep Screen Awake)", Some("Prevent Windows display timeout and system sleep."), switch("sa-srch-awake", p, awake, move |_, cx| {
            rf_win::sysstatus::toggles::set_awake(!awake);
            cx.refresh_windows();
        })));
    }
    if matches_q("startup windows sign in boot auto start logon delay") {
        out.push(card(p, L::Play, "Start EasyShell at Windows Startup (Zero-Delay Logon)", Some("Launches immediately on sign-in via instant Task Scheduler logon trigger."), switch("sa-srch-startup", p, run_at_startup, on_startup_toggle)));
    }
    if matches_q("enable easyshell dock toggle on off start stop") {
        out.push(card(p, L::Power, "Enable EasyShell", Some("Start or stop the EasyShell dock process."), sw("sa-srch-dock-en", p, s.dock_enabled, |st, v| st.dock_enabled = v)));
    }
    if matches_q("hide windows taskbar") {
        out.push(card(p, L::EyeOff, "Hide Windows Taskbar", Some("Hide the built-in Windows taskbar while EasyShell is running."), sw("sa-srch-hide-tb", p, s.shell_hide_taskbar, |st, v| st.shell_hide_taskbar = v)));
    }
    if matches_q("restore windows taskbar fix recovery emergency") {
        out.push(card(
            p,
            L::RotateCcw,
            "Restore Windows Taskbar",
            Some("Immediately show the Windows taskbar, restore work areas, and reset auto-hide."),
            button("sa-srch-restore-tb", p, "Restore Now", |_, _| crate::shell::taskbar_hide::emergency_restore_now()),
        ));
    }
    if matches_q("hover previews window thumbnails apps") {
        out.push(card(p, L::AppWindow, "Hover Previews", Some("Show live window thumbnails when hovering apps."), sw("sa-srch-previews", p, s.dock_hover_previews, |st, v| st.dock_hover_previews = v)));
    }
    if matches_q("magnify magnification hover zoom icon") {
        out.push(card(
            p,
            L::Maximize,
            "Icon Magnification",
            Some("Control hover magnification on Dock and Edge Panel icons."),
            dropdown("sa-srch-magnify", p, s.dock_magnify, vec![(DockMagnify::Full, "Full (1.55x)".into()), (DockMagnify::Subtle, "Subtle (1.25x)".into()), (DockMagnify::Off, "Off".into())], |st, v| st.dock_magnify = v),
        ));
    }
    out
}

pub struct SettingsAppView {
    category: Category,
    scroll: ScrollHandle,
    search_input: Entity<InputState>,
    search_query: String,
    _subs: Vec<Subscription>,
    run_at_startup: bool,
    conservation: rf_win::dock::sysmon::ConservationState,
}

impl SettingsAppView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::look::window::apply_app_icon(window);
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings..."));
        let sub = cx.subscribe_in(&search_input, window, |this: &mut Self, state, ev: &InputEvent, _, cx| {
            if let InputEvent::Change = ev {
                this.search_query = state.read(cx).value().to_string();
                cx.notify();
            }
        });
        cx.spawn(async move |this, cx| {
            let cons = cx.background_executor().spawn(async { rf_win::dock::sysmon::query_conservation() }).await;
            let _ = this.update(cx, |me, cx| {
                me.conservation = cons;
                cx.notify();
            });
        })
        .detach();
        Self {
            category: Category::Layout,
            scroll: ScrollHandle::new(),
            search_input,
            search_query: String::new(),
            _subs: vec![sub],
            run_at_startup: rf_win::startup::autostart::is_enabled(),
            conservation: rf_win::dock::sysmon::ConservationState::default(),
        }
    }
}

pub fn open_window(cx: &mut App) {
    if let Some(handle) = cx.windows().into_iter().find_map(|h| h.downcast::<SettingsAppView>()) {
        let _ = handle.update(cx, |_, window, _| {
            let hwnd = crate::look::window::hwnd_of(window);
            if hwnd != 0 {
                rf_win::window::bring_to_front(hwnd);
            }
            window.activate_window();
        });
        return;
    }
    let bounds = Bounds::centered(None, size(px(1060.), px(760.)), cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("EasyShell Hub".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        window_min_size: Some(size(px(760.), px(540.))),
        window_background: theme::main_window_material(WindowBackgroundAppearance::Blurred),
        ..Default::default()
    };
    let _ = cx.open_window(opts, |window, cx| cx.new(|cx| SettingsAppView::new(window, cx)));
}

pub fn run_settings_app() {
    crate::background::DOCK_PROCESS.store(false, Ordering::Relaxed);
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).try_init();
    rf_win::window::set_app_id("com.easydock.app");

    let (guard, mut rx) = match rf_win::single_instance::acquire_app(SETTINGS_APP, "focus") {
        rf_win::single_instance::Role::Forwarded => return,
        rf_win::single_instance::Role::Primary(guard) => {
            let (tx, rx) = futures::channel::mpsc::unbounded::<String>();
            rf_win::single_instance::serve_app(SETTINGS_APP, move |m| {
                let _ = tx.unbounded_send(m);
            });
            (guard, rx)
        }
    };

    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        let _keep_guard = &guard;
        rf_win::shell::mark_ui_thread();
        gpui_kit::init(cx);

        cx.set_global(Settings::load());
        settings::apply_component_theme(cx);
        theme::follow_system_accent(cx);

        open_window(cx);

        cx.spawn(async move |cx| {
            while let Some(msg) = rx.next().await {
                if msg.trim() == "focus" {
                    let _ = cx.update(open_window);
                }
            }
        })
        .detach();

        cx.set_quit_mode(gpui_kit::QuitMode::LastWindowClosed);
    });
}

fn build_category(
    cat: Category,
    p: &Palette,
    s: &Settings,
    run_at_startup: bool,
    on_startup_toggle: impl Fn(&mut Window, &mut App) + 'static,
    cons: rf_win::dock::sysmon::ConservationState,
    view: WeakEntity<SettingsAppView>,
    cx: &mut App,
) -> Vec<AnyElement> {
    match cat {
        Category::Layout => {
            let ep = s.dock_edge_panel;
            let hw = (ep.handle_width.round().clamp(1.0, 24.0) - 1.0) as u8;
            let hh = (((ep.handle_height.round().clamp(60.0, 900.0) - 60.0) / 20.0).round()) as u8;
            let hy = (((ep.handle_offset_y.round().clamp(10.0, 90.0) - 10.0) / 5.0).round()) as u8;
            let h_open = (ep.hover_open_ms.min(300) / 20) as u8;
            let h_close = ((ep.hover_close_ms.clamp(100, 800) - 100) / 50) as u8;
            let mut out = vec![
                section(p, "WORKSPACE MODE"),
                layout_mode_cards(p, s),
                surface_preset_row("sa-layout-surface", p, s),
                section(p, "SCREEN EDGE PLACEMENT"),
            ];
            out.extend(bento_pairs(vec![
                card(
                    p,
                    L::PanelBottom,
                    "Classic Dock Edge",
                    Some("Used when Layout Mode is set to Classic 3-Island Dock."),
                    dropdown("sa-classic-pos", p, s.dock_position, vec![(DockPosition::Bottom, "Bottom".into()), (DockPosition::Right, "Right".into())], |st, v| st.dock_position = v),
                ),
                card(
                    p,
                    L::PanelRight,
                    "Edge Panel Side",
                    Some("Left or Right screen edge for the Apps Edge Panel handle."),
                    dropdown("sa-edge-side", p, ep.side, vec![(EdgePanelSide::Left, "Left Edge".into()), (EdgePanelSide::Right, "Right Edge".into())], |st, v| st.dock_edge_panel.side = v),
                ),
            ]));
            out.push(section(p, "EDGE PANEL HANDLE & TRIGGER GEOMETRY"));
            out.push(card(
                p,
                L::EyeOff,
                "Show Edge Panel Handle",
                Some("Visible by default. Turn off for a completely invisible trigger edge that still opens smoothly on hover."),
                sw("sa-edge-handle-visible", p, ep.handle_visible, |st, v| st.dock_edge_panel.handle_visible = v),
            ));
            out.push(live_slider_row(
                p,
                10,
                L::SlidersHorizontal,
                "Edge Handle Width",
                "Collapsed trigger strip thickness (1 to 24 logical px, default 4 px).",
                format!("{} px", ep.handle_width.round() as u32),
                hw,
                23,
                3,
                Rc::new(|cx| (cx.global::<Settings>().dock_edge_panel.handle_width.round().clamp(1.0, 24.0) - 1.0) as u8),
                Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.handle_width = f32::from(pos) + 1.0)),
                cx,
            ));
            out.push(live_slider_row(
                p,
                11,
                L::SlidersHorizontal,
                "Edge Handle Height",
                "Vertical span of the edge trigger strip (60 to 900 logical px).",
                format!("{} px", ep.handle_height.round() as u32),
                hh,
                42,
                5,
                Rc::new(|cx| ((cx.global::<Settings>().dock_edge_panel.handle_height.round().clamp(60.0, 900.0) - 60.0) / 20.0).round() as u8),
                Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.handle_height = f32::from(pos) * 20.0 + 60.0)),
                cx,
            ));
            out.push(live_slider_row(
                p,
                12,
                L::SlidersHorizontal,
                "Edge Vertical Position",
                "Anchor position along the screen edge from top (10%) to bottom (90%).",
                format!("{}%", ep.handle_offset_y.round() as u32),
                hy,
                16,
                2,
                Rc::new(|cx| ((cx.global::<Settings>().dock_edge_panel.handle_offset_y.round().clamp(10.0, 90.0) - 10.0) / 5.0).round() as u8),
                Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.handle_offset_y = f32::from(pos) * 5.0 + 10.0)),
                cx,
            ));
            out.push(live_slider_row(
                p,
                13,
                L::Clock,
                "Hover Open Delay",
                "Delay before resting at the edge expands the Apps dock.",
                format!("{} ms", ep.hover_open_ms),
                h_open,
                15,
                3,
                Rc::new(|cx| (cx.global::<Settings>().dock_edge_panel.hover_open_ms.min(300) / 20) as u8),
                Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.hover_open_ms = u32::from(pos) * 20)),
                cx,
            ));
            out.push(live_slider_row(
                p,
                14,
                L::Clock,
                "Hover Close Delay",
                "Grace delay before collapsing back to the handle after cursor leaves.",
                format!("{} ms", ep.hover_close_ms),
                h_close,
                14,
                2,
                Rc::new(|cx| ((cx.global::<Settings>().dock_edge_panel.hover_close_ms.clamp(100, 800) - 100) / 50) as u8),
                Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.hover_close_ms = u32::from(pos) * 50 + 100)),
                cx,
            ));
            out
        }
        Category::Appearance => {
            let op_pos = (((s.translucent_opacity.clamp(0.15, 0.85) * 100.0 - 15.0) / 5.0).round()) as u8;
            let op_pct = (s.translucent_opacity.clamp(0.15, 0.85) * 100.0).round() as u32;
            let radius_opts: Vec<(u8, String)> = [0, 8, 12, 16, 20, 24, 28, 32].into_iter().map(|r| (r, format!("{r} px"))).collect();
            let dock_swatches: Vec<(ThemePref, Option<ThemePref>)> = theme_options().into_iter().map(|(t, _)| (t, Some(t))).collect();
            let mut out = vec![
                section(p, "MATERIAL & SHELL PRESETS"),
                surface_preset_row("sa-app-surface", p, s),
                section(p, "DOCK, EDGE PANEL & TOP PILL THEME"),
                theme_swatch_grid("sa-dock-sw", p, s.dock_theme, dock_swatches, |st, v| {
                    st.dock_theme = v;
                    st.dock_opaque = matches!(v, ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark);
                }),
                section(p, "EASYSHELL HUB WINDOW THEME"),
                card(
                    p,
                    L::Palette,
                    "Hub Window Theme",
                    Some("Style the EasyShell Hub cockpit window independently of your Dock and EasyBar."),
                    dropdown("sa-hub-theme", p, s.theme, theme_options(), |st, v| {
                        st.theme = v;
                        st.backdrop = match v {
                            ThemePref::Translucent | ThemePref::Acrylic => BackdropPref::Acrylic,
                            ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark => BackdropPref::Solid,
                            ThemePref::System | ThemePref::Light | ThemePref::Dark => BackdropPref::Glass,
                        };
                    }),
                ),
                live_slider_row(
                    p,
                    15,
                    L::Eye,
                    "Translucent / Acrylic Opacity",
                    "Surface tint opacity for Translucent and Acrylic glass across Dock and Hub (15% to 85%).",
                    format!("{op_pct}%"),
                    op_pos,
                    14,
                    2,
                    Rc::new(|cx| ((cx.global::<Settings>().translucent_opacity.clamp(0.15, 0.85) * 100.0 - 15.0) / 5.0).round() as u8),
                    Rc::new(|pos, cx| settings::update_live(cx, |st| st.translucent_opacity = (f32::from(pos) * 5.0 + 15.0) / 100.0)),
                    cx,
                ),
                section(p, "SCALE, GLASS & SEASONAL FX"),
                card(
                    p,
                    L::Maximize2,
                    "Dock Size",
                    Some("Scale icons, pills, and spacing from 50% to 150%."),
                    crate::dock::size_slider::control(p, s, cx),
                ),
            ];
            out.extend(bento_pairs(vec![
                card(p, L::Square, "Corner Roundness", Some("Corner radius of dock islands & Edge Panel."), dropdown("sa-radius", p, s.dock_corner_radius, radius_opts, |st, v| st.dock_corner_radius = v)),
                card(
                    p,
                    L::SlidersHorizontal,
                    "Icon Magnification",
                    Some("How much icons expand on pointer hover."),
                    dropdown("sa-magnify", p, s.dock_magnify, vec![(DockMagnify::Off, "Off".into()), (DockMagnify::Subtle, "Subtle (1.25x)".into()), (DockMagnify::Full, "Full (1.55x)".into())], |st, v| st.dock_magnify = v),
                ),
            ]));
            out.extend(bento_pairs(vec![
                bento_sw("sa-seasonal-snow", p, L::CloudSnow, "Seasonal Snow Theme", "Display winter snow decorations across dock islands.", s.seasonal_decor, |st, v| st.seasonal_decor = v),
                bento_sw("sa-adaptive-tone", p, L::Sun, "Adaptive Backdrop Tone", "Adjust glass text contrast automatically to match content behind.", s.dock_adaptive_tone, |st, v| st.dock_adaptive_tone = v),
                bento_sw("sa-opaque", p, L::Layers, "Solid Background", "Disable live glass blur and paint a crisp opaque surface instead.", s.dock_opaque, |st, v| st.dock_opaque = v),
            ]));
            out
        }
        Category::EdgePanel => {
            let mut out = vec![
                section(p, "APPS & MULTI-MONITOR RULES"),
                card(
                    p,
                    L::Monitor,
                    "Running Apps Across Monitors",
                    Some("Choose which displays show running application icons."),
                    dropdown(
                        "sa-apps-where",
                        p,
                        s.dock_apps_where,
                        vec![
                            (DockAppsWhere::All, "All Docks".into()),
                            (DockAppsWhere::Window, "Window's Monitor".into()),
                            (DockAppsWhere::Main, "Main Monitor Shows All".into()),
                        ],
                        |st, v| st.dock_apps_where = v,
                    ),
                ),
                section(p, "PANEL BEHAVIOR & SHORTCUTS"),
            ];
            out.extend(bento_pairs(vec![
                bento_sw("sa-labels", p, L::Tag, "Show App Labels", "Display application titles next to or under icons.", s.dock_labels, |st, v| st.dock_labels = v),
                bento_sw("sa-previews", p, L::Eye, "Hover Window Previews", "Show live thumbnails when resting cursor over a running app.", s.dock_hover_previews, |st, v| st.dock_hover_previews = v),
                bento_sw("sa-app-menu", p, L::Menu, "App Right-Click Menu", "Open EasyShell's jump-list & snap actions on right-click.", s.dock_app_menu, |st, v| st.dock_app_menu = v),
                bento_sw("sa-hide-places", p, L::FolderOpen, "Hide Places Folders", "Remove desktop, documents, and picture shortcuts.", s.dock_hide_places, |st, v| st.dock_hide_places = v),
                bento_sw("sa-hide-bin", p, L::Trash, "Hide Recycle Bin", "Remove the Recycle Bin shortcut from the Apps dock.", s.dock_hide_recycle_bin, |st, v| st.dock_hide_recycle_bin = v),
                bento_sw("sa-hide-dl", p, L::Download, "Hide Downloads", "Remove the Downloads stack shortcut from the dock.", s.dock_hide_downloads, |st, v| st.dock_hide_downloads = v),
                bento_sw("sa-run-div", p, L::Minus, "Running Apps Divider", "Draw a separator between pinned icons and running apps.", s.dock_running_divider, |st, v| st.dock_running_divider = v),
                bento_sw("sa-lock-icons", p, L::Lock, "Lock App Order", "Prevent dragging pinned or running icons to reorder them.", s.dock_lock_icons, |st, v| st.dock_lock_icons = v),
            ]));
            out
        }
        Category::TopPill => {
            let tp = s.dock_top_pill;
            let iw = (((tp.idle_width.round().clamp(100.0, 300.0) - 100.0) / 10.0).round()) as u8;
            let ih = (((tp.idle_height.round().clamp(24.0, 48.0) - 24.0) / 2.0).round()) as u8;
            let esw = (((tp.edge_strip_width.round().clamp(48.0, 200.0) - 48.0) / 8.0).round()) as u8;
            let esh = (tp.edge_strip_height.round().clamp(4.0, 20.0) - 4.0) as u8;
            let bar_op = tp.bar_opacity.unwrap_or(s.translucent_opacity).clamp(0.15, 0.85);
            let bar_op_pos = (((bar_op * 100.0 - 15.0) / 5.0).round()) as u8;
            let bar_op_pct = (bar_op * 100.0).round() as u32;
            let mut bar_swatches: Vec<(Option<ThemePref>, Option<ThemePref>)> = vec![(None, None)];
            for (t, _) in theme_options() {
                bar_swatches.push((Some(t), Some(t)));
            }

            let mut out = vec![
                section(p, "EASYBAR MODE & FULL THEME PARITY"),
                card(
                    p,
                    L::Monitor,
                    "EasyBar (Edge-to-Edge Top Bar)",
                    Some("Replace the floating Top Pill with a full-width edge-to-edge bar reserving top screen space via Windows AppBar."),
                    sw("sa-macos-menubar", p, tp.menu_bar_mode, |st, v| st.dock_top_pill.menu_bar_mode = v),
                ),
                theme_swatch_grid("sa-bar-sw", p, tp.menu_bar_theme, bar_swatches, |st, v| st.dock_top_pill.menu_bar_theme = v),
                card(
                    p,
                    L::Layers,
                    "EasyBar Surface Style (Glass vs. Solid)",
                    Some("Use Live Liquid Glass, Frosted Translucent/Acrylic Glass, or a Solid surface on EasyBar independently of Dock."),
                    dropdown(
                        "sa-easybar-surface",
                        p,
                        tp.bar_opaque,
                        vec![
                            (None, "Automatic / Follow Shell".into()),
                            (Some(false), "Live Liquid Glass".into()),
                            (Some(true), "Solid Surface".into()),
                        ],
                        |st, v| st.dock_top_pill.bar_opaque = v,
                    ),
                ),
                card(
                    p,
                    L::Sun,
                    "EasyBar Adaptive Backdrop Tone",
                    Some("Adapt EasyBar text contrast behind glass to bright/dark windows beneath it."),
                    dropdown(
                        "sa-easybar-adaptive",
                        p,
                        tp.bar_adaptive_tone,
                        vec![
                            (None, "Follow Shell Setting".into()),
                            (Some(true), "Always Adaptive".into()),
                            (Some(false), "Match Windows / Theme".into()),
                        ],
                        |st, v| st.dock_top_pill.bar_adaptive_tone = v,
                    ),
                ),
                live_slider_row(
                    p,
                    24,
                    L::Eye,
                    if tp.bar_opacity.is_some() { "EasyBar Opacity (Custom)" } else { "EasyBar Opacity (Following Shell)" },
                    "Adjust Translucent/Acrylic EasyBar opacity independently from the Dock (15% to 85%).",
                    format!("{bar_op_pct}%"),
                    bar_op_pos,
                    14,
                    2,
                    Rc::new(|cx| {
                        let st = cx.global::<Settings>();
                        let op = st.dock_top_pill.bar_opacity.unwrap_or(st.translucent_opacity).clamp(0.15, 0.85);
                        ((op * 100.0 - 15.0) / 5.0).round() as u8
                    }),
                    Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_top_pill.bar_opacity = Some((f32::from(pos) * 5.0 + 15.0) / 100.0))),
                    cx,
                ),
            ];
            if tp.bar_opacity.is_some() {
                out.push(card(
                    p,
                    L::RotateCcw,
                    "Reset EasyBar Opacity to Follow Shell",
                    Some("Link EasyBar translucency directly back to Appearance -> Translucent Opacity."),
                    button("sa-bar-op-reset", p, "Follow Shell Opacity", |_, cx| settings::update(cx, |st| st.dock_top_pill.bar_opacity = None)),
                ));
            }
            out.push(section(p, "TOP-CENTER IDLE PILL"));
            out.push(card(
                p,
                L::LayoutGrid,
                "Top Pill Idle Mode",
                Some("Adaptive displays a medium Clock Pill on desktop and slims to an Edge Strip beside maximized windows."),
                dropdown(
                    "sa-top-pill-style",
                    p,
                    tp.idle_style,
                    vec![
                        (TopPillIdleStyle::Adaptive, "Auto (Desktop Clock / Maximized Edge Strip)".into()),
                        (TopPillIdleStyle::ClockPill, "Clock Pill (Medium)".into()),
                        (TopPillIdleStyle::EdgeStrip, "Edge Strip Style (Slim)".into()),
                    ],
                    |st, v| st.dock_top_pill.idle_style = v,
                ),
            ));
            out.push(live_slider_row(p, 16, L::SlidersHorizontal, "Idle Pill Width", "Compact width of the top-center pill before hovering.", format!("{} px", tp.idle_width.round() as u32), iw, 20, 4, Rc::new(|cx| ((cx.global::<Settings>().dock_top_pill.idle_width.round().clamp(100.0, 300.0) - 100.0) / 10.0).round() as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_top_pill.idle_width = f32::from(pos) * 10.0 + 100.0)), cx));
            out.push(live_slider_row(p, 17, L::SlidersHorizontal, "Idle Pill Height", "Compact height of the top-center pill before hovering.", format!("{} px", tp.idle_height.round() as u32), ih, 12, 2, Rc::new(|cx| ((cx.global::<Settings>().dock_top_pill.idle_height.round().clamp(24.0, 48.0) - 24.0) / 2.0).round() as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_top_pill.idle_height = f32::from(pos) * 2.0 + 24.0)), cx));
            out.push(live_slider_row(p, 22, L::SlidersHorizontal, "Compact Edge Strip Width", "Width of the slim strip above maximized windows.", format!("{} px", tp.edge_strip_width.round() as u32), esw, 19, 4, Rc::new(|cx| ((cx.global::<Settings>().dock_top_pill.edge_strip_width.round().clamp(48.0, 200.0) - 48.0) / 8.0).round() as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_top_pill.edge_strip_width = f32::from(pos) * 8.0 + 48.0)), cx));
            out.push(live_slider_row(p, 23, L::SlidersHorizontal, "Compact Edge Strip Height", "Thickness of the slim strip above maximized windows.", format!("{} px", tp.edge_strip_height.round() as u32), esh, 16, 2, Rc::new(|cx| (cx.global::<Settings>().dock_top_pill.edge_strip_height.round().clamp(4.0, 20.0) - 4.0) as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_top_pill.edge_strip_height = f32::from(pos) + 4.0)), cx));
            out.extend(bento_pairs(vec![
                bento_sw("sa-idle-clock", p, L::Clock, "Idle Pill Clock", "Display time inside unhovered top pill.", tp.show_clock_in_idle, |st, v| st.dock_top_pill.show_clock_in_idle = v),
                bento_sw("sa-idle-dot", p, L::Bell, "Idle Notification Dot", "Show accent badge when alerts arrive.", tp.show_notif_dot_in_idle, |st, v| st.dock_top_pill.show_notif_dot_in_idle = v),
                bento_sw("sa-idle-sysmon", p, L::Gauge, "EasyStats in Idle Pill", "Keep quick EasyStats trigger visible.", tp.show_sysmon_in_idle, |st, v| st.dock_top_pill.show_sysmon_in_idle = v),
            ]));
            out.push(section(p, "EASYBAR SMART MODULES"));
            out.extend(bento_pairs(vec![
                bento_sw("sa-bar-app", p, L::AppWindow, "Active App & Window Menu", "Show focused app title & quick window actions.", tp.bar_show_app_name, |st, v| st.dock_top_pill.bar_show_app_name = v),
                bento_sw("sa-bar-media", p, L::Music, "Centered Now Playing Pill", "Track pill with progress hairline, source switcher & rich popup.", tp.bar_show_media, |st, v| st.dock_top_pill.bar_show_media = v),
                bento_sw("sa-bar-stats-num", p, L::Activity, "Live Telemetry Readouts", "Display CPU %, RAM %, temp & wattage next to icons.", tp.bar_show_stats_numbers, |st, v| st.dock_top_pill.bar_show_stats_numbers = v),
                bento_sw("sa-bar-weather", p, L::Sun, "Inline Weather Chip", "Display local weather temperature on EasyBar.", tp.bar_show_weather, |st, v| st.dock_top_pill.bar_show_weather = v),
                bento_sw("sa-bar-privacy", p, L::Mic, "Mic & Camera Indicator", "Alert dot when any app captures audio or video.", tp.bar_show_privacy, |st, v| st.dock_top_pill.bar_show_privacy = v),
                bento_sw("sa-bar-awake", p, L::Coffee, "Keep-Awake Timer", "Show remaining EasyAwake timer next to Coffee icon.", tp.bar_show_awake_timer, |st, v| st.dock_top_pill.bar_show_awake_timer = v),
                bento_sw("sa-bar-snip", p, L::Scissors, "Quick Screen Snip", "1-click Screen Snip capture trigger on EasyBar.", tp.bar_show_quick_snip, |st, v| st.dock_top_pill.bar_show_quick_snip = v),
                bento_sw("sa-bar-dark", p, L::Moon, "Quick Dark/Light Toggle", "1-click Windows system appearance switcher.", tp.bar_show_quick_dark, |st, v| st.dock_top_pill.bar_show_quick_dark = v),
                bento_sw("sa-bar-pwr-cyc", p, L::Zap, "Power Mode Toggle", "1-click Balanced <-> Performance button directly on EasyBar.", tp.bar_show_power_cycler, |st, v| st.dock_top_pill.bar_show_power_cycler = v),
                bento_sw("sa-bar-clk-det", p, L::Clock, "Clock Uptime & Week", "Hover/middle-click clock for uptime & ISO week.", tp.bar_show_clock_details, |st, v| st.dock_top_pill.bar_show_clock_details = v),
            ]));
            out.push(section(p, "BUILT-IN BAR ICONS & SHELL FLYOUTS"));
            let core_cards: Vec<AnyElement> = bar_core_items()
                .into_iter()
                .map(|it| bento_sw(it.0, p, it.1, it.2, it.3, (it.5)(&tp), it.6))
                .collect();
            out.extend(bento_pairs(core_cards));
            out.push(card(
                p,
                L::Search,
                "Search Bar Mode",
                Some("Show full Search Field, Icon Only, or Hidden on dock left island."),
                dropdown("sa-search-mode", p, s.dock_search, vec![(DockSearch::Field, "Search Field".into()), (DockSearch::Icon, "Icon Only".into()), (DockSearch::Hidden, "Hidden".into())], |st, v| st.dock_search = v),
            ));
            out.extend(bento_pairs(vec![
                bento_sw("sa-own-start", p, L::LayoutGrid, "EasyShell Start Menu", "Use EasyShell Start & Search flyout instead of Windows Start.", s.dock_own_start, |st, v| st.dock_own_start = v),
                bento_sw("sa-own-cc", p, L::SlidersHorizontal, "Control Centre Flyout", "Use EasyShell Wi-Fi, Volume & Brightness flyout.", s.dock_own_control_centre, |st, v| st.dock_own_control_centre = v),
                bento_sw("sa-own-cal", p, L::Calendar, "EasyShell Calendar", "Open calendar & Focus Timer flyout from clock.", s.dock_own_calendar, |st, v| st.dock_own_calendar = v),
                bento_sw("sa-own-notif", p, L::Bell, "EasyShell Notifications", "Open notification center flyout from bell icon.", s.dock_own_notifications, |st, v| st.dock_own_notifications = v),
                bento_sw("sa-clock-sec", p, L::Clock, "Show Seconds on Clock", "Include seconds on the EasyBar/Tools clock readout.", s.dock_clock_seconds, |st, v| st.dock_clock_seconds = v),
                bento_sw("sa-batt-pct", p, L::BatteryCharging, "Battery Percentage", "Display numeric battery % alongside battery icon.", s.dock_battery_level, |st, v| st.dock_battery_level = v),
                bento_sw("sa-tray-compact", p, L::ChevronUp, "Compact System Tray", "Move background tray icons into overflow flyout.", s.dock_tray_compact, |st, v| st.dock_tray_compact = v),
                bento_sw("sa-tray-2row", p, L::Rows2, "Two-Row System Tray", "Stack tray icons across two compact rows.", s.dock_tray_two_rows, |st, v| st.dock_tray_two_rows = v),
            ]));
            out
        }
        Category::Widgets => {
            let wd = s.dock_widgets;
            let city_choice: &'static str = match s.dock_weather_city.trim() {
                "London" => "London",
                "New York" => "New York",
                "Tokyo" => "Tokyo",
                "Dubai" => "Dubai",
                "Lahore" => "Lahore",
                "Karachi" => "Karachi",
                "Islamabad" => "Islamabad",
                _ => "",
            };
            let mut out = vec![
                section(p, "MAC WIDGETS — PIN TO DESKTOP (DRAG ANYWHERE)"),
                card(p, L::Clock, "Clock (60 Perimeter Ticks)", Some("Circular squircle tick progress clock pinned to desktop."), sw("sa-mw-d-clk", p, wd.on_desktop(MacWidgetId::DigitalClock), |st, v| st.dock_widgets.set_desktop(MacWidgetId::DigitalClock, v))),
                card(p, L::Calendar, "Month Calendar", Some("Compact monthly calendar grid with illuminated today marker."), sw("sa-mw-d-cal", p, wd.on_desktop(MacWidgetId::MonthCalendar), |st, v| st.dock_widgets.set_desktop(MacWidgetId::MonthCalendar, v))),
                card(p, L::BatteryCharging, "Batteries (4 Circular Rings)", Some("PC + paired Bluetooth headset/mouse/keyboard battery rings."), sw("sa-mw-d-bat", p, wd.on_desktop(MacWidgetId::Batteries), |st, v| st.dock_widgets.set_desktop(MacWidgetId::Batteries, v))),
                card(p, L::Globe, "World Clock (4 Analog City Dials)", Some("Day/night circular watch dials for 4 international cities."), sw("sa-mw-d-wld", p, wd.on_desktop(MacWidgetId::WorldClock), |st, v| st.dock_widgets.set_desktop(MacWidgetId::WorldClock, v))),
                card(p, L::Activity, "Screen Time", Some("Today's foreground active hours, 24h hourly bars & top 4 apps."), sw("sa-mw-d-sct", p, wd.on_desktop(MacWidgetId::ScreenTime), |st, v| st.dock_widgets.set_desktop(MacWidgetId::ScreenTime, v))),
                card(p, L::CloudSun, "Weather Forecast Strip", Some("Current conditions, Hi/Lo & 6-hour forecast icons."), sw("sa-mw-d-wx", p, wd.on_desktop(MacWidgetId::Weather), |st, v| st.dock_widgets.set_desktop(MacWidgetId::Weather, v))),
                section(p, "NOTIFICATION CENTER WIDGET DRAWER"),
            ];
            let drawer_items: [(MacWidgetId, &'static str, fn(&mut Settings, bool)); 6] = [
                (MacWidgetId::DigitalClock, "sa-mw-nc-clk", |st, v| st.dock_widgets.set_drawer(MacWidgetId::DigitalClock, v)),
                (MacWidgetId::MonthCalendar, "sa-mw-nc-cal", |st, v| st.dock_widgets.set_drawer(MacWidgetId::MonthCalendar, v)),
                (MacWidgetId::Batteries, "sa-mw-nc-bat", |st, v| st.dock_widgets.set_drawer(MacWidgetId::Batteries, v)),
                (MacWidgetId::WorldClock, "sa-mw-nc-wld", |st, v| st.dock_widgets.set_drawer(MacWidgetId::WorldClock, v)),
                (MacWidgetId::ScreenTime, "sa-mw-nc-sct", |st, v| st.dock_widgets.set_drawer(MacWidgetId::ScreenTime, v)),
                (MacWidgetId::Weather, "sa-mw-nc-wx", |st, v| st.dock_widgets.set_drawer(MacWidgetId::Weather, v)),
            ];
            let drawer_cards: Vec<AnyElement> = drawer_items
                .into_iter()
                .map(|(id, did, set_fn)| bento_sw(did, p, L::Bell, id.title(), id.subtitle(), wd.in_drawer(id), set_fn))
                .collect();
            out.extend(bento_pairs(drawer_cards));
            out.push(section(p, "WORLD CLOCK CITIES & WEATHER SOURCE"));
            out.extend(bento_pairs(vec![
                card(p, L::Globe, "City 1", None, dropdown("sa-wc-0", p, wd.world_cities[0], world_city_options(), |st, v| st.dock_widgets.world_cities[0] = v)),
                card(p, L::Globe, "City 2", None, dropdown("sa-wc-1", p, wd.world_cities[1], world_city_options(), |st, v| st.dock_widgets.world_cities[1] = v)),
                card(p, L::Globe, "City 3", None, dropdown("sa-wc-2", p, wd.world_cities[2], world_city_options(), |st, v| st.dock_widgets.world_cities[2] = v)),
                card(p, L::Globe, "City 4", None, dropdown("sa-wc-3", p, wd.world_cities[3], world_city_options(), |st, v| st.dock_widgets.world_cities[3] = v)),
                bento_sw("sa-wd-loc", p, L::MapPin, "Use Windows Location", "Auto-detect local city for EasyBar & Weather widget.", s.dock_weather_location, |st, v| st.dock_weather_location = v),
                card(
                    p,
                    L::Globe,
                    "Weather City Preset",
                    Some("Override city manually when not using automatic location."),
                    dropdown("sa-wd-city", p, city_choice, vec![("", "Automatic (Windows Location)".into()), ("London", "London".into()), ("New York", "New York".into()), ("Tokyo", "Tokyo".into()), ("Dubai", "Dubai".into()), ("Lahore", "Lahore".into()), ("Karachi", "Karachi".into()), ("Islamabad", "Islamabad".into())], |st, v| st.dock_weather_city = v.to_string()),
                ),
            ]));
            out.push(card(
                p,
                L::RefreshCw,
                "Reset Desktop Widget Positions",
                Some("Restore all 6 Mac Widgets to their default starter positions."),
                button("sa-wd-reset", p, "Reset Positions", |_, cx| {
                    settings::update(cx, |st| st.dock_widgets.reset_positions());
                }),
            ));
            out
        }
        Category::PowerStats => {
            let awake = rf_win::sysstatus::toggles::is_awake();
            let tp = s.dock_top_pill;
            let cons_desc = if cons.supported {
                "Cap battery charging at ~80% via Lenovo EnergyDrv directly — no Lenovo Vantage required."
            } else if cons.access_denied {
                "Lenovo EnergyDrv found but requires elevated access."
            } else {
                "Lenovo EnergyDrv driver was not detected on this device."
            };
            let v_cons = view.clone();
            let v_rapid = view;
            let mut out = vec![
                section(p, "EASYBATTERY — HARDWARE POWER CONTROLS"),
            ];
            out.extend(bento_pairs(vec![
                bento_toggle("sa-conservation-mode", p, L::ShieldCheck, "Bypass / Conservation Mode (80%)", cons_desc, cons.conservation_on, move |_, cx| {
                    let target = !cons.conservation_on;
                    let v = v_cons.clone();
                    cx.spawn(async move |cx| {
                        let next = cx.background_executor().spawn(async move {
                            rf_win::dock::sysmon::set_conservation(target).unwrap_or_else(|_| rf_win::dock::sysmon::query_conservation())
                        }).await;
                        let _ = cx.update(|cx| {
                            let _ = v.update(cx, |me, cx| {
                                me.conservation = next;
                                cx.notify();
                            });
                        });
                    }).detach();
                }),
                bento_toggle("sa-rapid-charge", p, L::Zap, "Lenovo Rapid Charge", "Boost fast-charge current when Bypass/Conservation Mode is off.", cons.rapid_charge_on, move |_, cx| {
                    let target = !cons.rapid_charge_on;
                    let v = v_rapid.clone();
                    cx.spawn(async move |cx| {
                        let next = cx.background_executor().spawn(async move {
                            rf_win::dock::sysmon::set_rapid_charge(target).unwrap_or_else(|_| rf_win::dock::sysmon::query_conservation())
                        }).await;
                        let _ = cx.update(|cx| {
                            let _ = v.update(cx, |me, cx| {
                                me.conservation = next;
                                cx.notify();
                            });
                        });
                    }).detach();
                }),
            ]));
            out.push(section(p, "EASYAWAKE & THERMAL UNITS"));
            out.extend(bento_pairs(vec![
                bento_toggle("sa-easyawake", p, L::Coffee, "EasyAwake (Keep Screen Awake)", "Prevent Windows sleep & screen lock while enabled.", awake, move |_, cx| {
                    rf_win::sysstatus::toggles::set_awake(!awake);
                    cx.refresh_windows();
                }),
                card(
                    p,
                    L::Thermometer,
                    "Temperature Unit",
                    Some("Applies across EasyStats Sensors, EasyBattery, Heat Guard & Weather."),
                    dropdown("sa-temp-unit", p, s.temp_unit_fahrenheit, vec![(false, "Celsius (°C)".into()), (true, "Fahrenheit (°F)".into())], |st, v| st.temp_unit_fahrenheit = v),
                ),
            ]));
            out.push(section(p, "EASYSTATS MENUS, MIXER & SHELL MODULES"));
            out.extend(bento_pairs(vec![
                bento_sw("sa-idle-sysmon-power", p, L::Gauge, "EasyStats in Idle Pill", "Show EasyStats Menus trigger in unhovered Top Pill.", tp.show_sysmon_in_idle, |st, v| st.dock_top_pill.show_sysmon_in_idle = v),
                bento_sw("sa-dnd", p, L::BellOff, "Do Not Disturb (DND)", "Silence badge notifications on EasyBar and Control Centre.", s.dock_dnd, |st, v| st.dock_dnd = v),
                bento_sw("sa-mixer-mute", p, L::VolumeX, "Per-App Mixer Mute", "Show mute toggles per app in Control Centre App Mixer.", s.dock_mixer_mute, |st, v| st.dock_mixer_mute = v),
                bento_sw("sa-sysmon-fan", p, L::Fan, "GPU Fan % Readout", "Show NVIDIA GPU fan telemetry in EasyStats Sensors.", s.dock_sysmon_gpu_fan, |st, v| st.dock_sysmon_gpu_fan = v),
                bento_sw("sa-sysmon-drives", p, L::HardDrive, "Show All Fixed Drives", "Monitor all drives instead of C:\\ only in EasyStats.", s.dock_sysmon_all_drives, |st, v| st.dock_sysmon_all_drives = v),
                bento_sw("sa-sysmon-end", p, L::X, "Process End Task Button", "Allow terminating heavy CPU/RAM processes from EasyStats.", s.dock_sysmon_end_task, |st, v| st.dock_sysmon_end_task = v),
                bento_sw("sa-sysmon-net", p, L::Wifi, "Live Network Throughput", "Show Rx/Tx speeds in EasyStats and Control Centre.", s.dock_sysmon_net_speed, |st, v| st.dock_sysmon_net_speed = v),
                bento_sw("sa-media-scrub", p, L::Play, "Media Timeline Seeking", "Click progress timelines across EasyShell to seek.", s.dock_media_scrub, |st, v| st.dock_media_scrub = v),
                bento_sw("sa-win-snap", p, L::Maximize2, "Quick Window Snap Actions", "Add Left/Right Snap & Monitor Move to dock menus.", s.dock_win_snap_actions, |st, v| st.dock_win_snap_actions = v),
                bento_sw("sa-cal-timer", p, L::Timer, "Calendar Focus Timer", "Built-in Focus / Pomodoro timer in Calendar flyout.", s.dock_cal_timer, |st, v| st.dock_cal_timer = v),
                bento_sw("sa-scroll-vol", p, L::Volume2, "Scroll App Icon Volume", "Scroll mouse wheel over dock icons for app volume.", s.dock_scroll_volume, |st, v| st.dock_scroll_volume = v),
                bento_sw("sa-show-desk", p, L::Monitor, "Show Desktop Strip", "Show quick Show Desktop click zone at bar end.", s.dock_show_desktop, |st, v| st.dock_show_desktop = v),
                bento_sw("sa-start-rec", p, L::Sparkles, "Start Recommended Files", "Include recent documents in Start & Search flyout.", s.dock_start_recommended, |st, v| st.dock_start_recommended = v),
            ]));
            out
        }
        Category::System => {
            let mot = s.dock_motion;
            let exp_pos = ((mot.expand_ms.clamp(160, 600) - 160) / 20) as u8;
            let col_pos = ((mot.collapse_ms.clamp(140, 500) - 140) / 20) as u8;
            let bnc_pos = (mot.spring_bounce_pct.min(25) / 5) as u8;
            let hov_pos = ((mot.hover_ms.clamp(80, 360) - 80) / 20) as u8;
            let mut out = vec![
                section(p, "INSTANT SIGN-IN & SHELL LIFECYCLE"),
                card(
                    p,
                    L::Play,
                    "Start EasyShell at Windows Startup (Zero-Delay Logon)",
                    Some("Registers an instant PT0S LogonTrigger task — bypasses Windows Explorer's 60–115s Run startup delay and updates paths automatically."),
                    switch("sa-run-at-startup", p, run_at_startup, on_startup_toggle),
                ),
            ];
            out.extend(bento_pairs(vec![
                bento_sw("sa-dock-enabled", p, L::Power, "Enable EasyShell Overlay", "Start or stop the live EasyShell dock process.", s.dock_enabled, |st, v| {
                    st.dock_enabled = v;
                    if !v {
                        std::thread::spawn(|| {
                            std::thread::sleep(std::time::Duration::from_millis(1200));
                            crate::shell::taskbar_hide::emergency_restore_now();
                        });
                    }
                }),
                bento_sw("sa-hide-tb", p, L::EyeOff, "Hide Windows Taskbar", "Hide native Windows taskbar while EasyShell runs.", s.shell_hide_taskbar, |st, v| st.shell_hide_taskbar = v),
                bento_sw("sa-all-mons", p, L::Monitor, "Show on All Monitors", "Display EasyShell across every connected display.", s.dock_all_monitors, |st, v| st.dock_all_monitors = v),
                bento_sw("sa-autohide", p, L::ArrowDownToLine, "Auto-Hide (Classic Mode)", "Tuck classic dock automatically when idle.", s.dock_autohide, |st, v| st.dock_autohide = v),
                bento_sw("sa-reserve", p, L::Maximize, "Reserve Screen Space (Classic)", "Keep maximized windows clear of classic dock.", s.dock_reserve, |st, v| st.dock_reserve = v),
                card(
                    p,
                    L::Zap,
                    "Motion Mode",
                    Some("Control transition and hover animations globally."),
                    dropdown("sa-anim", p, s.animations, vec![(AnimPref::System, "System".into()), (AnimPref::On, "On".into()), (AnimPref::Off, "Off".into())], |st, v| st.animations = v),
                ),
            ]));
            out.push(card(
                p,
                L::RotateCcw,
                "Emergency Restore Windows Taskbar",
                Some("Immediately reveal the Windows taskbar, restore screen work areas, and clear Explorer auto-hide flags."),
                button("sa-restore-taskbar-btn", p, "Restore Now", |_, _| crate::shell::taskbar_hide::emergency_restore_now()),
            ));
            out.push(section(p, "APPLE HIG SPRING PHYSICS"));
            out.push(live_slider_row(p, 18, L::Zap, "Expand Spring Speed", "Spring response when opening Edge Panel or Top Pill (lower = snappier).", format!("{} ms", mot.expand_ms.clamp(160, 600)), exp_pos, 22, 5, Rc::new(|cx| ((cx.global::<Settings>().dock_motion.expand_ms.clamp(160, 600) - 160) / 20) as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_motion.expand_ms = u32::from(pos) * 20 + 160)), cx));
            out.push(live_slider_row(p, 19, L::Zap, "Collapse Spring Speed", "Critically damped closing spring for Edge Panel & Top Pill.", format!("{} ms", mot.collapse_ms.clamp(140, 500)), col_pos, 18, 5, Rc::new(|cx| ((cx.global::<Settings>().dock_motion.collapse_ms.clamp(140, 500) - 140) / 20) as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_motion.collapse_ms = u32::from(pos) * 20 + 140)), cx));
            out.push(live_slider_row(p, 20, L::Activity, "Spring Bounce", "0% = smooth critically damped motion; 10–25% = organic overshoot.", if mot.spring_bounce_pct == 0 { "Smooth (0%)".into() } else { format!("{}%", mot.spring_bounce_pct.min(25)) }, bnc_pos, 5, 1, Rc::new(|cx| (cx.global::<Settings>().dock_motion.spring_bounce_pct.min(25) / 5) as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_motion.spring_bounce_pct = (pos * 5).min(25))), cx));
            out.push(live_slider_row(p, 21, L::SlidersHorizontal, "Icon Hover Speed", "Magnification interpolation speed when sweeping across dock icons.", format!("{} ms", mot.hover_ms.clamp(80, 360)), hov_pos, 14, 3, Rc::new(|cx| ((cx.global::<Settings>().dock_motion.hover_ms.clamp(80, 360) - 80) / 20) as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_motion.hover_ms = u32::from(pos) * 20 + 80)), cx));
            out.push(section(p, "RESET"));
            out.push(
                shell(p)
                    .child(card_body(
                        p,
                        L::RotateCcw,
                        "Reset EasyShell Settings".into(),
                        Some("Restore layout mode, Edge Panel dimensions, EasyBar theme/opacity, motion, and surface opacity to defaults.".into()),
                        Some(button("sa-reset-defaults", p, "Reset Defaults", |_, cx| {
                            settings::update(cx, |st| {
                                st.dock_layout_mode = DockLayoutMode::default();
                                st.dock_position = DockPosition::default();
                                st.dock_edge_panel = Default::default();
                                st.dock_top_pill = Default::default();
                                st.dock_motion = Default::default();
                                st.translucent_opacity = 0.38;
                            });
                        })),
                    ))
                    .into_any_element(),
            );
            out
        }
        Category::Help => {
            let help_card = |icon: L, title: &'static str, body: &'static str| {
                v_flex()
                    .size_full()
                    .p_3p5()
                    .gap_2()
                    .rounded(px(12.))
                    .bg(p.card_bg)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .gap_2p5()
                            .items_center()
                            .child(
                                div()
                                    .w(px(28.))
                                    .h(px(28.))
                                    .rounded(px(7.))
                                    .bg(p.selection)
                                    .border_1()
                                    .border_color(p.selection_border)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(Icon::new(icon).size(px(14.)).text_color(p.accent)),
                            )
                            .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(p.text).child(title)),
                    )
                    .child(div().text_xs().text_color(p.text_secondary).child(body))
                    .into_any_element()
            };
            let mut out = vec![section(p, "WORKSPACE, EASYBAR & THEMES")];
            out.extend(bento_pairs(vec![
                help_card(
                    L::PanelTop,
                    "EasyBar & Full Dock Theme Parity",
                    "Enable EasyBar under EasyBar & Pill to replace the top pill with a razor-sharp edge-to-edge bar reserving top screen space. Choose Follow Shell or override EasyBar with System, Light, Dark, OLED Black, Translucent, Acrylic, Emperor White & Gold, or Emperor Dark, plus independent Glass/Solid & Opacity.",
                ),
                help_card(
                    L::PanelRight,
                    "Apps Edge Panel (1 px & Invisible Handle)",
                    "Dock apps cleanly on Left or Right screen edge. Customize thickness down to 1 px (default 4 px) or turn off Handle Visibility for a completely hidden trigger edge that opens smoothly on pointer hover.",
                ),
                help_card(
                    L::Music,
                    "Rich Now Playing & Resonance Studio",
                    "Click the centered Now Playing pill in EasyBar for a spinning vinyl & 32-band live spectrum popup with click-to-seek timeline, -15s/+15s skip buttons, real SMTC Shuffle & Repeat modes, Multi-App Source switching, integrated Output Device Volume bar, and 1-click Resonance Studio desktop pinning.",
                ),
                help_card(
                    L::Sparkles,
                    "Desktop EasyWidgets Studio",
                    "Mix & drag 9 carbon-copy Clocks (Flip, Analog Skeleton, Telemetry HUD), 3 particle-animated Weather Stations, and Resonance Studio anywhere across your monitors.",
                ),
            ]));
            out.push(section(p, "HARDWARE TELEMETRY, BOOT & RECOVERY"));
            out.extend(bento_pairs(vec![
                help_card(
                    L::Gauge,
                    "EasyStats Menus & EasyBattery",
                    "Open CPU, Memory, Sensors, and EasyBattery from EasyBar icons. Toggle Lenovo 80% Bypass/Conservation Mode, Rapid Charge, and 40°C Heat Guard without Lenovo Vantage.",
                ),
                help_card(
                    L::Coffee,
                    "EasyAwake & Instant Logon Boot",
                    "EasyAwake keeps your display on cleanly. Enabling Windows Startup registers a zero-delay Task Scheduler LogonTrigger (PT0S) so EasyShell boots immediately without waiting 60+ seconds in Explorer's Run queue.",
                ),
                help_card(
                    L::CloudSnow,
                    "Seasonal Snow & Liquid Glass",
                    "Switch themes or tune Translucent/Acrylic opacity live under Appearance. Toggle Seasonal Snow anytime without altering layout.",
                ),
                help_card(
                    L::RotateCcw,
                    "Taskbar Safety & Recovery",
                    "Turning off EasyShell automatically restores your Windows taskbar and desktop work area. You can also click 'Restore Taskbar' in the sidebar or header anytime.",
                ),
            ]));
            out
        }
    }
}

impl Render for SettingsAppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window);
        let s = cx.global::<Settings>().clone();
        let active = self.category;
        let run_at_startup = self.run_at_startup;
        let view_handle = cx.entity().downgrade();
        let on_startup_toggle = move |_window: &mut Window, cx: &mut App| {
            let target = !run_at_startup;
            if let Err(err) = rf_win::startup::autostart::set_enabled(target) {
                log::warn!("easydock hub: failed to update Windows startup entry: {err}");
            }
            let actual = rf_win::startup::autostart::is_enabled();
            if let Some(view) = view_handle.upgrade() {
                view.update(cx, |me, cx| {
                    me.run_at_startup = actual;
                    cx.notify();
                });
            }
        };
        let query_trimmed = self.search_query.trim().to_lowercase();
        let searching = !query_trimmed.is_empty();
        let search_cards: Vec<AnyElement> = if searching {
            build_live_search_cards(&query_trimmed, &p, &s, run_at_startup, on_startup_toggle, self.conservation, cx.entity().downgrade(), cx)
        } else {
            Vec::new()
        };
        let items: Vec<AnyElement> = if !searching {
            build_category(
                active,
                &p,
                &s,
                run_at_startup,
                {
                    let view_handle = cx.entity().downgrade();
                    move |_, cx| {
                        let target = !rf_win::startup::autostart::is_enabled();
                        let _ = rf_win::startup::autostart::set_enabled(target);
                        let actual = rf_win::startup::autostart::is_enabled();
                        if let Some(view) = view_handle.upgrade() {
                            view.update(cx, |me, cx| {
                                me.run_at_startup = actual;
                                cx.notify();
                            });
                        }
                    }
                },
                self.conservation,
                cx.entity().downgrade(),
                cx,
            )
        } else {
            Vec::new()
        };

        let mut nav_elements: Vec<AnyElement> = Vec::new();
        let mut last_group = "";
        for cat in Category::ALL {
            let grp = cat.group();
            if grp != last_group {
                last_group = grp;
                nav_elements.push(
                    div()
                        .pt(px(if nav_elements.is_empty() { 2.0 } else { 10.0 }))
                        .pb(px(4.0))
                        .px_2p5()
                        .text_size(px(10.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.text_tertiary)
                        .child(grp)
                        .into_any_element(),
                );
            }
            let selected = !searching && cat == active;
            nav_elements.push(
                h_flex()
                    .id(("sa-tab", cat as usize))
                    .relative()
                    .w_full()
                    .h(px(36.))
                    .px_2p5()
                    .gap_2p5()
                    .items_center()
                    .rounded(px(9.))
                    .cursor_pointer()
                    .when(selected, |d| {
                        d.bg(p.selection)
                            .border_1()
                            .border_color(p.selection_border)
                            .child(div().absolute().left(px(0.)).top(px(8.)).bottom(px(8.)).w(px(3.)).rounded_full().bg(p.accent))
                    })
                    .when(!selected, |d| d.hover(|st| st.bg(p.hover)))
                    .child(
                        div()
                            .w(px(24.))
                            .h(px(24.))
                            .rounded(px(6.))
                            .bg(if selected { p.content_bg } else { transparent_black() })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(cat.icon()).size(px(14.)).text_color(if selected { p.accent } else { p.text_secondary })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .font_weight(if selected { FontWeight::BOLD } else { FontWeight::MEDIUM })
                            .text_color(if selected { p.text } else { p.text_secondary })
                            .child(cat.tab_label()),
                    )
                    .when(selected, |d| d.child(div().size(px(5.)).rounded_full().bg(p.accent)))
                    .on_click(cx.listener(move |me, _, window, cx| {
                        me.category = cat;
                        if !me.search_query.is_empty() {
                            me.search_query.clear();
                            me.search_input.update(cx, |st, cx| st.set_value("", window, cx));
                        }
                        me.scroll.scroll_to_item(0);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let search_bar = h_flex()
            .w_full()
            .h(px(34.))
            .px_2p5()
            .gap_2()
            .items_center()
            .rounded(px(9.))
            .bg(p.content_bg)
            .border_1()
            .border_color(if searching { p.selection_border } else { p.border })
            .child(Icon::new(L::Search).size(px(13.5)).text_color(if searching { p.accent } else { p.text_secondary }))
            .child(div().flex_1().min_w_0().child(crate::text_menu::input(&self.search_input).appearance(false)))
            .when(searching, |d| {
                d.child(
                    div()
                        .id("sa-search-clear")
                        .w(px(18.))
                        .h(px(18.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|st| st.bg(p.hover))
                        .on_click(cx.listener(|me, _, window, cx| {
                            me.search_query.clear();
                            me.search_input.update(cx, |st, cx| st.set_value("", window, cx));
                            cx.notify();
                        }))
                        .child(Icon::new(L::X).size(px(11.)).text_color(p.text_secondary)),
                )
            });

        let logo_small = app_logo_image().map(|im| gpui_kit::img(im).size(px(18.)).rounded(px(4.)).into_any_element());
        let logo_hero = app_logo_image().map(|im| gpui_kit::img(im).size(px(34.)).rounded(px(9.)).into_any_element());

        let dock_on = s.dock_enabled;
        let bar_on = s.dock_layout_mode == DockLayoutMode::EdgeAndTopPill && s.dock_top_pill.menu_bar_mode;
        let tb_hidden = s.shell_hide_taskbar;
        let cons_on = self.conservation.conservation_on;
        let cons_supported = self.conservation.supported;
        let view_weak = cx.entity().downgrade();

        let status_chip = |id: &'static str, icon: L, label: &'static str, lit: bool| {
            h_flex()
                .id(id)
                .h(px(30.))
                .px_2p5()
                .gap_1p5()
                .items_center()
                .rounded_full()
                .bg(if lit { p.selection } else { p.card_bg })
                .border_1()
                .border_color(if lit { p.selection_border } else { p.border })
                .cursor_pointer()
                .hover(|st| st.bg(p.pressed))
                .child(div().size(px(6.)).rounded_full().bg(if lit { Hsla::from(rgb(0x22C55E)) } else { p.text_tertiary }))
                .child(Icon::new(icon).size(px(12.5)).text_color(if lit { p.accent } else { p.text_secondary }))
                .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(label))
        };

        v_flex()
            .size_full()
            .bg(p.window_bg)
            .text_color(p.text)
            .child(
                TitleBar::new().child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .children(logo_small.or_else(|| Some(Icon::new(L::PanelBottom).size(px(14.)).text_color(p.accent).into_any_element())))
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("EasyShell Hub")),
                ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    // Docked Left Cockpit Sidebar Rail
                    .child(
                        v_flex()
                            .w(px(238.))
                            .h_full()
                            .flex_shrink_0()
                            .p_3()
                            .gap_3()
                            .bg(p.sidebar_bg)
                            .border_r_1()
                            .border_color(p.divider)
                            .child(
                                h_flex()
                                    .p_2p5()
                                    .gap_2p5()
                                    .items_center()
                                    .rounded(px(11.))
                                    .bg(p.card_bg)
                                    .border_1()
                                    .border_color(p.border)
                                    .children(logo_hero)
                                    .child(
                                        v_flex()
                                            .min_w_0()
                                            .gap_0p5()
                                            .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(p.text).child("EasyShell"))
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(div().size(px(6.5)).rounded_full().bg(if dock_on { rgb(0x22C55E) } else { rgb(0x64748B) }))
                                                    .child(div().text_size(px(10.5)).text_color(p.text_secondary).child(format!("{} · v{}", if dock_on { "Active" } else { "Paused" }, env!("CARGO_PKG_VERSION")))),
                                            ),
                                    ),
                            )
                            .child(search_bar)
                            .child(
                                v_flex()
                                    .id("sa-nav-rail")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .gap_1()
                                    .children(nav_elements),
                            )
                            .child(
                                v_flex()
                                    .pt_2()
                                    .gap_1p5()
                                    .border_t_1()
                                    .border_color(p.divider)
                                    .child(
                                        h_flex()
                                            .id("sa-launch-dock")
                                            .w_full()
                                            .h(px(34.))
                                            .px_3()
                                            .gap_2()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(9.))
                                            .bg(p.accent)
                                            .cursor_pointer()
                                            .hover(|st| st.opacity(0.9))
                                            .child(Icon::new(L::Power).size(px(13.5)).text_color(p.accent_text))
                                            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(p.accent_text).child("Launch / Restart Shell"))
                                            .on_click(|_, _, cx| {
                                                if !cx.global::<Settings>().dock_enabled {
                                                    settings::update(cx, |st| st.dock_enabled = true);
                                                }
                                                crate::dock::control::launch_or_restart_dock();
                                            }),
                                    )
                                    .child(
                                        h_flex()
                                            .id("sa-sidebar-restore-tb")
                                            .w_full()
                                            .h(px(32.))
                                            .px_3()
                                            .gap_2()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(9.))
                                            .bg(p.card_bg)
                                            .border_1()
                                            .border_color(p.border)
                                            .cursor_pointer()
                                            .hover(|st| st.bg(p.hover))
                                            .child(Icon::new(L::RotateCcw).size(px(12.5)).text_color(p.text_secondary))
                                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(p.text).child("Restore Taskbar"))
                                            .on_click(|_, _, _| crate::shell::taskbar_hide::emergency_restore_now()),
                                    ),
                            ),
                    )
                    // Right Main Cockpit Pane
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(
                                // Top Hero Status & Quick Action Strip
                                h_flex()
                                    .w_full()
                                    .px_6()
                                    .py_3p5()
                                    .gap_3()
                                    .items_center()
                                    .justify_between()
                                    .bg(p.sidebar_bg)
                                    .border_b_1()
                                    .border_color(p.divider)
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_3()
                                            .items_center()
                                            .child(
                                                div()
                                                    .w(px(38.))
                                                    .h(px(38.))
                                                    .rounded(px(10.))
                                                    .bg(p.selection)
                                                    .border_1()
                                                    .border_color(p.selection_border)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .flex_shrink_0()
                                                    .child(Icon::new(if searching { L::Search } else { active.icon() }).size(px(18.)).text_color(p.accent)),
                                            )
                                            .child(
                                                v_flex()
                                                    .min_w_0()
                                                    .gap_0p5()
                                                    .child(
                                                        div()
                                                            .text_lg()
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(p.text)
                                                            .child(if searching { format!("Search: \"{}\"", self.search_query.trim()) } else { active.title().into() }),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(p.text_secondary)
                                                            .overflow_hidden()
                                                            .whitespace_nowrap()
                                                            .text_ellipsis()
                                                            .child(if searching {
                                                                format!("{} live setting(s) matched", search_cards.len())
                                                            } else {
                                                                active.subtitle().into()
                                                            }),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_shrink_0()
                                            .gap_2()
                                            .items_center()
                                            .child(status_chip("sa-q-shell", L::Power, "EasyShell", dock_on).on_click(move |_, _, cx| {
                                                let next = !dock_on;
                                                settings::update(cx, |st| st.dock_enabled = next);
                                                if !next {
                                                    std::thread::spawn(|| {
                                                        std::thread::sleep(std::time::Duration::from_millis(1200));
                                                        crate::shell::taskbar_hide::emergency_restore_now();
                                                    });
                                                }
                                            }))
                                            .child(status_chip("sa-q-bar", L::PanelTop, "EasyBar", bar_on).on_click(move |_, _, cx| {
                                                settings::update(cx, |st| {
                                                    st.dock_layout_mode = DockLayoutMode::EdgeAndTopPill;
                                                    st.dock_top_pill.menu_bar_mode = !bar_on;
                                                });
                                            }))
                                            .child(status_chip("sa-q-tb", L::EyeOff, if tb_hidden { "Taskbar Hidden" } else { "Taskbar On" }, tb_hidden).on_click(move |_, _, cx| {
                                                settings::update(cx, |st| st.shell_hide_taskbar = !tb_hidden);
                                            }))
                                            .when(cons_supported, |d| {
                                                let v = view_weak.clone();
                                                d.child(status_chip("sa-q-bypass", L::ShieldCheck, "Bypass 80%", cons_on).on_click(move |_, _, cx| {
                                                    let target = !cons_on;
                                                    let v = v.clone();
                                                    cx.spawn(async move |cx| {
                                                        let next = cx.background_executor().spawn(async move {
                                                            rf_win::dock::sysmon::set_conservation(target)
                                                                .unwrap_or_else(|_| rf_win::dock::sysmon::query_conservation())
                                                        }).await;
                                                        let _ = cx.update(|cx| {
                                                            let _ = v.update(cx, |me, cx| {
                                                                me.conservation = next;
                                                                cx.notify();
                                                            });
                                                        });
                                                    }).detach();
                                                }))
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sa-content-scroll")
                                    .flex_1()
                                    .w_full()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.scroll)
                                    .px_6()
                                    .py_5()
                                    .child(
                                        v_flex()
                                            .mx_auto()
                                            .w_full()
                                            .max_w(px(900.))
                                            .gap_2p5()
                                            .when(searching, |d| {
                                                let count = search_cards.len();
                                                d.when(count == 0, |d| {
                                                    d.child(
                                                        div()
                                                            .p_5()
                                                            .rounded(px(12.))
                                                            .bg(p.card_bg)
                                                            .border_1()
                                                            .border_color(p.border)
                                                            .text_sm()
                                                            .text_color(p.text_secondary)
                                                            .child("No matching settings found. Try \"emperor\", \"translucent\", \"easybar\", \"opacity\", \"bypass\", \"fahrenheit\", \"snow\", \"width\", or \"startup\"."),
                                                    )
                                                })
                                                .children(search_cards)
                                            })
                                            .when(!searching, |d| d.children(items)),
                                    ),
                            ),
                    ),
            )
    }
}
