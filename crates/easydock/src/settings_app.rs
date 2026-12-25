//! EasyShell Hub (`EasyDockHub.exe`): User-first cockpit for presets, interactive live bar/desktop previews,
//! Mac Sonoma/Sequoia widgets, safe restore points, and power telemetry.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use futures::StreamExt;
use gpui_kit::assets::IconName as L;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Icon, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::settings::{
    self, AnimPref, BackdropPref, DockAppsWhere, DockLayoutMode, DockMagnify, DockPosition, EdgePanelSide,
    MacWidgetId, Settings, ThemePref, TopPillIdleStyle,
};
use crate::settings_view::{
    SliderSpec, bento_pairs, bento_sw, bento_toggle, button, card, card_body, dropdown, hg_focus, pill_tag,
    section, shell, slider_dragged, slider_for, sw, switch,
};
use crate::theme::{self, Palette};

pub const SETTINGS_APP: &str = "easydock-hub";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubPreset {
    MacSequoia,
    WinMinimal,
    DevPro,
    BatterySaver,
}

impl HubPreset {
    const ALL: [HubPreset; 4] = [
        HubPreset::MacSequoia,
        HubPreset::WinMinimal,
        HubPreset::DevPro,
        HubPreset::BatterySaver,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            HubPreset::MacSequoia => "EasySequoia Pure",
            HubPreset::WinMinimal => "EasyMinimal Classic",
            HubPreset::DevPro => "EasyStats Pro",
            HubPreset::BatterySaver => "EasyEco Saver",
        }
    }

    pub const fn badge(self) -> &'static str {
        match self {
            HubPreset::MacSequoia => "Glass · EasyBar",
            HubPreset::WinMinimal => "3-Island Classic",
            HubPreset::DevPro => "EasyStats · Dark",
            HubPreset::BatterySaver => "Low Draw · Crisp",
        }
    }

    pub const fn desc(self) -> &'static str {
        match self {
            HubPreset::MacSequoia => "Edge-to-edge Liquid Glass EasyBar, live EasyPlay pill, EasyWeather & all 6 EasyWidgets.",
            HubPreset::WinMinimal => "Clean floating bottom Acrylic EasyDock with subtle zoom magnification and uncluttered status icons.",
            HubPreset::DevPro => "Dark workspace with EasyStats bar meters, numeric CPU/RAM/Temp/Watt readouts, GPU fan & snap tools.",
            HubPreset::BatterySaver => "Zero transparency overhead, crisp solid contrast, disabled animations & paused snow FX for max runtime.",
        }
    }

    pub fn icon(self) -> L {
        match self {
            HubPreset::MacSequoia => L::Sparkles,
            HubPreset::WinMinimal => L::PanelBottom,
            HubPreset::DevPro => L::Activity,
            HubPreset::BatterySaver => L::ShieldCheck,
        }
    }

    const fn swatch(self) -> (u32, u32) {
        match self {
            HubPreset::MacSequoia => (0x253048, 0x60CDFF),
            HubPreset::WinMinimal => (0x1E2532, 0xA5B4FC),
            HubPreset::DevPro => (0x12141A, 0x22C55E),
            HubPreset::BatterySaver => (0x101216, 0xF59E0B),
        }
    }
}

pub fn apply_shell_theme(st: &mut Settings, v: ThemePref) {
    st.dock_theme = v;
    st.dock_opaque = matches!(v, ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark);
    st.dock_top_pill.menu_bar_theme = None;
    st.dock_top_pill.bar_opaque = None;
    st.theme = v;
    st.backdrop = match v {
        ThemePref::Translucent | ThemePref::Acrylic => BackdropPref::Acrylic,
        ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark => BackdropPref::Solid,
        ThemePref::System | ThemePref::Light | ThemePref::Dark => BackdropPref::Glass,
    };
}

/// Everything about looks and layout, taken from `from`: the defaults for "Reset", the copy made just before it for "Undo".
/// What the user typed in (the city, the calendar link) and the pins stay as they are.
fn copy_looks(to: &mut Settings, from: &Settings) {
    to.theme = from.theme;
    to.backdrop = from.backdrop;
    to.animations = from.animations;
    to.translucent_opacity = from.translucent_opacity;
    to.dock_theme = from.dock_theme;
    to.dock_opaque = from.dock_opaque;
    to.dock_adaptive_tone = from.dock_adaptive_tone;
    to.dock_corner_radius = from.dock_corner_radius;
    to.dock_magnify = from.dock_magnify;
    to.dock_layout_mode = from.dock_layout_mode;
    to.dock_position = from.dock_position;
    to.dock_edge_panel = from.dock_edge_panel;
    to.dock_top_pill = from.dock_top_pill;
    to.dock_motion = from.dock_motion;
    to.dock_widgets = from.dock_widgets;
    to.dock_hot_corners = from.dock_hot_corners;
}

/// The settings as they were before the last reset, kept on disk so that it can be undone after the Hub was closed.
fn before_reset_path() -> Option<std::path::PathBuf> {
    crate::settings::app_dir().map(|d| d.join("before-reset.json"))
}

fn reset_looks(cx: &mut App) {
    let kept = before_reset_path().zip(serde_json::to_string(cx.global::<Settings>()).ok()).map(|(path, json)| std::fs::write(path, json));
    if let Some(Err(e)) = kept {
        log::warn!("settings: the copy to undo the reset with could not be written: {e}");
    }
    settings::update(cx, |st| copy_looks(st, &Settings::default()));
}

fn undo_reset(cx: &mut App) {
    let Some(path) = before_reset_path() else { return };
    let Some(before) = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Settings>(&t).ok()) else { return };
    settings::update(cx, |st| copy_looks(st, &before));
    let _ = std::fs::remove_file(path);
}

pub fn apply_preset(st: &mut Settings, preset: HubPreset) {
    match preset {
        HubPreset::MacSequoia => {
            st.dock_layout_mode = DockLayoutMode::EdgeAndTopPill;
            apply_shell_theme(st, ThemePref::System);
            st.translucent_opacity = 0.36;
            st.dock_adaptive_tone = true;
            st.dock_corner_radius = 20;
            st.dock_magnify = DockMagnify::Full;
            st.animations = AnimPref::System;
            st.dock_top_pill.menu_bar_mode = true;
            st.dock_top_pill.bar_show_app_name = true;
            st.dock_top_pill.bar_show_media = true;
            st.dock_top_pill.bar_show_weather = true;
            st.dock_top_pill.bar_show_power_cycler = true;
            st.dock_top_pill.bar_show_stats_numbers = false;
            st.dock_top_pill.bar_show_privacy = true;
            st.dock_top_pill.bar_show_clock = true;
            st.dock_top_pill.bar_show_bell = true;
            st.dock_widgets.mac_drawer_mask = 0x3F;
        }
        HubPreset::WinMinimal => {
            st.dock_layout_mode = DockLayoutMode::Classic;
            st.dock_position = DockPosition::Bottom;
            apply_shell_theme(st, ThemePref::Acrylic);
            st.translucent_opacity = 0.42;
            st.dock_corner_radius = 16;
            st.dock_magnify = DockMagnify::Subtle;
            st.animations = AnimPref::System;
            st.dock_top_pill.menu_bar_mode = false;
            st.dock_top_pill.bar_show_stats_numbers = false;
            st.dock_top_pill.bar_show_power_cycler = true;
        }
        HubPreset::DevPro => {
            st.dock_layout_mode = DockLayoutMode::EdgeAndTopPill;
            apply_shell_theme(st, ThemePref::Dark);
            st.translucent_opacity = 0.46;
            st.dock_corner_radius = 16;
            st.animations = AnimPref::System;
            st.dock_top_pill.menu_bar_mode = true;
            st.dock_top_pill.bar_show_stats_cpu = true;
            st.dock_top_pill.bar_show_stats_mem = true;
            st.dock_top_pill.bar_show_stats_sensors = true;
            st.dock_top_pill.bar_show_stats_battery = true;
            st.dock_top_pill.bar_show_stats_numbers = true;
            st.dock_top_pill.bar_show_power_cycler = true;
            st.dock_top_pill.bar_show_quick_snip = true;
            st.dock_top_pill.bar_show_media = true;
            st.dock_top_pill.bar_show_weather = true;
            st.dock_sysmon_gpu_fan = true;
            st.dock_sysmon_all_drives = true;
            st.dock_sysmon_net_speed = true;
            st.dock_sysmon_end_task = true;
            st.dock_win_snap_actions = true;
        }
        HubPreset::BatterySaver => {
            st.dock_layout_mode = DockLayoutMode::EdgeAndTopPill;
            apply_shell_theme(st, ThemePref::Dark);
            st.dock_opaque = true;
            st.dock_adaptive_tone = false;
            st.animations = AnimPref::Off;
            st.seasonal_decor = false;
            st.dock_hover_previews = false;
            st.dock_magnify = DockMagnify::Off;
            st.dock_top_pill.menu_bar_mode = false;
            st.dock_top_pill.bar_show_stats_numbers = false;
            st.dock_top_pill.bar_show_power_cycler = true;
        }
    }
}

pub fn matches_preset(s: &Settings, preset: HubPreset) -> bool {
    match preset {
        HubPreset::MacSequoia => {
            s.dock_layout_mode == DockLayoutMode::EdgeAndTopPill
                && s.dock_top_pill.menu_bar_mode
                && !s.dock_opaque
                && s.dock_theme == ThemePref::System
        }
        HubPreset::WinMinimal => s.dock_layout_mode == DockLayoutMode::Classic && s.dock_theme == ThemePref::Acrylic,
        HubPreset::DevPro => {
            s.dock_layout_mode == DockLayoutMode::EdgeAndTopPill
                && s.dock_top_pill.menu_bar_mode
                && s.dock_top_pill.bar_show_stats_numbers
                && s.dock_theme == ThemePref::Dark
        }
        HubPreset::BatterySaver => s.dock_opaque && s.animations == AnimPref::Off && !s.seasonal_decor,
    }
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AdvKey {
    BarGeometry,
    WidgetWorldClock,
    TelemetryModules,
    MotionSprings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Home,
    BarAndDock,
    Widgets,
    Performance,
    SystemAndHelp,
}

impl Category {
    const ALL: [Category; 5] = [
        Category::Home,
        Category::BarAndDock,
        Category::Widgets,
        Category::Performance,
        Category::SystemAndHelp,
    ];

    fn group(self) -> &'static str {
        match self {
            Category::Home => "OVERVIEW",
            Category::BarAndDock | Category::Widgets => "CUSTOMIZE",
            Category::Performance | Category::SystemAndHelp => "POWER & SYSTEM",
        }
    }

    fn tab_label(self) -> &'static str {
        match self {
            Category::Home => "EasyHome & Presets",
            Category::BarAndDock => "EasyBar & Dock",
            Category::Widgets => "EasyWidgets",
            Category::Performance => "EasyPower & Battery",
            Category::SystemAndHelp => "EasySystem & Guide",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Category::Home => "EasyShell Studio Home",
            Category::BarAndDock => "EasyBar, EasyDock & Themes",
            Category::Widgets => "EasyWidgets Gallery",
            Category::Performance => "EasyPower, EasyBattery & EasyStats",
            Category::SystemAndHelp => "EasyStartup, Springs & EasyGuide",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Category::Home => "Pick a 1-click desktop preset and preview your workspace live.",
            Category::BarAndDock => "Click EasyBar modules directly to toggle them on or off, choose themes/glass, and tune advanced layout.",
            Category::Widgets => "Pin translucent EasyWidgets onto your desktop or Notification Center drawer.",
            Category::Performance => "Efficiency <-> Balanced <-> Performance lives on EasyBar (1 click); tune 80% EasyBattery bypass, thermal units & EasyStats here.",
            Category::SystemAndHelp => "Start with Windows, get the Windows taskbar back, set the motion, and read the guide.",
        }
    }

    fn icon(self) -> L {
        match self {
            Category::Home => L::AppWindow,
            Category::BarAndDock => L::LayoutGrid,
            Category::Widgets => L::Sparkles,
            Category::Performance => L::Gauge,
            Category::SystemAndHelp => L::Settings,
        }
    }
}

fn bar_core_items() -> Vec<(
    &'static str,
    &'static str,
    L,
    &'static str,
    &'static str,
    &'static str,
    fn(&crate::settings::TopPillSettings) -> bool,
    fn(&mut Settings, bool),
)> {
    vec![
        ("sa-bar-c-start", "EasyStart", L::LayoutGrid, "EasyStart Grid", "Show the EasyStart menu grid trigger on left of EasyBar.", "easybar start grid left", |t| t.bar_show_start, |s, v| s.dock_top_pill.bar_show_start = v),
        ("sa-bar-c-brand", "EasyHub", L::AppWindow, "EasyShell Hub", "Show the bold EasyShell Hub shortcut on EasyBar.", "easybar easyshell brand title left", |t| t.bar_show_brand, |s, v| s.dock_top_pill.bar_show_brand = v),
        ("sa-bar-c-search", "EasySearch", L::Search, "EasySearch Trigger", "Show the quick EasySearch button on left of EasyBar.", "easybar search button left easysearch", |t| t.bar_show_search, |s, v| s.dock_top_pill.bar_show_search = v),
        ("sa-bar-app", "EasyApp", L::AppWindow, "EasyApp Title", "Show focused app title & quick window snap menu.", "easybar active app name window menu", |t| t.bar_show_app_name, |s, v| s.dock_top_pill.bar_show_app_name = v),
        ("sa-bar-media", "EasyPlay", L::Music, "EasyPlay Media", "Active-playback-only centered EasyPlay pill & deck.", "easybar now playing media easyplay", |t| t.bar_show_media, |s, v| s.dock_top_pill.bar_show_media = v),
        ("sa-bar-pwr", "EasyPower", L::Zap, "EasyPower Button", "1-click Balanced <-> Performance button on EasyBar.", "easybar power balanced performance easypower", |t| t.bar_show_power_cycler, |s, v| s.dock_top_pill.bar_show_power_cycler = v),
        ("sa-bar-c-cpu", "EasyCPU", L::Activity, "EasyCPU Meter", "Show live CPU meter & EasyStats graph icon.", "easybar stats cpu icon easystats", |t| t.bar_show_stats_cpu, |s, v| s.dock_top_pill.bar_show_stats_cpu = v),
        ("sa-bar-c-mem", "EasyRAM", L::HardDrive, "EasyRAM Meter", "Show live RAM pressure meter & icon.", "easybar stats memory ram icon", |t| t.bar_show_stats_mem, |s, v| s.dock_top_pill.bar_show_stats_mem = v),
        ("sa-bar-c-sens", "EasyTemp", L::Thermometer, "EasyTemp Icon", "Show thermal & fan readout trigger.", "easybar stats sensors temp icon", |t| t.bar_show_stats_sensors, |s, v| s.dock_top_pill.bar_show_stats_sensors = v),
        ("sa-bar-c-bat", "EasyBat", L::BatteryCharging, "EasyBattery Icon", "Show EasyBattery gauge, % & status text.", "easybar stats battery power icon easybattery", |t| t.bar_show_stats_battery, |s, v| s.dock_top_pill.bar_show_stats_battery = v),
        ("sa-bar-stats-num", "Stats#", L::Gauge, "Numeric Readouts", "Display % / W / ° numbers beside meters.", "easybar live stats numbers", |t| t.bar_show_stats_numbers, |s, v| s.dock_top_pill.bar_show_stats_numbers = v),
        ("sa-bar-weather", "EasyWeather", L::Sun, "EasyWeather Chip", "Inline weather temperature & forecast chip.", "easybar weather temperature chip easyweather", |t| t.bar_show_weather, |s, v| s.dock_top_pill.bar_show_weather = v),
        ("sa-bar-privacy", "EasyPrivacy", L::Mic, "EasyPrivacy Dot", "Indicator when mic or camera is capturing.", "easybar privacy mic camera indicator easyprivacy", |t| t.bar_show_privacy, |s, v| s.dock_top_pill.bar_show_privacy = v),
        ("sa-bar-c-snip", "EasySnip", L::Scissors, "EasySnip", "1-click EasySnip screenshot, OCR & Eyedropper.", "easybar quick snip screenshot easysnip", |t| t.bar_show_quick_snip, |s, v| s.dock_top_pill.bar_show_quick_snip = v),
        ("sa-bar-c-clip", "EasyClip", L::Copy, "EasyClip", "What you copied: search, pin, copy again. Kept in memory only.", "easybar clipboard history win+v easyclip", |t| t.bar_show_quick_clip, |s, v| s.dock_top_pill.bar_show_quick_clip = v),
        ("sa-bar-c-pocket", "EasyPocket", L::FolderOpen, "EasyPocket", "1-click floating drag-and-drop staging shelf.", "easybar pocket drop shelf easypocket", |t| t.bar_show_quick_pocket, |s, v| s.dock_top_pill.bar_show_quick_pocket = v),
        ("sa-bar-c-spaces", "EasySpaces", L::Monitor, "EasySpaces", "Virtual Desktop switcher pill (when >1 desktop).", "easybar virtual desktop spaces easyspaces", |t| t.bar_show_quick_spaces, |s, v| s.dock_top_pill.bar_show_quick_spaces = v),
        ("sa-bar-c-note", "EasyNote", L::StickyNote, "EasyNote", "1-click floating quick-note scratchpad.", "easybar note scratchpad easynote", |t| t.bar_show_quick_note, |s, v| s.dock_top_pill.bar_show_quick_note = v),
        ("sa-bar-c-dark", "EasyTheme", L::Moon, "EasyTheme Switch", "1-click Windows Dark/Light switch on bar.", "easybar quick dark light toggle easytheme", |t| t.bar_show_quick_dark, |s, v| s.dock_top_pill.bar_show_quick_dark = v),
        ("sa-bar-c-awake", "EasyAwake", L::Coffee, "EasyAwake", "Show Keep-Screen-Awake Coffee button.", "easybar easyawake coffee icon", |t| t.bar_show_awake, |s, v| s.dock_top_pill.bar_show_awake = v),
        ("sa-bar-c-tray", "EasyTray", L::ChevronUp, "EasyTray", "Show Windows tray icons & overflow chevron.", "easybar system tray icons easytray", |t| t.bar_show_tray, |s, v| s.dock_top_pill.bar_show_tray = v),
        ("sa-bar-c-status", "EasyStatus", L::Wifi, "EasyStatus Icons", "Wi-Fi, Bluetooth, Volume, Language & CC.", "easybar wifi volume battery status easystatus", |t| t.bar_show_status_icons, |s, v| s.dock_top_pill.bar_show_status_icons = v),
        ("sa-bar-c-clock", "EasyClock", L::Clock, "EasyClock", "Fixed-width inline Date & Time readout.", "easybar clock time date easyclock", |t| t.bar_show_clock, |s, v| s.dock_top_pill.bar_show_clock = v),
        ("sa-bar-c-bell", "EasyBell", L::Bell, "EasyNotifications", "Notification Center drawer & EasyWidgets deck.", "easybar bell notifications dnd easybell", |t| t.bar_show_bell, |s, v| s.dock_top_pill.bar_show_bell = v),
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
        .min_w(px(150.))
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
                .h(px(26.))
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

fn interactive_mini_desktop_preview(p: &Palette, s: &Settings, view: WeakEntity<SettingsAppView>) -> AnyElement {
    let (bg_hex, accent_hex, _, _, _) = swatch_colors(Some(s.dock_theme));
    let split = s.dock_layout_mode == DockLayoutMode::EdgeAndTopPill;
    let bar_on = split && s.dock_top_pill.menu_bar_mode;
    let left_edge = s.dock_edge_panel.side == EdgePanelSide::Left;
    let pinned_count = MacWidgetId::ALL.iter().filter(|id| s.dock_widgets.on_desktop(**id)).count();
    let mut preview = div()
        .relative()
        .w_full()
        .h(px(148.))
        .rounded(px(13.))
        .bg(rgb(bg_hex))
        .border_1()
        .border_color(p.border)
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .inset_0()
                .bg(linear_gradient(
                    135.0,
                    linear_color_stop(rgba(0x38BDF824), 0.0),
                    linear_color_stop(rgba(0x00000000), 0.55),
                )),
        );

    // Top bar or Dynamic Top Pill miniature (clickable to toggle EasyBar / jump to Bar & Dock)
    if bar_on {
        preview = preview.child(
            h_flex()
                .id("sa-prev-bar")
                .w_full()
                .h(px(22.))
                .px_2p5()
                .items_center()
                .justify_between()
                .bg(if s.dock_opaque { rgb(bg_hex) } else { rgba(0xFFFFFF18) })
                .border_b_1()
                .border_color(p.divider)
                .cursor_pointer()
                .on_click({
                    let v = view.clone();
                    move |_, _, cx| {
                        if let Some(ent) = v.upgrade() {
                            let _ = ent.update(cx, |me, cx| {
                                me.category = Category::BarAndDock;
                                cx.notify();
                            });
                        }
                    }
                })
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(div().size(px(7.)).rounded_full().bg(rgb(accent_hex)))
                        .child(div().w(px(34.)).h(px(5.)).rounded_full().bg(rgba(0xFFFFFF99))),
                )
                .when(s.dock_top_pill.bar_show_media, |d| {
                    d.child(div().w(px(62.)).h(px(11.)).rounded_full().bg(rgba(0xFFFFFF22)).border_1().border_color(rgb(accent_hex)))
                })
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(div().w(px(18.)).h(px(5.)).rounded_full().bg(rgba(0xFFFFFF66)))
                        .child(div().w(px(32.)).h(px(5.)).rounded_full().bg(rgba(0xFFFFFFAA))),
                ),
        );
    } else if split {
        preview = preview.child(
            h_flex()
                .w_full()
                .pt_2()
                .justify_center()
                .child(
                    div()
                        .id("sa-prev-pill")
                        .w(px(92.))
                        .h(px(16.))
                        .rounded_full()
                        .bg(rgba(0xFFFFFF26))
                        .border_1()
                        .border_color(rgb(accent_hex))
                        .cursor_pointer()
                        .on_click({
                            let v = view.clone();
                            move |_, _, cx| {
                                if let Some(ent) = v.upgrade() {
                                    let _ = ent.update(cx, |me, cx| {
                                        me.category = Category::BarAndDock;
                                        cx.notify();
                                    });
                                }
                            }
                        }),
                ),
        );
    }

    // Center miniature widget tiles & status badges
    preview = preview.child(
        h_flex()
            .absolute()
            .top(px(34.))
            .left(px(18.))
            .right(px(18.))
            .gap_3()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .id("sa-prev-wid-1")
                            .w(px(58.))
                            .h(px(54.))
                            .rounded(px(9.))
                            .bg(rgba(0xFFFFFF18))
                            .border_1()
                            .border_color(rgba(0xFFFFFF2A))
                            .p_1p5()
                            .cursor_pointer()
                            .on_click({
                                let v = view.clone();
                                move |_, _, cx| {
                                    if let Some(ent) = v.upgrade() {
                                        let _ = ent.update(cx, |me, cx| {
                                            me.category = Category::Widgets;
                                            cx.notify();
                                        });
                                    }
                                }
                            })
                            .child(div().w(px(28.)).h(px(7.)).rounded_full().bg(rgba(0xFFFFFFCC))),
                    )
                    .child(
                        div()
                            .id("sa-prev-wid-2")
                            .w(px(78.))
                            .h(px(54.))
                            .rounded(px(9.))
                            .bg(rgba(0xFFFFFF14))
                            .border_1()
                            .border_color(rgba(0xFFFFFF24))
                            .p_1p5()
                            .cursor_pointer()
                            .on_click({
                                let v = view.clone();
                                move |_, _, cx| {
                                    if let Some(ent) = v.upgrade() {
                                        let _ = ent.update(cx, |me, cx| {
                                            me.category = Category::Widgets;
                                            cx.notify();
                                        });
                                    }
                                }
                            })
                            .child(div().text_size(px(9.)).font_weight(FontWeight::BOLD).text_color(rgb(0xFFFFFF)).child(format!("{pinned_count} Pinned")))
                            .child(div().text_size(px(11.0)).text_color(rgba(0xFFFFFFAA)).child("EasyWidgets")),
                    ),
            )
            .child(
                v_flex()
                    .items_end()
                    .gap_1()
                    .child(pill_tag(p, if bar_on { "EasyBar Active" } else if split { "Top Pill Mode" } else { "Classic 3-Island" }, true))
                    .child(pill_tag(p, &format!("{pinned_count} Desktop Widgets"), pinned_count > 0)),
            ),
    );

    // Edge Panel handle or Classic 3-island bottom strip
    if split {
        let edge_handle = div()
            .id("sa-prev-edge")
            .absolute()
            .top(px(42.))
            .bottom(px(26.))
            .w(px(6.))
            .rounded_full()
            .bg(rgb(accent_hex))
            .cursor_pointer()
            .on_click(move |_, _, cx| settings::update(cx, |st| {
                st.dock_edge_panel.side = if left_edge { EdgePanelSide::Right } else { EdgePanelSide::Left };
            }));
        let edge_handle = if left_edge { edge_handle.left(px(5.)) } else { edge_handle.right(px(5.)) };
        preview = preview.child(edge_handle);
    } else {
        preview = preview.child(
            h_flex()
                .absolute()
                .bottom(px(8.))
                .left(px(22.))
                .right(px(22.))
                .gap_2()
                .justify_center()
                .child(div().w(px(36.)).h(px(12.)).rounded_full().bg(rgba(0xFFFFFF2A)))
                .child(div().w(px(110.)).h(px(15.)).rounded_full().bg(rgb(accent_hex)))
                .child(div().w(px(42.)).h(px(12.)).rounded_full().bg(rgba(0xFFFFFF2A))),
        );
    }

    shell(p)
        .p_3p5()
        .gap_2p5()
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(Icon::new(L::Monitor).size(px(15.)).text_color(p.accent))
                        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(p.text).child("Live Workspace Preview")),
                )
                .child(div().text_xs().text_color(p.text_secondary).child("Click bar, widgets, or edge handle to customize")),
        )
        .child(preview)
        .into_any_element()
}

fn layout_mode_cards(p: &Palette, s: &Settings) -> AnyElement {
    let split = s.dock_layout_mode == DockLayoutMode::EdgeAndTopPill;
    let card_fn = |id: &'static str, active: bool, mode: DockLayoutMode, title: &'static str, desc: &'static str, is_split: bool| {
        v_flex()
            .id(id)
            .flex_1()
            .min_w_0()
            .p_3()
            .gap_2p5()
            .rounded(px(12.))
            .bg(if active { p.selection } else { p.card_bg })
            .border_1()
            .border_color(if active { p.selection_border } else { p.border })
            .cursor_pointer()
            .hover(|st| st.bg(p.tile_hover))
            .on_click(move |_, _, cx| settings::update(cx, |st| st.dock_layout_mode = mode))
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Icon::new(if is_split { L::PanelTop } else { L::PanelBottom }).size(px(15.)).text_color(if active { p.accent } else { p.text_secondary }))
                            .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(p.text).child(title)),
                    )
                    .child(pill_tag(p, if active { "Selected" } else { "Switch" }, active)),
            )
            .child(div().text_xs().text_color(p.text_secondary).child(desc))
    };
    h_flex()
        .w_full()
        .gap_3()
        .items_stretch()
        .child(card_fn("sa-mode-split", split, DockLayoutMode::EdgeAndTopPill, "EasyBar + Edge Panel", "Edge app launcher + edge-to-edge EasyBar or Dynamic Top Pill.", true))
        .child(card_fn("sa-mode-classic", !split, DockLayoutMode::Classic, "Classic 3-Island Dock", "Floating 3-island dock pinned to Bottom or Right edge.", false))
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
                        let next = if matches!(st.dock_theme, ThemePref::Light | ThemePref::Dark) { st.dock_theme } else { ThemePref::System };
                        apply_shell_theme(st, next);
                    }
                    Surface::Translucent => apply_shell_theme(st, ThemePref::Translucent),
                    Surface::Acrylic => apply_shell_theme(st, ThemePref::Acrylic),
                    Surface::Solid => {
                        let next = if matches!(st.dock_theme, ThemePref::Emperor | ThemePref::EmperorDark) { ThemePref::Dark } else { st.dock_theme };
                        apply_shell_theme(st, next);
                        st.dock_opaque = true;
                    }
                    Surface::Emperor => apply_shell_theme(st, ThemePref::Emperor),
                    Surface::EmperorDark => apply_shell_theme(st, ThemePref::EmperorDark),
                });
            })
    }));
    card(p, L::Layers, "1-Click Material Presets", Some("Switch Liquid Glass, Frosted Acrylic, Solid, or Royal Gold surfaces."), row.into_any_element())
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
        .child(div().w(px(62.)).flex_shrink_0().text_right().text_sm().font_weight(FontWeight::MEDIUM).text_color(p.text_secondary).child(value_label))
        .into_any_element();
    card(p, icon, title, Some(desc), control)
}

fn accordion_toggle_card(
    id: &'static str,
    p: &Palette,
    key: AdvKey,
    open: bool,
    title: &'static str,
    summary: &'static str,
    view: WeakEntity<SettingsAppView>,
) -> AnyElement {
    h_flex()
        .id(id)
        .w_full()
        .p_3()
        .mt_2()
        .gap_3()
        .items_center()
        .justify_between()
        .rounded(px(11.))
        .bg(if open { p.selection } else { p.card_bg })
        .border_1()
        .border_color(if open { p.selection_border } else { p.border })
        .cursor_pointer()
        .hover(|st| st.bg(p.hover))
        .on_click(move |_, _, cx| {
            if let Some(ent) = view.upgrade() {
                let _ = ent.update(cx, |me, cx| {
                    if !me.advanced_open.remove(&key) {
                        me.advanced_open.insert(key);
                    }
                    cx.notify();
                });
            }
        })
        .child(
            h_flex()
                .gap_2p5()
                .items_center()
                .child(Icon::new(L::SlidersHorizontal).size(px(14.5)).text_color(p.accent))
                .child(
                    v_flex()
                        .gap(px(1.))
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(p.text).child(title))
                        .child(div().text_size(px(11.0)).text_color(p.text_secondary).child(summary)),
                ),
        )
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.accent).child(if open { "Hide" } else { "Configure" }))
                .child(Icon::new(if open { L::ChevronUp } else { L::ChevronDown }).size(px(14.)).text_color(p.accent)),
        )
        .into_any_element()
}

fn interactive_bar_slot_strip(p: &Palette, tp: &crate::settings::TopPillSettings) -> AnyElement {
    let chips: Vec<AnyElement> = bar_core_items()
        .into_iter()
        .map(|(id, short, icon, _, _, _, get, set)| {
            let on = get(tp);
            h_flex()
                .id(id)
                .h(px(30.))
                .px_2p5()
                .gap_1p5()
                .items_center()
                .rounded_full()
                .border_1()
                .border_color(if on { p.selection_border } else { p.border })
                .bg(if on { p.selection } else { p.content_bg })
                .cursor_pointer()
                .hover(|st| st.bg(p.hover))
                .on_click(move |_, _, cx| settings::update(cx, |st| set(st, !on)))
                .child(Icon::new(icon).size(px(12.)).text_color(if on { p.accent } else { p.text_tertiary }))
                .child(div().text_xs().font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).text_color(if on { p.text } else { p.text_secondary }).child(short))
                .into_any_element()
        })
        .collect();

    shell(p)
        .p_3p5()
        .gap_2p5()
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(p.text).child("EasyBar Visual Slot Customizer (1-Click Toggle)"))
                .child(
                    button("sa-bar-show-all", p, "Reset Bar Slots", |_, cx| {
                        settings::update(cx, |st| {
                            let mode = st.dock_top_pill.menu_bar_mode;
                            st.dock_top_pill = Default::default();
                            st.dock_top_pill.menu_bar_mode = mode;
                        });
                    }),
                ),
        )
        .child(div().text_xs().text_color(p.text_secondary).child("Click any pill below to show or hide that module in your EasyBar immediately."))
        .child(h_flex().w_full().gap_1p5().flex_wrap().children(chips))
        .into_any_element()
}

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

    if matches_q("preset macos sequoia windows minimal developer pro battery saver") {
        for preset in HubPreset::ALL {
            if matches_q(&format!("{} {}", preset.title().to_lowercase(), preset.desc().to_lowercase())) {
                let v = view.clone();
                out.push(card(
                    p,
                    preset.icon(),
                    &format!("Preset: {}", preset.title()),
                    Some(preset.desc()),
                    button("sa-srch-pre", p, "Apply Preset", move |_, cx| {
                        let snap = cx.global::<Settings>().clone();
                        if let Some(ent) = v.upgrade() {
                            let _ = ent.update(cx, |me, _| {
                                if me.saved_snapshot.is_none() {
                                    me.saved_snapshot = Some(snap);
                                }
                                me.active_preset = Some(preset);
                            });
                        }
                        settings::update(cx, |st| apply_preset(st, preset));
                    }),
                ));
            }
        }
    }
    if matches_q("surface preset theme liquid glass translucent acrylic solid emperor dark obsidian white gold") {
        out.push(surface_preset_row("sa-srch-surface", p, s));
    }
    if matches_q("dock pill theme system light dark black oled translucent acrylic emperor obsidian white gold") {
        out.push(card(
            p,
            L::Palette,
            "Dock & Pill Theme",
            Some("Applies to Dock, Edge Panel, Top Pill, and flyouts."),
            dropdown("sa-srch-dock-theme", p, s.dock_theme, theme_options(), apply_shell_theme),
        ));
    }
    if matches_q("hub theme easyshell window system light dark black oled translucent acrylic emperor") {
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
    if matches_q("easybar theme follow system light dark black oled translucent acrylic emperor") {
        out.push(card(
            p,
            L::PanelTop,
            "EasyBar Theme",
            Some("Set any Dock theme independently for EasyBar, or Follow Shell Theme."),
            dropdown("sa-srch-bar-theme", p, tp.menu_bar_theme, bar_theme_options(), |st, v| st.dock_top_pill.menu_bar_theme = v),
        ));
    }
    if matches_q("easybar macos menu bar top bar edge to edge reserve space") {
        out.push(card(p, L::Monitor, "EasyBar (Edge-to-Edge Top Bar)", Some("Replace floating Top Pill with sharp edge-to-edge EasyBar."), sw("sa-srch-menubar", p, tp.menu_bar_mode, |st, v| st.dock_top_pill.menu_bar_mode = v)));
    }
    if matches_q("dock size bar size easybar top pill height scale width meters") {
        out.push(card(p, L::Maximize2, "Dock Size", Some("Scale the Apps Dock / Edge Panel icons, pills, and spacing from 50% to 150%."), crate::dock::size_slider::control(p, s, cx)));
        out.push(card(p, L::PanelTop, "Bar Size", Some("Scale EasyBar / Top Pill height, status items, and icons from 50% to 150%."), crate::dock::size_slider::bar_control(p, s, cx)));
    }
    for (id, _short, icon, label, desc, kw, get, set) in bar_core_items() {
        if matches_q(kw) {
            out.push(card(p, icon, &format!("EasyBar: {label}"), Some(desc), sw(id, p, get(&tp), set)));
        }
    }
    if matches_q("mac widgets desktop notification center clock calendar batteries world clock screen time weather now playing up next system to do quick controls focus timer network storage photo") {
        let items: [(MacWidgetId, &'static str, fn(&mut Settings, bool)); 15] = [
            (MacWidgetId::DigitalClock, "sa-srch-mw-clk", |st, v| st.dock_widgets.set_desktop(MacWidgetId::DigitalClock, v)),
            (MacWidgetId::MonthCalendar, "sa-srch-mw-cal", |st, v| st.dock_widgets.set_desktop(MacWidgetId::MonthCalendar, v)),
            (MacWidgetId::Batteries, "sa-srch-mw-bat", |st, v| st.dock_widgets.set_desktop(MacWidgetId::Batteries, v)),
            (MacWidgetId::WorldClock, "sa-srch-mw-wld", |st, v| st.dock_widgets.set_desktop(MacWidgetId::WorldClock, v)),
            (MacWidgetId::ScreenTime, "sa-srch-mw-sct", |st, v| st.dock_widgets.set_desktop(MacWidgetId::ScreenTime, v)),
            (MacWidgetId::Weather, "sa-srch-mw-wx", |st, v| st.dock_widgets.set_desktop(MacWidgetId::Weather, v)),
            (MacWidgetId::NowPlaying, "sa-srch-mw-np", |st, v| st.dock_widgets.set_desktop(MacWidgetId::NowPlaying, v)),
            (MacWidgetId::UpNext, "sa-srch-mw-upn", |st, v| st.dock_widgets.set_desktop(MacWidgetId::UpNext, v)),
            (MacWidgetId::System, "sa-srch-mw-sys", |st, v| st.dock_widgets.set_desktop(MacWidgetId::System, v)),
            (MacWidgetId::ToDo, "sa-srch-mw-todo", |st, v| st.dock_widgets.set_desktop(MacWidgetId::ToDo, v)),
            (MacWidgetId::QuickControls, "sa-srch-mw-qc", |st, v| st.dock_widgets.set_desktop(MacWidgetId::QuickControls, v)),
            (MacWidgetId::FocusTimer, "sa-srch-mw-foc", |st, v| st.dock_widgets.set_desktop(MacWidgetId::FocusTimer, v)),
            (MacWidgetId::Network, "sa-srch-mw-net", |st, v| st.dock_widgets.set_desktop(MacWidgetId::Network, v)),
            (MacWidgetId::Storage, "sa-srch-mw-sto", |st, v| st.dock_widgets.set_desktop(MacWidgetId::Storage, v)),
            (MacWidgetId::Photo, "sa-srch-mw-pho", |st, v| st.dock_widgets.set_desktop(MacWidgetId::Photo, v)),
        ];
        for (id, sw_id, setter) in items {
            out.push(card(p, L::LayoutGrid, &format!("Mac Widget: {} (Desktop)", id.title()), Some(id.subtitle()), sw(sw_id, p, s.dock_widgets.on_desktop(id), setter)));
        }
    }
    if matches_q("temperature unit celsius fahrenheit") {
        out.push(card(p, L::Thermometer, "Temperature Unit (°C / °F)", Some("Switch sensors and weather between Celsius and Fahrenheit."), dropdown("sa-srch-temp-unit", p, s.temp_unit_fahrenheit, vec![(false, "Celsius (°C)".into()), (true, "Fahrenheit (°F)".into())], |st, v| st.temp_unit_fahrenheit = v)));
    }
    if matches_q("edge handle visible invisible width thickness 1px pixel size") {
        out.push(card(p, L::EyeOff, "Show Edge Panel Handle", Some("Turn off for invisible trigger edge on hover."), sw("sa-srch-edge-vis", p, ep.handle_visible, |st, v| st.dock_edge_panel.handle_visible = v)));
    }
    if matches_q("bypass conservation battery 80 limit charge vantage lenovo rapid") {
        let v1 = view;
        out.push(card(
            p,
            L::ShieldCheck,
            "Bypass / Conservation Mode (80% Limit)",
            Some("Limit battery charge to ~80% via Lenovo EnergyDrv without Lenovo Vantage."),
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
    }
    if matches_q("awake easyawake sleep display screen") {
        let awake = rf_win::sysstatus::toggles::is_awake();
        out.push(card(p, L::Coffee, "EasyAwake (Keep Screen Awake)", Some("Prevent Windows display timeout and system sleep."), switch("sa-srch-awake", p, awake, move |_, cx| {
            rf_win::sysstatus::toggles::set_awake(!awake);
            cx.refresh_windows();
        })));
    }
    if matches_q("startup windows sign in boot auto start logon delay") {
        out.push(card(p, L::Play, "Start EasyShell at Windows Startup", Some("Instant logon start without Explorer Run queue delay."), switch("sa-srch-startup", p, run_at_startup, on_startup_toggle)));
    }
    if matches_q("enable easyshell dock toggle restore windows taskbar hide") {
        out.push(card(p, L::Power, "Enable EasyShell", Some("Start or stop the EasyShell dock process."), sw("sa-srch-dock-en", p, s.dock_enabled, |st, v| st.dock_enabled = v)));
        out.push(card(p, L::EyeOff, "Hide Windows Taskbar", Some("Hide Windows taskbar while EasyShell runs."), sw("sa-srch-hide-tb", p, s.shell_hide_taskbar, |st, v| st.shell_hide_taskbar = v)));
        out.push(card(p, L::RotateCcw, "Restore Windows Taskbar", Some("Reveal taskbar immediately and reset work areas."), button("sa-srch-restore-tb", p, "Restore Now", |_, _| crate::shell::taskbar_hide::emergency_restore_now())));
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
    saved_snapshot: Option<Settings>,
    /// "Reset Defaults" was clicked once and asks for a second click.
    reset_armed: bool,
    active_preset: Option<HubPreset>,
    advanced_open: HashSet<AdvKey>,
}

impl SettingsAppView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::look::window::apply_app_icon(window);
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings (snow, bar, 80%, power)..."));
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
            category: Category::Home,
            scroll: ScrollHandle::new(),
            search_input,
            search_query: String::new(),
            _subs: vec![sub],
            run_at_startup: rf_win::startup::autostart::is_enabled(),
            conservation: rf_win::dock::sysmon::ConservationState::default(),
            saved_snapshot: None,
            reset_armed: false,
            active_preset: None,
            advanced_open: HashSet::new(),
        }
    }
}

/// When the report was last copied: the button says so for a moment.
static DIAGNOSTICS_COPIED: parking_lot::Mutex<Option<std::time::Instant>> = parking_lot::Mutex::new(None);
const COPIED_FOR: std::time::Duration = std::time::Duration::from_secs(2);

fn diagnostics_label() -> &'static str {
    if DIAGNOSTICS_COPIED.lock().is_some_and(|t| t.elapsed() < COPIED_FOR) { "Copied" } else { "Copy diagnostics" }
}

/// Puts the report for a bug on the clipboard (the log is read off the UI thread).
fn copy_diagnostics(cx: &mut App) {
    cx.spawn(async move |cx| {
        let report = cx.background_executor().spawn(async { crate::logfile::diagnostics() }).await;
        cx.update(|cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(report));
            *DIAGNOSTICS_COPIED.lock() = Some(std::time::Instant::now());
            cx.refresh_windows();
        });
        cx.background_executor().timer(COPIED_FOR).await;
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();
}

/// The message (and `--` argument) that asks the Hub for its widgets page.
pub const WIDGETS_PAGE: &str = "widgets";

pub fn show_widgets_page(cx: &mut App) {
    if let Some(handle) = cx.windows().into_iter().find_map(|h| h.downcast::<SettingsAppView>()) {
        let _ = handle.update(cx, |me, _, cx| {
            me.category = Category::Widgets;
            cx.notify();
        });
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
    let bounds = Bounds::centered(None, size(px(1080.), px(780.)), cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("EasyShell Hub".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        window_min_size: Some(size(px(780.), px(560.))),
        window_background: theme::main_window_material(WindowBackgroundAppearance::Blurred),
        ..Default::default()
    };
    let _ = cx.open_window(opts, |window, cx| cx.new(|cx| SettingsAppView::new(window, cx)));
}

pub fn run_settings_app() {
    crate::background::DOCK_PROCESS.store(false, Ordering::Relaxed);
    crate::logfile::init(crate::logfile::HUB_LOG);
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("hub panic: {info}");
        prev_hook(info);
    }));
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
        if std::env::args().any(|a| a.strip_prefix("--") == Some(WIDGETS_PAGE)) {
            show_widgets_page(cx);
        }
        follow_the_file(cx);

        cx.spawn(async move |cx| {
            while let Some(msg) = rx.next().await {
                match msg.trim() {
                    "focus" => {
                        let _ = cx.update(open_window);
                    }
                    WIDGETS_PAGE => {
                        let _ = cx.update(|cx| {
                            open_window(cx);
                            show_widgets_page(cx);
                        });
                    }
                    _ => {}
                }
            }
        })
        .detach();

        cx.set_quit_mode(gpui_kit::QuitMode::LastWindowClosed);
    });
    settings::flush_saves();
}

/// The dock writes the settings too (a widget removed on the desktop, a tray icon moved): the Hub reads the file again when its
/// date changes, so that it shows what is true and never writes an old value back. It also shows when a save failed.
fn follow_the_file(cx: &mut App) {
    fn stamp() -> Option<std::time::SystemTime> {
        std::fs::metadata(settings::path()?).ok()?.modified().ok()
    }
    cx.spawn(async move |cx| {
        let mut seen = stamp();
        let mut failed = false;
        loop {
            cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
            if settings::save_failed() != failed {
                failed = !failed;
                cx.update(|cx| cx.refresh_windows());
            }
            let now = cx.background_executor().spawn(async { stamp() }).await;
            if now == seen {
                continue;
            }
            let Some((_, file)) = cx.background_executor().spawn(async { Settings::load_followed() }).await else { continue };
            if cx.update(|cx| settings::follow_others(file, cx)) {
                seen = now;
            }
        }
    })
    .detach();
}

fn build_category(
    cat: Category,
    p: &Palette,
    s: &Settings,
    run_at_startup: bool,
    on_startup_toggle: impl Fn(&mut Window, &mut App) + 'static,
    cons: rf_win::dock::sysmon::ConservationState,
    active_preset: Option<HubPreset>,
    advanced_open: &HashSet<AdvKey>,
    view: WeakEntity<SettingsAppView>,
    cx: &mut App,
) -> Vec<AnyElement> {
    match cat {
        Category::Home => {
            let mut preset_cards: Vec<AnyElement> = Vec::new();
            for preset in HubPreset::ALL {
                let is_active = active_preset == Some(preset) || matches_preset(s, preset);
                let (bg_hex, acc_hex) = preset.swatch();
                let v = view.clone();
                preset_cards.push(
                    v_flex()
                        .id(("sa-preset", preset as usize))
                        .size_full()
                        .p_3p5()
                        .gap_2p5()
                        .rounded(px(12.))
                        .bg(if is_active { p.selection } else { p.card_bg })
                        .border_1()
                        .border_color(if is_active { p.selection_border } else { p.border })
                        .cursor_pointer()
                        .hover(|st| st.bg(p.tile_hover))
                        .on_click(move |_, _, cx| {
                            let before = cx.global::<Settings>().clone();
                            if let Some(ent) = v.upgrade() {
                                let _ = ent.update(cx, |me, _| {
                                    if me.saved_snapshot.is_none() {
                                        me.saved_snapshot = Some(before);
                                    }
                                    me.active_preset = Some(preset);
                                });
                            }
                            settings::update(cx, |st| apply_preset(st, preset));
                        })
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            div()
                                                .w(px(28.))
                                                .h(px(28.))
                                                .rounded(px(7.))
                                                .bg(rgb(bg_hex))
                                                .border_1()
                                                .border_color(rgb(acc_hex))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(Icon::new(preset.icon()).size(px(14.)).text_color(rgb(acc_hex))),
                                        )
                                        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(p.text).child(preset.title())),
                                )
                                .child(pill_tag(p, if is_active { "Active" } else { preset.badge() }, is_active)),
                        )
                        .child(div().text_xs().text_color(p.text_secondary).child(preset.desc()))
                        .into_any_element(),
                );
            }

            let mut out = vec![
                interactive_mini_desktop_preview(p, s, view.clone()),
                section(p, "1-CLICK WORKSPACE PRESETS (AUTO-SAVES SAFE SNAPSHOT)"),
            ];
            out.extend(bento_pairs(preset_cards));
            out.push(section(p, "POWER"));
            out.extend(bento_pairs(vec![
                card(
                    p,
                    L::Zap,
                    "1-Click Bar Power Toggle",
                    Some("Power Mode (Balanced <-> Performance) sits directly on EasyBar for instant hardware switching."),
                    sw("sa-home-pwr", p, s.dock_top_pill.bar_show_power_cycler, |st, v| st.dock_top_pill.bar_show_power_cycler = v),
                ),
            ]));
            out
        }
        Category::BarAndDock => {
            let tp = s.dock_top_pill;
            let ep = s.dock_edge_panel;
            let op_pos = (((s.translucent_opacity.clamp(0.15, 0.85) * 100.0 - 15.0) / 5.0).round()) as u8;
            let op_pct = (s.translucent_opacity.clamp(0.15, 0.85) * 100.0).round() as u32;
            let bar_op = tp.bar_opacity.unwrap_or(s.translucent_opacity).clamp(0.15, 0.85);
            let bar_op_pos = (((bar_op * 100.0 - 15.0) / 5.0).round()) as u8;
            let bar_op_pct = (bar_op * 100.0).round() as u32;
            let radius_opts: Vec<(u8, String)> = [0, 8, 12, 16, 20, 24, 28, 32].into_iter().map(|r| (r, format!("{r} px"))).collect();
            let dock_swatches: Vec<(ThemePref, Option<ThemePref>)> = theme_options().into_iter().map(|(t, _)| (t, Some(t))).collect();
            let mut bar_swatches: Vec<(Option<ThemePref>, Option<ThemePref>)> = vec![(None, None)];
            for (t, _) in theme_options() {
                bar_swatches.push((Some(t), Some(t)));
            }

            let mut out = vec![
                section(p, "WORKSPACE MODE & EASYBAR"),
                layout_mode_cards(p, s),
                card(
                    p,
                    L::Monitor,
                    "EasyBar (Edge-to-Edge Top Bar)",
                    Some("Replace the floating Top Pill with a full-width edge-to-edge macOS-style bar reserving top screen space."),
                    sw("sa-macos-menubar", p, tp.menu_bar_mode, |st, v| st.dock_top_pill.menu_bar_mode = v),
                ),
                interactive_bar_slot_strip(p, &tp),
                section(p, "MATERIAL PRESETS & THEMES"),
                surface_preset_row("sa-app-surface", p, s),
                theme_swatch_grid("sa-dock-sw", p, s.dock_theme, dock_swatches, apply_shell_theme),
                live_slider_row(p, 15, L::Eye, "Glass / Acrylic Opacity", "Surface tint opacity for Translucent & Acrylic glass (15% to 85%).", format!("{op_pct}%"), op_pos, 14, 2, Rc::new(|cx| ((cx.global::<Settings>().translucent_opacity.clamp(0.15, 0.85) * 100.0 - 15.0) / 5.0).round() as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.translucent_opacity = (f32::from(pos) * 5.0 + 15.0) / 100.0)), cx),
                card(p, L::Maximize2, "Dock Size", Some("Scale the Apps Dock / Edge Panel icons, pills, and spacing from 50% to 150%."), crate::dock::size_slider::control(p, s, cx)),
                card(p, L::PanelTop, "Bar Size", Some("Scale EasyBar / Top Pill height, status items, and icons from 50% to 150%."), crate::dock::size_slider::bar_control(p, s, cx)),
            ];
            out.extend(bento_pairs(vec![
                card(p, L::Square, "Corner Roundness", Some("Corner radius of islands & Edge Panel."), dropdown("sa-radius", p, s.dock_corner_radius, radius_opts, |st, v| st.dock_corner_radius = v)),
                card(p, L::SlidersHorizontal, "Icon Magnification", Some("How much icons zoom on pointer hover."), dropdown("sa-magnify", p, s.dock_magnify, vec![(DockMagnify::Off, "Off".into()), (DockMagnify::Subtle, "Subtle (1.25x)".into()), (DockMagnify::Full, "Full (1.55x)".into())], |st, v| st.dock_magnify = v)),
            ]));

            let adv_open = advanced_open.contains(&AdvKey::BarGeometry);
            out.push(accordion_toggle_card(
                "sa-adv-bargeom",
                p,
                AdvKey::BarGeometry,
                adv_open,
                "Advanced Geometry, EasyBar Overrides & Edge Panel Rules",
                "Handle pixel width, idle pill dimensions, independent EasyBar theme, multi-monitor & icon behavior.",
                view,
            ));
            if adv_open {
                let hw = (ep.handle_width.round().clamp(1.0, 24.0) - 1.0) as u8;
                let hh = (((ep.handle_height.round().clamp(60.0, 900.0) - 60.0) / 20.0).round()) as u8;
                let hy = (((ep.handle_offset_y.round().clamp(10.0, 90.0) - 10.0) / 5.0).round()) as u8;
                let h_open = (ep.hover_open_ms.min(300) / 20) as u8;
                let h_close = ((ep.hover_close_ms.clamp(100, 800) - 100) / 50) as u8;
                let iw = (((tp.idle_width.round().clamp(100.0, 300.0) - 100.0) / 10.0).round()) as u8;
                let ih = (((tp.idle_height.round().clamp(24.0, 48.0) - 24.0) / 2.0).round()) as u8;
                out.push(section(p, "EASYBAR OVERRIDE THEME & SURFACE"));
                out.push(theme_swatch_grid("sa-bar-sw", p, tp.menu_bar_theme, bar_swatches, |st, v| {
                    st.dock_top_pill.menu_bar_theme = v;
                    st.dock_top_pill.bar_opaque = v.map(|t| matches!(t, ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark));
                }));
                out.push(live_slider_row(p, 24, L::Eye, "EasyBar Opacity", "Independent Translucent/Acrylic opacity for EasyBar.", format!("{bar_op_pct}%"), bar_op_pos, 14, 2, Rc::new(|cx| {
                    let st = cx.global::<Settings>();
                    let op = st.dock_top_pill.bar_opacity.unwrap_or(st.translucent_opacity).clamp(0.15, 0.85);
                    ((op * 100.0 - 15.0) / 5.0).round() as u8
                }), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_top_pill.bar_opacity = Some((f32::from(pos) * 5.0 + 15.0) / 100.0))), cx));
                out.push(card(p, L::Palette, "Hub Window Theme", Some("Style this EasyShell Hub window independently."), dropdown("sa-hub-theme", p, s.theme, theme_options(), |st, v| {
                    st.theme = v;
                    st.backdrop = match v {
                        ThemePref::Translucent | ThemePref::Acrylic => BackdropPref::Acrylic,
                        ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark => BackdropPref::Solid,
                        ThemePref::System | ThemePref::Light | ThemePref::Dark => BackdropPref::Glass,
                    };
                })));
                out.extend(bento_pairs(vec![
                    card(p, L::PanelBottom, "Classic Dock Edge", None, dropdown("sa-classic-pos", p, s.dock_position, vec![(DockPosition::Bottom, "Bottom".into()), (DockPosition::Right, "Right".into())], |st, v| st.dock_position = v)),
                    card(p, L::PanelRight, "Edge Panel Side", None, dropdown("sa-edge-side", p, ep.side, vec![(EdgePanelSide::Left, "Left Edge".into()), (EdgePanelSide::Right, "Right Edge".into())], |st, v| st.dock_edge_panel.side = v)),
                    card(p, L::Monitor, "Running Apps Scope", None, dropdown("sa-apps-where", p, s.dock_apps_where, vec![(DockAppsWhere::All, "All Docks".into()), (DockAppsWhere::Window, "Window's Monitor".into()), (DockAppsWhere::Main, "Main Shows All".into())], |st, v| st.dock_apps_where = v)),
                    card(p, L::LayoutGrid, "Top Pill Idle Mode", None, dropdown("sa-top-pill-style", p, tp.idle_style, vec![(TopPillIdleStyle::Adaptive, "Adaptive".into()), (TopPillIdleStyle::ClockPill, "Clock Pill".into()), (TopPillIdleStyle::EdgeStrip, "Edge Strip".into())], |st, v| st.dock_top_pill.idle_style = v)),
                ]));
                out.push(live_slider_row(p, 10, L::SlidersHorizontal, "Edge Handle Width", "Trigger strip thickness (1–24 px).", format!("{} px", ep.handle_width.round() as u32), hw, 23, 3, Rc::new(|cx| (cx.global::<Settings>().dock_edge_panel.handle_width.round().clamp(1.0, 24.0) - 1.0) as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.handle_width = f32::from(pos) + 1.0)), cx));
                let ex_pos = ((ep.extreme_edge_px.clamp(0.1, 2.0) - 0.1) / 0.1).round() as u8;
                out.push(live_slider_row(
                    p,
                    25,
                    L::SlidersHorizontal,
                    "Hidden Edge Zone",
                    "Sensitivity when edge handle is off (0.1–2.0 px; ≤1.0 px uses the outermost pixel column).",
                    format!("{:.1} px", ep.extreme_edge_px.clamp(0.1, 2.0)),
                    ex_pos,
                    19,
                    3,
                    Rc::new(|cx| ((cx.global::<Settings>().dock_edge_panel.extreme_edge_px.clamp(0.1, 2.0) - 0.1) / 0.1).round() as u8),
                    Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.extreme_edge_px = ((f32::from(pos) * 0.1 + 0.1) * 10.0).round() / 10.0)),
                    cx,
                ));
                out.push(live_slider_row(p, 11, L::SlidersHorizontal, "Edge Handle Height", "Vertical span of trigger strip (60–900 px).", format!("{} px", ep.handle_height.round() as u32), hh, 42, 5, Rc::new(|cx| ((cx.global::<Settings>().dock_edge_panel.handle_height.round().clamp(60.0, 900.0) - 60.0) / 20.0).round() as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.handle_height = f32::from(pos) * 20.0 + 60.0)), cx));
                out.push(live_slider_row(p, 12, L::SlidersHorizontal, "Edge Vertical Position", "Anchor position (10%–90%).", format!("{}%", ep.handle_offset_y.round() as u32), hy, 16, 2, Rc::new(|cx| ((cx.global::<Settings>().dock_edge_panel.handle_offset_y.round().clamp(10.0, 90.0) - 10.0) / 5.0).round() as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.handle_offset_y = f32::from(pos) * 5.0 + 10.0)), cx));
                out.push(live_slider_row(p, 13, L::Clock, "Hover Open Delay", "Delay before edge expands Apps dock.", format!("{} ms", ep.hover_open_ms), h_open, 15, 3, Rc::new(|cx| (cx.global::<Settings>().dock_edge_panel.hover_open_ms.min(300) / 20) as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.hover_open_ms = u32::from(pos) * 20)), cx));
                out.push(live_slider_row(p, 14, L::Clock, "Hover Close Delay", "Grace delay before collapsing.", format!("{} ms", ep.hover_close_ms), h_close, 14, 2, Rc::new(|cx| ((cx.global::<Settings>().dock_edge_panel.hover_close_ms.clamp(100, 800) - 100) / 50) as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.hover_close_ms = u32::from(pos) * 50 + 100)), cx));
                out.push(live_slider_row(p, 16, L::SlidersHorizontal, "Idle Pill Width", "Top-center pill width before hovering.", format!("{} px", tp.idle_width.round() as u32), iw, 20, 4, Rc::new(|cx| ((cx.global::<Settings>().dock_top_pill.idle_width.round().clamp(100.0, 300.0) - 100.0) / 10.0).round() as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_top_pill.idle_width = f32::from(pos) * 10.0 + 100.0)), cx));
                out.push(live_slider_row(p, 17, L::SlidersHorizontal, "Idle Pill Height", "Top-center pill height before hovering.", format!("{} px", tp.idle_height.round() as u32), ih, 12, 2, Rc::new(|cx| ((cx.global::<Settings>().dock_top_pill.idle_height.round().clamp(24.0, 48.0) - 24.0) / 2.0).round() as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_top_pill.idle_height = f32::from(pos) * 2.0 + 24.0)), cx));
                out.extend(bento_pairs(vec![
                    bento_sw("sa-edge-handle-visible", p, L::EyeOff, "Show Edge Handle", "Turn off to remove the edge panel and open dock at the outermost 1 px screen edge.", ep.handle_visible, |st, v| st.dock_edge_panel.handle_visible = v),
                    bento_sw("sa-adaptive-tone", p, L::Sun, "Adaptive Glass Contrast", "Adapt text brightness to wallpaper/windows.", s.dock_adaptive_tone, |st, v| st.dock_adaptive_tone = v),
                    bento_sw("sa-opaque", p, L::Layers, "Solid Surface Mode", "Disable live GPU blur for crisp fill.", s.dock_opaque, |st, v| st.dock_opaque = v),
                    bento_sw("sa-labels", p, L::Tag, "Show App Labels", "Display titles next to icons.", s.dock_labels, |st, v| st.dock_labels = v),
                    bento_sw("sa-previews", p, L::Eye, "Hover Window Previews", "Live window thumbnails on hover.", s.dock_hover_previews, |st, v| st.dock_hover_previews = v),
                    bento_sw("sa-app-menu", p, L::Menu, "App Right-Click Menu", "Jump-lists & quick snap menu.", s.dock_app_menu, |st, v| st.dock_app_menu = v),
                    bento_sw("sa-hide-bin", p, L::Trash, "Hide Recycle Bin", "Hide Recycle Bin icon.", s.dock_hide_recycle_bin, |st, v| st.dock_hide_recycle_bin = v),
                    bento_sw("sa-hide-dl", p, L::Download, "Hide Downloads Stack", "Hide Downloads folder stack.", s.dock_hide_downloads, |st, v| st.dock_hide_downloads = v),
                    bento_sw("sa-run-div", p, L::Minus, "Running Apps Divider", "Divider between pins & running.", s.dock_running_divider, |st, v| st.dock_running_divider = v),
                    bento_sw("sa-lock-icons", p, L::Lock, "Lock App Order", "Prevent accidental drag reordering.", s.dock_lock_icons, |st, v| st.dock_lock_icons = v),
                    bento_sw("sa-clk-sec", p, L::Clock, "Show Clock Seconds", "Display live seconds in EasyClock.", s.dock_clock_seconds, |st, v| st.dock_clock_seconds = v),
                    bento_sw("sa-min-flight", p, L::Sparkles, "Minimize Flight", "Windows flies a minimized window down to its hidden taskbar. Turn off to stop that.", s.dock_minimize_flight, |st, v| st.dock_minimize_flight = v),
                    bento_sw("sa-thin-max", p, L::Minimize2, "Compact When Maximized", "Squeeze dock when a window is maximized.", s.dock_thin_when_maximized, |st, v| st.dock_thin_when_maximized = v),
                    bento_sw("sa-ah-slide", p, L::ArrowDown, "Auto-Hide Slide", "Smoothly slide dock when auto-hiding.", s.dock_autohide_slide, |st, v| st.dock_autohide_slide = v),
                    bento_sw("sa-ah-win", p, L::Layers, "Auto-Hide on Overlap", "Hide dock only when a window touches it.", s.dock_autohide_windows, |st, v| st.dock_autohide_windows = v),
                    bento_sw("sa-win-key", p, L::Command, "Intercept Win Key", "Open EasyStart when pressing Win.", s.shell_win_key, |st, v| st.shell_win_key = v),
                    bento_sw("sa-own-sw", p, L::LayoutGrid, "EasySwitcher (Alt+Tab)", "Use custom live-thumbnail window switcher.", s.shell_own_switcher, |st, v| st.shell_own_switcher = v),
                    bento_sw("sa-tray-host", p, L::ChevronUp, "Host System Tray", "Host Windows tray icons inside EasyTray.", s.shell_tray_host, |st, v| st.shell_tray_host = v),
                    bento_sw("sa-hot-corners", p, L::Maximize2, "macOS Hot Corners", "Trigger actions by moving cursor to screen corners.", s.dock_hot_corners.enabled, |st, v| st.dock_hot_corners.enabled = v),
                ]));
                let hc_opts = || {
                    vec![
                        (crate::settings::HotCornerAction::None, "Off".into()),
                        (crate::settings::HotCornerAction::ShowDesktop, "Show Desktop".into()),
                        (crate::settings::HotCornerAction::EasySwitcher, "Task View / Spaces".into()),
                        (crate::settings::HotCornerAction::EasyStart, "EasyStart".into()),
                        (crate::settings::HotCornerAction::EasySnip, "EasySnip".into()),
                        (crate::settings::HotCornerAction::EasyPocket, "EasyPocket".into()),
                        (crate::settings::HotCornerAction::EasyNote, "EasyNote".into()),
                        (crate::settings::HotCornerAction::LockScreen, "Lock Screen".into()),
                        (crate::settings::HotCornerAction::SleepDisplay, "Sleep Display".into()),
                        (crate::settings::HotCornerAction::EasyClip, "EasyClip".into()),
                        (crate::settings::HotCornerAction::Notifications, "Notifications".into()),
                        (crate::settings::HotCornerAction::QuickSettings, "Quick Settings".into()),
                        (crate::settings::HotCornerAction::TaskManager, "Task Manager".into()),
                    ]
                };
                out.extend(bento_pairs(vec![
                    card(p, L::LayoutGrid, "Start Menu Style", Some("Choose macOS Launchpad/Tahoe or classic Windows 11."), dropdown("sa-start-style", p, s.dock_start_style, vec![
                        (crate::settings::StartStyle::MacOS, "macOS (Launchpad)".into()),
                        (crate::settings::StartStyle::Windows, "Windows 11".into()),
                    ], |st, v| st.dock_start_style = v)),
                    card(p, L::Shield, "Hot Corner Guard Key", Some("Optional modifier key to prevent accidental triggers."), dropdown("sa-hc-mod", p, s.dock_hot_corners.modifier, vec![
                        (crate::settings::HotCornerModifier::None, "None".into()),
                        (crate::settings::HotCornerModifier::Shift, "Shift".into()),
                        (crate::settings::HotCornerModifier::Ctrl, "Ctrl".into()),
                        (crate::settings::HotCornerModifier::Alt, "Alt".into()),
                    ], |st, v| st.dock_hot_corners.modifier = v)),
                    card(p, L::Timer, "Hot Corner Delay", Some("How long the pointer rests in a corner. Full-screen apps are left alone."), dropdown("sa-hc-delay", p, s.dock_hot_corners.dwell_ms, vec![
                        (100u32, "Short (0.1 s)".into()),
                        (250, "Normal (0.25 s)".into()),
                        (500, "Long (0.5 s)".into()),
                        (1000, "1 second".into()),
                    ], |st, v| st.dock_hot_corners.dwell_ms = v)),
                    card(p, L::ArrowUpLeft, "Top-Left Corner", None, dropdown("sa-hc-tl", p, s.dock_hot_corners.top_left, hc_opts(), |st, v| st.dock_hot_corners.top_left = v)),
                    card(p, L::ArrowUpRight, "Top-Right Corner", None, dropdown("sa-hc-tr", p, s.dock_hot_corners.top_right, hc_opts(), |st, v| st.dock_hot_corners.top_right = v)),
                    card(p, L::ArrowDownLeft, "Bottom-Left Corner", None, dropdown("sa-hc-bl", p, s.dock_hot_corners.bottom_left, hc_opts(), |st, v| st.dock_hot_corners.bottom_left = v)),
                    card(p, L::ArrowDownRight, "Bottom-Right Corner", None, dropdown("sa-hc-br", p, s.dock_hot_corners.bottom_right, hc_opts(), |st, v| st.dock_hot_corners.bottom_right = v)),
                ]));
            }
            out
        }
        Category::Widgets => {
            let wd = s.dock_widgets;
            let desktop_items: [(MacWidgetId, &'static str, &'static str, fn(&mut Settings, bool), fn(&mut Settings, bool)); 15] = [
                (MacWidgetId::DigitalClock, "sa-mw-d-clk", "sa-mw-n-clk", |st, v| st.dock_widgets.set_desktop(MacWidgetId::DigitalClock, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::DigitalClock, v)),
                (MacWidgetId::MonthCalendar, "sa-mw-d-cal", "sa-mw-n-cal", |st, v| st.dock_widgets.set_desktop(MacWidgetId::MonthCalendar, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::MonthCalendar, v)),
                (MacWidgetId::Batteries, "sa-mw-d-bat", "sa-mw-n-bat", |st, v| st.dock_widgets.set_desktop(MacWidgetId::Batteries, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::Batteries, v)),
                (MacWidgetId::WorldClock, "sa-mw-d-wld", "sa-mw-n-wld", |st, v| st.dock_widgets.set_desktop(MacWidgetId::WorldClock, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::WorldClock, v)),
                (MacWidgetId::ScreenTime, "sa-mw-d-sct", "sa-mw-n-sct", |st, v| st.dock_widgets.set_desktop(MacWidgetId::ScreenTime, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::ScreenTime, v)),
                (MacWidgetId::Weather, "sa-mw-d-wx", "sa-mw-n-wx", |st, v| st.dock_widgets.set_desktop(MacWidgetId::Weather, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::Weather, v)),
                (MacWidgetId::NowPlaying, "sa-mw-d-np", "sa-mw-n-np", |st, v| st.dock_widgets.set_desktop(MacWidgetId::NowPlaying, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::NowPlaying, v)),
                (MacWidgetId::UpNext, "sa-mw-d-upn", "sa-mw-n-upn", |st, v| st.dock_widgets.set_desktop(MacWidgetId::UpNext, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::UpNext, v)),
                (MacWidgetId::System, "sa-mw-d-sys", "sa-mw-n-sys", |st, v| st.dock_widgets.set_desktop(MacWidgetId::System, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::System, v)),
                (MacWidgetId::ToDo, "sa-mw-d-todo", "sa-mw-n-todo", |st, v| st.dock_widgets.set_desktop(MacWidgetId::ToDo, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::ToDo, v)),
                (MacWidgetId::QuickControls, "sa-mw-d-qc", "sa-mw-n-qc", |st, v| st.dock_widgets.set_desktop(MacWidgetId::QuickControls, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::QuickControls, v)),
                (MacWidgetId::FocusTimer, "sa-mw-d-foc", "sa-mw-n-foc", |st, v| st.dock_widgets.set_desktop(MacWidgetId::FocusTimer, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::FocusTimer, v)),
                (MacWidgetId::Network, "sa-mw-d-net", "sa-mw-n-net", |st, v| st.dock_widgets.set_desktop(MacWidgetId::Network, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::Network, v)),
                (MacWidgetId::Storage, "sa-mw-d-sto", "sa-mw-n-sto", |st, v| st.dock_widgets.set_desktop(MacWidgetId::Storage, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::Storage, v)),
                (MacWidgetId::Photo, "sa-mw-d-pho", "sa-mw-n-pho", |st, v| st.dock_widgets.set_desktop(MacWidgetId::Photo, v), |st, v| st.dock_widgets.set_drawer(MacWidgetId::Photo, v)),
            ];
            let mut widget_cards: Vec<AnyElement> = Vec::new();
            for (id, d_sw, n_sw, set_d, set_n) in desktop_items {
                let on_desk = wd.on_desktop(id);
                let in_nc = wd.in_drawer(id);
                let controls = v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().text_color(p.text_secondary).child("Pin on Desktop"))
                            .child(sw(d_sw, p, on_desk, set_d)),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().text_color(p.text_secondary).child("In Notification Drawer"))
                            .child(sw(n_sw, p, in_nc, set_n)),
                    );
                widget_cards.push(
                    v_flex()
                        .size_full()
                        .p_3p5()
                        .gap_2p5()
                        .justify_between()
                        .rounded(px(12.))
                        .bg(if on_desk || in_nc { p.selection } else { p.card_bg })
                        .border_1()
                        .border_color(if on_desk { p.selection_border } else { p.border })
                        .child(
                            v_flex()
                                .gap_0p5()
                                .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(p.text).child(id.title()))
                                .child(div().text_xs().text_color(p.text_secondary).child(id.subtitle())),
                        )
                        .child(controls)
                        .into_any_element(),
                );
            }

            let mut out = vec![
                section(p, "MACOS SONOMA / SEQUOIA WIDGET GALLERY (DRAG ON DESKTOP TO MOVE · HOLD ALT TO PLACE FREELY)"),
            ];
            out.extend(bento_pairs(widget_cards));

            let adv_open = advanced_open.contains(&AdvKey::WidgetWorldClock);
            out.push(accordion_toggle_card(
                "sa-adv-wc",
                p,
                AdvKey::WidgetWorldClock,
                adv_open,
                "World Clock Cities, Location & Desktop Positions",
                "Customize the 4 World Clock watch dials, Weather location detection, or reset desktop coordinates.",
                view,
            ));
            if adv_open {
                let cities = world_city_options();
                out.extend(bento_pairs(vec![
                    card(p, L::Globe, "City 1", None, dropdown("sa-wc-0", p, wd.world_cities[0], cities.clone(), |st, v| st.dock_widgets.world_cities[0] = v)),
                    card(p, L::Globe, "City 2", None, dropdown("sa-wc-1", p, wd.world_cities[1], cities.clone(), |st, v| st.dock_widgets.world_cities[1] = v)),
                    card(p, L::Globe, "City 3", None, dropdown("sa-wc-2", p, wd.world_cities[2], cities.clone(), |st, v| st.dock_widgets.world_cities[2] = v)),
                    card(p, L::Globe, "City 4", None, dropdown("sa-wc-3", p, wd.world_cities[3], cities, |st, v| st.dock_widgets.world_cities[3] = v)),
                    bento_sw("sa-wd-loc", p, L::MapPin, "Use Windows Location", "Auto-detect local city for Weather forecast strip.", s.dock_weather_location, |st, v| st.dock_weather_location = v),
                ]));
                out.push(card(
                    p,
                    L::RotateCcw,
                    "Reset Desktop Widget Positions",
                    Some("Restore all 6 EasyWidgets to their default starter coordinates."),
                    button("sa-mw-reset-pos", p, "Reset Positions", |_, cx| settings::update(cx, |st| st.dock_widgets.reset_positions())),
                ));
            }
            out
        }
        Category::Performance => {
            let tp = s.dock_top_pill;
            let awake = rf_win::sysstatus::toggles::is_awake();
            let cons_desc = if cons.supported {
                "Cap charge at ~80% on AC power via Lenovo EnergyDrv without Lenovo Vantage."
            } else {
                "Lenovo EnergyDrv ACPI device not detected on this PC (OEM read-only)."
            };
            let v_cons = view.clone();
            let v_rapid = view.clone();
            let mut out = vec![
                section(p, "EASYPOWER & BATTERY HARDWARE CONTROLS"),
                card(
                    p,
                    L::Zap,
                    "1-Click Balanced <-> Performance Button (Moved to EasyBar)",
                    Some("Switch Windows Power Mode cleanly in 1 click right on EasyBar with Balanced base-plan verification."),
                    sw("sa-bar-pwr-toggle", p, tp.bar_show_power_cycler, |st, v| st.dock_top_pill.bar_show_power_cycler = v),
                ),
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
                bento_toggle("sa-rapid-charge", p, L::Zap, "Lenovo Rapid Charge", "Boost fast-charge current when Conservation Mode is off.", cons.rapid_charge_on, move |_, cx| {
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
                bento_toggle("sa-easyawake", p, L::Coffee, "EasyAwake (Keep Screen Awake)", "Prevent Windows sleep & screen lock while enabled.", awake, move |_, cx| {
                    rf_win::sysstatus::toggles::set_awake(!awake);
                    cx.refresh_windows();
                }),
                card(p, L::Thermometer, "Temperature Unit", Some("Applies to Sensors, Battery & Weather."), dropdown("sa-temp-unit", p, s.temp_unit_fahrenheit, vec![(false, "Celsius (°C)".into()), (true, "Fahrenheit (°F)".into())], |st, v| st.temp_unit_fahrenheit = v)),
            ]));

            let adv_open = advanced_open.contains(&AdvKey::TelemetryModules);
            out.push(accordion_toggle_card(
                "sa-adv-tele",
                p,
                AdvKey::TelemetryModules,
                adv_open,
                "Telemetry Modules, Mixer & Quick Shell Tools",
                "Toggle DND, per-app mixer mute, GPU fan, fixed drives, End Task, network speed, snap actions & timers.",
                view,
            ));
            if adv_open {
                out.extend(bento_pairs(vec![
                    bento_sw("sa-idle-sysmon-power", p, L::Gauge, "EasyStats in Idle Pill", "Show EasyStats trigger in unhovered Top Pill.", tp.show_sysmon_in_idle, |st, v| st.dock_top_pill.show_sysmon_in_idle = v),
                    bento_sw("sa-dnd", p, L::BellOff, "Do Not Disturb (DND)", "Silence badge notifications on EasyBar and Control Centre.", s.dock_dnd, |st, v| st.dock_dnd = v),
                    bento_sw("sa-mixer-mute", p, L::VolumeX, "Per-App Mixer Mute", "Mute toggles & device switcher in Control Centre.", s.dock_mixer_mute, |st, v| st.dock_mixer_mute = v),
                    bento_sw("sa-sysmon-fan", p, L::Fan, "GPU Fan % Readout", "Show NVIDIA GPU fan telemetry in Sensors.", s.dock_sysmon_gpu_fan, |st, v| st.dock_sysmon_gpu_fan = v),
                    bento_sw("sa-sysmon-end", p, L::X, "Process End Task Button", "Terminate heavy CPU/RAM tasks from EasyStats.", s.dock_sysmon_end_task, |st, v| st.dock_sysmon_end_task = v),
                    bento_sw("sa-sysmon-net", p, L::Wifi, "Live Network Throughput", "Show Rx/Tx speeds in EasyStats and EasyBar.", s.dock_sysmon_net_speed, |st, v| st.dock_sysmon_net_speed = v),
                    bento_sw("sa-media-scrub", p, L::Play, "Media Timeline & EQ", "Interactive timeline seek & EQ presets in Now Playing.", s.dock_media_scrub, |st, v| st.dock_media_scrub = v),
                    bento_sw("sa-win-snap", p, L::Maximize2, "Quick Window Snap Actions", "Add Left/Right/Maximize/Minimize to app menus.", s.dock_win_snap_actions, |st, v| st.dock_win_snap_actions = v),
                    bento_sw("sa-cal-timer", p, L::Timer, "Calendar Focus Timer", "Built-in Focus / Pomodoro timer in Calendar flyout.", s.dock_cal_timer, |st, v| st.dock_cal_timer = v),
                    bento_sw("sa-scroll-vol", p, L::Volume2, "Scroll App Icon Volume", "Scroll wheel over dock icons adjusts app volume.", s.dock_scroll_volume, |st, v| st.dock_scroll_volume = v),
                    bento_sw("sa-show-desk", p, L::Monitor, "Show Desktop Strip", "Quick Show Desktop click zone at bar end.", s.dock_show_desktop, |st, v| st.dock_show_desktop = v),
                    bento_sw("sa-start-rec", p, L::Sparkles, "Start Recommended Files", "Include recent documents in Start & Search.", s.dock_start_recommended, |st, v| st.dock_start_recommended = v),
                ]));
            }
            out
        }
        Category::SystemAndHelp => {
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
                    "Start EasyShell at Windows Startup",
                    Some("Registers an instant LogonTrigger task — bypasses Windows Explorer's startup delay cleanly."),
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
                bento_sw("sa-hide-tb", p, L::EyeOff, "Hide Windows Taskbar", "Hide native taskbar while EasyShell runs.", s.shell_hide_taskbar, |st, v| st.shell_hide_taskbar = v),
                bento_sw("sa-all-mons", p, L::Monitor, "Show on All Monitors", "Display EasyShell across every connected screen.", s.dock_all_monitors, |st, v| st.dock_all_monitors = v),
                bento_sw("sa-autohide", p, L::ArrowDownToLine, "Auto-Hide (Classic Mode)", "Tuck classic dock automatically when idle.", s.dock_autohide, |st, v| st.dock_autohide = v),
                bento_sw("sa-reserve", p, L::Maximize, "Reserve Screen Space (Classic)", "Keep maximized windows clear of classic dock.", s.dock_reserve, |st, v| st.dock_reserve = v),
            ]));
            out.push(card(
                p,
                L::RotateCcw,
                "Emergency Restore Windows Taskbar",
                Some("Immediately reveal Windows taskbar, restore screen work areas, and clear Explorer auto-hide flags."),
                button("sa-restore-taskbar-btn", p, "Restore Now", |_, _| crate::shell::taskbar_hide::emergency_restore_now()),
            ));

            let adv_open = advanced_open.contains(&AdvKey::MotionSprings);
            out.push(accordion_toggle_card(
                "sa-adv-motion",
                p,
                AdvKey::MotionSprings,
                adv_open,
                "Motion and Reset",
                "Tune transition durations, hover speed, or restore EasyShell defaults.",
                view.clone(),
            ));
            if adv_open {
                out.push(card(p, L::Zap, "Motion Mode", Some("Control hover and spring animations globally."), dropdown("sa-anim", p, s.animations, vec![(AnimPref::System, "System".into()), (AnimPref::On, "On".into()), (AnimPref::Off, "Off".into())], |st, v| st.animations = v)));
                out.push(live_slider_row(p, 18, L::Zap, "Expand Spring Speed", "Spring speed opening Edge Panel / Top Pill.", format!("{} ms", mot.expand_ms.clamp(160, 600)), exp_pos, 22, 5, Rc::new(|cx| ((cx.global::<Settings>().dock_motion.expand_ms.clamp(160, 600) - 160) / 20) as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_motion.expand_ms = u32::from(pos) * 20 + 160)), cx));
                out.push(live_slider_row(p, 19, L::Zap, "Collapse Spring Speed", "Critically damped closing spring speed.", format!("{} ms", mot.collapse_ms.clamp(140, 500)), col_pos, 18, 5, Rc::new(|cx| ((cx.global::<Settings>().dock_motion.collapse_ms.clamp(140, 500) - 140) / 20) as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_motion.collapse_ms = u32::from(pos) * 20 + 140)), cx));
                out.push(live_slider_row(p, 20, L::Activity, "Spring Bounce", "0% = crisp critically damped motion; 10–25% = organic overshoot.", if mot.spring_bounce_pct == 0 { "Smooth (0%)".into() } else { format!("{}%", mot.spring_bounce_pct.min(25)) }, bnc_pos, 5, 1, Rc::new(|cx| (cx.global::<Settings>().dock_motion.spring_bounce_pct.min(25) / 5) as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_motion.spring_bounce_pct = (pos * 5).min(25))), cx));
                out.push(live_slider_row(p, 21, L::SlidersHorizontal, "Icon Hover Speed", "Smooth bar hover & icon zoom interpolation speed.", format!("{} ms", mot.hover_ms.clamp(80, 360)), hov_pos, 14, 3, Rc::new(|cx| ((cx.global::<Settings>().dock_motion.hover_ms.clamp(80, 360) - 80) / 20) as u8), Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_motion.hover_ms = u32::from(pos) * 20 + 80)), cx));
                let asking = view.upgrade().is_some_and(|e| e.read(cx).reset_armed);
                let v = view.clone();
                let reset = button("sa-reset-defaults", p, if asking { "Click again to reset" } else { "Reset Defaults" }, move |_, cx| {
                    let Some(hub) = v.upgrade() else { return };
                    let confirmed = hub.update(cx, |me, cx| {
                        cx.notify();
                        me.reset_armed = !me.reset_armed;
                        !me.reset_armed
                    });
                    if confirmed {
                        reset_looks(cx);
                    }
                });
                let undo = before_reset_path().is_some_and(|path| path.exists()).then(|| button("sa-reset-undo", p, "Undo Last Reset", |_, cx| undo_reset(cx)));
                out.push(
                    shell(p)
                        .child(card_body(
                            p,
                            L::RotateCcw,
                            "Reset EasyShell Settings".into(),
                            Some("Put theme, layout, widgets, hot corners and motion back to defaults. Weather city, calendar link and pins stay.".into()),
                            Some(h_flex().gap_2().child(reset).children(undo).into_any_element()),
                        ))
                        .into_any_element(),
                );
            }

            let guide = |icon: L, title: &'static str, body: &'static str| {
                v_flex()
                    .size_full()
                    .p_3p5()
                    .gap_1p5()
                    .rounded(px(12.))
                    .bg(p.card_bg)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Icon::new(icon).size(px(14.)).text_color(p.accent))
                            .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(p.text).child(title)),
                    )
                    .child(div().text_xs().text_color(p.text_secondary).child(body))
                    .into_any_element()
            };
            out.push(section(p, "EASY GUIDE (v1.0.10-beta)"));
            out.extend(bento_pairs(vec![
                guide(L::Zap, "EasyPower 3-Way Mode", "Click EasyBar Power to cycle Balanced -> Best Performance -> Best Power Efficiency cleanly using Windows power overlays."),
                guide(L::LayoutGrid, "EasyWidgets Drag & Snap", "Drag a pinned EasyWidget to move it; it snaps to screen edges and neighbours (hold Alt for free placement). Click it for more, right-click for size, settings and remove."),
                guide(L::Music, "EasyPlay Active Pill", "The EasyBar media pill appears automatically only while audio is actively playing (with 1.5s switch grace)."),
                guide(L::FolderOpen, "EasyPocket Copy-Out Shelf", "Drop files into EasyPocket to stage across windows, then drag any file (or Drag All) into any folder to copy—originals stay safe."),
                guide(L::Scissors, "EasySnip & OCR", "Click EasySnip on EasyBar for a subtle-outline capture overlay with Copy, Windows OCR text extraction, Save PNG, and hex eyedropper."),
                guide(L::Copy, "EasyClip (Windows Clipboard)", "Click EasyClip on EasyBar for what you copied: search, pin and copy again. Kept in memory only; Win+V is one click away."),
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
                self.active_preset,
                &self.advanced_open,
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
                        .text_size(px(11.0))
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
                    .h(px(38.))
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
                            .w(px(26.))
                            .h(px(26.))
                            .rounded(px(7.))
                            .bg(if selected { p.content_bg } else { transparent_black() })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(cat.icon()).size(px(14.5)).text_color(if selected { p.accent } else { p.text_secondary })),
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
        let has_snapshot = self.saved_snapshot.is_some();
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
            .when(settings::save_failed(), |d| {
                d.child(
                    div()
                        .id("sa-save-failed")
                        .w_full()
                        .px_4()
                        .py_2()
                        .bg(rgb(0xB3271A))
                        .text_color(gpui_kit::white())
                        .text_xs()
                        .child("The last change could not be saved. Check that the EasyDock folder in AppData is not read-only; it is tried again with your next change."),
                )
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    // Left Studio Sidebar Rail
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
                                                    .child(div().text_size(px(11.0)).text_color(p.text_secondary).child(format!("{} · v{}", if dock_on { "Active" } else { "Paused" }, env!("CARGO_PKG_VERSION")))),
                                            ),
                                    ),
                            )
                            .child(search_bar)
                            .child(v_flex().id("sa-nav-rail").flex_1().min_h_0().overflow_y_scroll().gap_1().children(nav_elements))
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
                                    )
                                    .child(
                                        h_flex()
                                            .id("sa-copy-diagnostics")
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
                                            .child(Icon::new(L::Copy).size(px(12.5)).text_color(p.text_secondary))
                                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(p.text).child(diagnostics_label()))
                                            .on_click(|_, _, cx| copy_diagnostics(cx)),
                                    ),
                            ),
                    )
                    // Main Cockpit Pane
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(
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
                                                    .child(div().text_lg().font_weight(FontWeight::BOLD).text_color(p.text).child(if searching { format!("Search: \"{}\"", self.search_query.trim()) } else { active.title().into() }))
                                                    .child(div().text_xs().text_color(p.text_secondary).overflow_hidden().whitespace_nowrap().text_ellipsis().child(if searching { format!("{} live setting(s) matched", search_cards.len()) } else { active.subtitle().into() })),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_shrink_0()
                                            .gap_2()
                                            .items_center()
                                            .when(has_snapshot, |d| {
                                                let v = view_weak.clone();
                                                d.child(status_chip("sa-q-restore", L::RotateCcw, "Safe Restore", true).on_click(move |_, _, cx| {
                                                    let snap = v.upgrade().and_then(|ent| ent.update(cx, |me, _| me.saved_snapshot.take()));
                                                    if let Some(prev) = snap {
                                                        if let Some(ent) = v.upgrade() {
                                                            let _ = ent.update(cx, |me, _| me.active_preset = None);
                                                        }
                                                        settings::update(cx, |st| *st = prev);
                                                    }
                                                }))
                                            })
                                            .when(!has_snapshot, |d| {
                                                let v = view_weak.clone();
                                                d.child(status_chip("sa-q-snap", L::ShieldCheck, "Save Point", false).on_click(move |_, _, cx| {
                                                    let cur = cx.global::<Settings>().clone();
                                                    if let Some(ent) = v.upgrade() {
                                                        let _ = ent.update(cx, |me, cx| {
                                                            me.saved_snapshot = Some(cur);
                                                            cx.notify();
                                                        });
                                                    }
                                                }))
                                            })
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
                                                            rf_win::dock::sysmon::set_conservation(target).unwrap_or_else(|_| rf_win::dock::sysmon::query_conservation())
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
                                                            .child("No matching settings found. Try \"preset\", \"snow\", \"easybar\", \"80%\", \"power\", or \"startup\"."),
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

#[cfg(test)]
mod tests {
    use super::{HubPreset, apply_preset, apply_shell_theme, matches_preset};
    use crate::settings::{AnimPref, BackdropPref, DockLayoutMode, Settings, ThemePref};

    #[test]
    fn studio_presets_configure_coherent_shell_states() {
        let mut s = Settings::default();
        apply_preset(&mut s, HubPreset::MacSequoia);
        assert!(matches_preset(&s, HubPreset::MacSequoia));
        assert_eq!(s.dock_widgets.mac_drawer_mask, 0x3F);

        apply_preset(&mut s, HubPreset::WinMinimal);
        assert!(matches_preset(&s, HubPreset::WinMinimal));
        assert_eq!(s.dock_layout_mode, DockLayoutMode::Classic);

        apply_preset(&mut s, HubPreset::DevPro);
        assert!(matches_preset(&s, HubPreset::DevPro));
        assert!(s.dock_top_pill.bar_show_stats_numbers && s.dock_top_pill.bar_show_quick_snip);

        apply_preset(&mut s, HubPreset::BatterySaver);
        assert!(matches_preset(&s, HubPreset::BatterySaver));
        assert_eq!((s.dock_opaque, s.animations, s.seasonal_decor), (true, AnimPref::Off, false));
        assert_ne!(s.dock_theme, ThemePref::Light);

        apply_shell_theme(&mut s, ThemePref::Light);
        assert_eq!((s.dock_theme, s.theme, s.dock_opaque, s.dock_top_pill.menu_bar_theme), (ThemePref::Light, ThemePref::Light, false, None));
        apply_shell_theme(&mut s, ThemePref::Black);
        assert_eq!((s.dock_theme, s.theme, s.dock_opaque, s.backdrop), (ThemePref::Black, ThemePref::Black, true, BackdropPref::Solid));
    }
}

#[cfg(test)]
mod reset_tests {
    use super::{Settings, copy_looks};

    #[test]
    fn a_reset_puts_the_looks_back_keeps_what_was_typed_and_can_be_undone() {
        let mine = Settings { dock_corner_radius: 8, dock_weather_city: "Lahore".into(), translucent_opacity: 0.7, ..Settings::default() };
        let mut now = mine.clone();
        copy_looks(&mut now, &Settings::default());
        assert_eq!(now.dock_corner_radius, Settings::default().dock_corner_radius);
        assert_eq!(now.translucent_opacity, Settings::default().translucent_opacity);
        assert_eq!(now.dock_weather_city, "Lahore");
        copy_looks(&mut now, &mine);
        assert_eq!(now.dock_corner_radius, 8);
    }
}
