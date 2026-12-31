//! EasySpace Hub (`EasySpaceHub.exe`): User-first cockpit for presets, interactive live bar/desktop previews,
//! Mac Sonoma/Sequoia widgets, safe restore points, and power telemetry.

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
    SliderSpec, bento_pairs, bento_sw, button, card, dropdown, hg_focus, pill_tag, section, shell, slider_dragged, slider_for,
    switch,
};
use crate::theme::{self, Palette};
use crate::t;
use crate::settings::HotCornerAction;

mod pages;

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

    pub fn badge(self) -> &'static str {
        match self {
            HubPreset::MacSequoia => t!("Cam · EasyBar"),
            HubPreset::WinMinimal => t!("3 adalı klasik"),
            HubPreset::DevPro => t!("EasyStats · Koyu"),
            HubPreset::BatterySaver => t!("Az güç · Net"),
        }
    }

    pub fn desc(self) -> &'static str {
        match self {
            HubPreset::MacSequoia => t!("Kenardan kenara sıvı cam EasyBar, canlı EasyPlay hapı, EasyWeather ve 6 EasyWidgets'in tümü."),
            HubPreset::WinMinimal => t!("Altta sade, yüzen akrilik EasyDock; hafif büyütme efekti ve derli toplu durum simgeleri."),
            HubPreset::DevPro => t!("EasyStats ölçerleri, sayısal CPU/RAM/sıcaklık/watt değerleri, GPU fanı ve yerleştirme araçları olan koyu çalışma alanı."),
            HubPreset::BatterySaver => t!("Saydamlık yükü yok, net karşıtlık; en uzun pil için animasyonlar ve kar efekti kapalı."),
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
        (ThemePref::System, t!("Sistem").into()),
        (ThemePref::Light, t!("Açık tema").into()),
        (ThemePref::Dark, t!("Koyu").into()),
        (ThemePref::Black, t!("Siyah (OLED)").into()),
        (ThemePref::Emperor, t!("Emperor (beyaz ve altın)").into()),
        (ThemePref::EmperorDark, t!("Emperor Dark (obsidyen ve altın)").into()),
        (ThemePref::Translucent, t!("Yarı saydam cam").into()),
        (ThemePref::Acrylic, t!("Buzlu akrilik").into()),
    ]
}

fn bar_theme_options() -> Vec<(Option<ThemePref>, String)> {
    let mut out = vec![(None, t!("Kabuk temasını izle").into())];
    for (t, lbl) in theme_options() {
        out.push((Some(t), lbl));
    }
    out
}

fn app_logo_image() -> Option<std::sync::Arc<gpui::RenderImage>> {
    static LOGO: std::sync::OnceLock<Option<std::sync::Arc<gpui::RenderImage>>> = std::sync::OnceLock::new();
    LOGO.get_or_init(|| {
        let bytes = include_bytes!("../../../assests/EasyShell.png");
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
pub enum HubTab {
    Overview,
    LookAndLayout,
    Features,
    System,
}

impl HubTab {
    const ALL: [HubTab; 4] = [HubTab::Overview, HubTab::LookAndLayout, HubTab::Features, HubTab::System];

    fn title(self) -> &'static str {
        match self {
            HubTab::Overview => "Overview",
            HubTab::LookAndLayout => "Look & Layout",
            HubTab::Features => "Features",
            HubTab::System => "System",
        }
    }

    fn icon(self) -> L {
        match self {
            HubTab::Overview => L::AppWindow,
            HubTab::LookAndLayout => L::Palette,
            HubTab::Features => L::Sparkles,
            HubTab::System => L::Settings,
        }
    }

    fn subtabs(self) -> &'static [Category] {
        match self {
            HubTab::Overview => &[Category::Home],
            HubTab::LookAndLayout => &[Category::Appearance, Category::BarAndDock, Category::Dock],
            HubTab::Features => &[Category::Start, Category::Widgets, Category::Notifications],
            HubTab::System => &[Category::Corners, Category::Power, Category::System],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Home,
    Appearance,
    BarAndDock,
    Dock,
    Start,
    Widgets,
    Corners,
    Notifications,
    Power,
    System,
}

impl Category {
    const ALL: [Category; 10] = [
        Category::Home,
        Category::Appearance,
        Category::BarAndDock,
        Category::Dock,
        Category::Start,
        Category::Widgets,
        Category::Corners,
        Category::Notifications,
        Category::Power,
        Category::System,
    ];

    fn tab(self) -> HubTab {
        match self {
            Category::Home => HubTab::Overview,
            Category::Appearance | Category::BarAndDock | Category::Dock => HubTab::LookAndLayout,
            Category::Start | Category::Widgets | Category::Notifications => HubTab::Features,
            Category::Corners | Category::Power | Category::System => HubTab::System,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Category::Home => t!("Ana sayfa"),
            Category::Appearance => t!("Görünüm"),
            Category::BarAndDock => "Bar & EasyIsland",
            Category::Dock => t!("Dock ve kenar paneli"),
            Category::Start => t!("Başlat ve arama"),
            Category::Widgets => t!("Araçlar"),
            Category::Corners => t!("Kısayollar ve köşeler"),
            Category::Notifications => t!("Bildirimler ve ses"),
            Category::Power => t!("Güç ve istatistikler"),
            Category::System => t!("Sistem"),
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Category::Home => t!("Kabuğun durumu ve hazır düzenler"),
            Category::Appearance => t!("Tema, malzeme, dil ve hareket"),
            Category::BarAndDock => "EasyBar & Dynamic Island (Media, Timers, Usage, Alerts)",
            Category::Dock => t!("Dock ve kenardaki uygulama paneli"),
            Category::Start => t!("EasyStart ve arama"),
            Category::Widgets => t!("Masaüstü araçları, hava durumu ve takvim"),
            Category::Corners => t!("Alt+Tab, Windows tuşu ve ekran köşeleri"),
            Category::Notifications => t!("Rahatsız etme ve ses"),
            Category::Power => t!("Pil, uyanık tutma ve EasyStats"),
            Category::System => t!("Başlangıç, görev çubuğu ve sıfırlama"),
        }
    }

    fn icon(self) -> L {
        match self {
            Category::Home => L::AppWindow,
            Category::Appearance => L::Palette,
            Category::BarAndDock => L::PanelTop,
            Category::Dock => L::PanelBottom,
            Category::Start => L::LayoutGrid,
            Category::Widgets => L::Sparkles,
            Category::Corners => L::Command,
            Category::Notifications => L::Bell,
            Category::Power => L::Gauge,
            Category::System => L::Settings,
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
        ("sa-bar-c-start", "EasyStart", L::LayoutGrid, t!("EasyStart ızgarası"), t!("EasyBar'ın solunda EasyStart menü düğmesini göster."), "easybar start grid left", |t| t.bar_show_start, |s, v| s.dock_top_pill.bar_show_start = v),
        ("sa-bar-c-brand", "EasyHub", L::AppWindow, "EasySpace Hub", t!("EasyBar'da kalın EasyShell Hub kısayolunu göster."), "easybar easyshell brand title left", |t| t.bar_show_brand, |s, v| s.dock_top_pill.bar_show_brand = v),
        ("sa-bar-c-search", "EasySearch", L::Search, t!("EasySearch düğmesi"), t!("EasyBar'ın solunda hızlı EasySearch düğmesini göster."), "easybar search button left easysearch", |t| t.bar_show_search, |s, v| s.dock_top_pill.bar_show_search = v),
        ("sa-bar-app", "EasyApp", L::AppWindow, t!("EasyApp başlığı"), t!("Etkin uygulamanın adını ve hızlı pencere yerleştirme menüsünü göster."), "easybar active app name window menu", |t| t.bar_show_app_name, |s, v| s.dock_top_pill.bar_show_app_name = v),
        ("sa-bar-media", "EasyPlay", L::Music, t!("EasyPlay medya"), t!("Yalnız bir şey çalarken ortada EasyPlay hapı ve kartı."), "easybar now playing media easyplay", |t| t.bar_show_media, |s, v| s.dock_top_pill.bar_show_media = v),
        ("sa-bar-pwr", "EasyPower", L::Zap, t!("EasyPower düğmesi"), t!("EasyBar'da tek tıkla Dengeli <-> Performans düğmesi."), "easybar power balanced performance easypower", |t| t.bar_show_power_cycler, |s, v| s.dock_top_pill.bar_show_power_cycler = v),
        ("sa-bar-c-cpu", "EasyCPU", L::Activity, t!("EasyCPU ölçeri"), t!("Canlı CPU ölçerini ve EasyStats grafik simgesini göster."), "easybar stats cpu icon easystats", |t| t.bar_show_stats_cpu, |s, v| s.dock_top_pill.bar_show_stats_cpu = v),
        ("sa-bar-c-mem", "EasyRAM", L::HardDrive, t!("EasyRAM ölçeri"), t!("Canlı RAM doluluk ölçerini ve simgesini göster."), "easybar stats memory ram icon", |t| t.bar_show_stats_mem, |s, v| s.dock_top_pill.bar_show_stats_mem = v),
        ("sa-bar-c-sens", "EasyTemp", L::Thermometer, t!("EasyTemp simgesi"), t!("Sıcaklık ve fan göstergesi düğmesini göster."), "easybar stats sensors temp icon", |t| t.bar_show_stats_sensors, |s, v| s.dock_top_pill.bar_show_stats_sensors = v),
        ("sa-bar-c-bat", "EasyBat", L::BatteryCharging, t!("EasyBattery simgesi"), t!("EasyBattery göstergesini, yüzdesini ve durum yazısını göster."), "easybar stats battery power icon easybattery", |t| t.bar_show_stats_battery, |s, v| s.dock_top_pill.bar_show_stats_battery = v),
        ("sa-bar-stats-num", "Stats#", L::Gauge, t!("Sayısal değerler"), t!("Ölçerlerin yanında % / W / ° sayılarını göster."), "easybar live stats numbers", |t| t.bar_show_stats_numbers, |s, v| s.dock_top_pill.bar_show_stats_numbers = v),
        ("sa-bar-weather", "EasyWeather", L::Sun, t!("EasyWeather hapı"), t!("Çubukta sıcaklık ve tahmin hapı."), "easybar weather temperature chip easyweather", |t| t.bar_show_weather, |s, v| s.dock_top_pill.bar_show_weather = v),
        ("sa-bar-privacy", "EasyPrivacy", L::Mic, t!("EasyPrivacy noktası"), t!("Mikrofon veya kamera kayıttayken uyarı noktası."), "easybar privacy mic camera indicator easyprivacy", |t| t.bar_show_privacy, |s, v| s.dock_top_pill.bar_show_privacy = v),
        ("sa-bar-c-snip", "EasySnip", L::Scissors, "EasySnip", t!("Tek tıkla EasySnip ekran görüntüsü, OCR ve damlalık."), "easybar quick snip screenshot easysnip", |t| t.bar_show_quick_snip, |s, v| s.dock_top_pill.bar_show_quick_snip = v),
        ("sa-bar-c-clip", "EasyClip", L::Copy, "EasyClip", t!("Kopyaladıklarınız: arayın, sabitleyin, yeniden kopyalayın. Yalnız bellekte tutulur."), "easybar clipboard history win+v easyclip", |t| t.bar_show_quick_clip, |s, v| s.dock_top_pill.bar_show_quick_clip = v),
        ("sa-bar-c-widgets", "Widgets", L::LayoutGrid, "Widgets", "Show the Widgets button on EasyBar.", "easybar widgets drawer", |t| t.bar_show_widgets, |s, v| s.dock_top_pill.bar_show_widgets = v),
        ("sa-bar-c-pocket", "EasyPocket", L::FolderOpen, "EasyPocket", t!("Tek tıkla açılan sürükle bırak rafı."), "easybar pocket drop shelf easypocket", |t| t.bar_show_quick_pocket, |s, v| s.dock_top_pill.bar_show_quick_pocket = v),
        ("sa-bar-c-spaces", "EasySpaces", L::Monitor, "EasySpaces", t!("Sanal masaüstü değiştirici (birden çok masaüstü varsa)."), "easybar virtual desktop spaces easyspaces", |t| t.bar_show_quick_spaces, |s, v| s.dock_top_pill.bar_show_quick_spaces = v),
        ("sa-bar-c-note", "EasyNote", L::StickyNote, "EasyNote", t!("Tek tıkla açılan hızlı not defteri."), "easybar note scratchpad easynote", |t| t.bar_show_quick_note, |s, v| s.dock_top_pill.bar_show_quick_note = v),
        ("sa-bar-c-dark", "EasyTheme", L::Moon, t!("EasyTheme anahtarı"), t!("Çubuktan tek tıkla Windows koyu/açık tema."), "easybar quick dark light toggle easytheme", |t| t.bar_show_quick_dark, |s, v| s.dock_top_pill.bar_show_quick_dark = v),
        ("sa-bar-c-awake", "EasyAwake", L::Coffee, "EasyAwake", t!("Ekranı uyanık tutma (kahve) düğmesini göster."), "easybar easyawake coffee icon", |t| t.bar_show_awake, |s, v| s.dock_top_pill.bar_show_awake = v),
        ("sa-bar-c-tray", "EasyTray", L::ChevronUp, "EasyTray", t!("Windows tepsi simgelerini ve taşma okunu göster."), "easybar system tray icons easytray", |t| t.bar_show_tray, |s, v| s.dock_top_pill.bar_show_tray = v),
        ("sa-bar-c-status", "EasyStatus", L::Wifi, t!("EasyStatus simgeleri"), t!("Wi-Fi, Bluetooth, ses, dil ve Denetim Merkezi."), "easybar wifi volume battery status easystatus", |t| t.bar_show_status_icons, |s, v| s.dock_top_pill.bar_show_status_icons = v),
        ("sa-bar-c-clock", "EasyClock", L::Clock, "EasyClock", t!("Sabit genişlikte tarih ve saat."), "easybar clock time date easyclock", |t| t.bar_show_clock, |s, v| s.dock_top_pill.bar_show_clock = v),
        ("sa-bar-c-bell", "EasyBell", L::Bell, "EasyNotifications", t!("Bildirim Merkezi çekmecesi ve EasyWidgets."), "easybar bell notifications dnd easybell", |t| t.bar_show_bell, |s, v| s.dock_top_pill.bar_show_bell = v),
    ]
}

fn swatch_colors(t: Option<ThemePref>) -> (u32, u32, u32, &'static str, &'static str) {
    match t {
        None => (0x252B3B, 0x38BDF8, 0x64748B, t!("Kabuğu izle"), t!("Dock'un temasını ve malzemesini alır")),
        Some(ThemePref::System) => (0x2A3244, 0x60CDFF, 0x94A3B8, t!("Sistem"), t!("Uyarlanan sıvı cam")),
        Some(ThemePref::Light) => (0xF5F5F7, 0x0066CC, 0xCBD5E1, t!("Açık tema"), t!("Parlak gün ışığı tonu")),
        Some(ThemePref::Dark) => (0x18181E, 0x60CDFF, 0x3F3F46, t!("Koyu"), t!("Koyu füme cam")),
        Some(ThemePref::Black) => (0x000000, 0xFFFFFF, 0x27272A, t!("Siyah (OLED)"), t!("Saf #000000 karşıtlığı")),
        Some(ThemePref::Translucent) => (0x161B26, 0x7DD3FC, 0x94A3B8, t!("Yarı saydam"), t!("Düz, arkayı gösteren ton")),
        Some(ThemePref::Acrylic) => (0x1E2430, 0xA5B4FC, 0x64748B, t!("Akrilik"), t!("Yoğun buzlu bulanıklık")),
        Some(ThemePref::Emperor) => (0xFFFFFF, 0xD4AF37, 0xD4AF37, "Emperor", t!("Saf beyaz ve kraliyet altını")),
        Some(ThemePref::EmperorDark) => (0x09090B, 0xD4AF37, 0xD4AF37, "Emperor Dark", t!("Obsidyen ve kraliyet altını")),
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
        .tab_index(0)
        .focus_visible(|st| st.border_color(p.accent))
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
            .tab_index(0)
            .focus_visible(|st| st.border_color(p.accent))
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
        (Surface::Glass, t!("Sıvı cam")),
        (Surface::Translucent, t!("Yarı saydam")),
        (Surface::Acrylic, t!("Akrilik")),
        (Surface::Solid, t!("Opak yüzey")),
        (Surface::Emperor, t!("Emperor altını")),
        (Surface::EmperorDark, t!("Obsidyen altını")),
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
            .tab_index(0)
            .focus_visible(|st| st.border_color(p.text))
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

/// What the last "Check for updates" found (11.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Update {
    NotAsked,
    Asking,
    Latest,
    /// The newer release's tag.
    New(String),
    Failed,
}

const RELEASES_API: &str = "https://api.github.com/repos/Ummad-mk/EasySpace/releases?per_page=1";
const RELEASES_PAGE: &str = "https://github.com/Ummad-mk/EasySpace/releases";

/// "v1.0.11-beta" against "1.0.10-beta": by the numbers, one after another.
fn is_newer(tag: &str, current: &str) -> bool {
    let numbers = |v: &str| v.trim_start_matches('v').split('-').next().unwrap_or_default().split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>();
    numbers(tag) > numbers(current)
}

/// The settings as a file to carry elsewhere. The calendar's address is a secret and stays.
fn exported(s: &Settings) -> Result<String, String> {
    let mut s = s.clone();
    s.dock_calendar_url.clear();
    toml::to_string_pretty(&s).map_err(|e| e.to_string())
}

/// A file's settings over the ones now: the calendar link and the window stay when the file has none.
fn imported(text: &str, now: &Settings) -> Result<Settings, String> {
    let mut s = Settings::from_toml(text)?;
    if s.dock_calendar_url.is_empty() {
        s.dock_calendar_url = now.dock_calendar_url.clone();
    }
    (s.hub_width, s.hub_height) = (now.hub_width, now.hub_height);
    Ok(s)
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
    city_input: Entity<InputState>,
    calendar_input: Entity<InputState>,
    github_input: Entity<InputState>,
    /// `None` until it has been asked.
    dock_running: Option<bool>,
    last_wake: Option<String>,
    last_panic: Option<String>,
    update: Update,
    /// What the last export or import said.
    file_note: String,
    /// The window's size now, saved when the Hub closes.
    size: (u32, u32),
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
        let st = cx.global::<Settings>();
        let (city, calendar, gh_user) = (
            st.dock_weather_city.clone(),
            st.dock_calendar_url.clone(),
            st.island_github_username.clone().unwrap_or_default(),
        );
        let city_input = cx.new(|cx| InputState::new(window, cx).default_value(city).placeholder(t!("Şehir adı")));
        let calendar_input = cx.new(|cx| InputState::new(window, cx).default_value(calendar).placeholder("https://…/basic.ics"));
        let github_input = cx.new(|cx| InputState::new(window, cx).default_value(gh_user).placeholder("GitHub username (e.g. octocat)"));
        // Enter or leaving the box keeps what was typed
        let mut subs = vec![sub];
        for (idx, (input, set)) in [
            (&city_input, (|st: &mut Settings, v: String| st.dock_weather_city = v) as fn(&mut Settings, String)),
            (&calendar_input, |st, v| st.dock_calendar_url = v),
            (&github_input, |st, v| {
                let t = v.trim().trim_start_matches('@').to_string();
                st.island_github_username = if t.is_empty() { None } else { Some(t) };
            }),
        ]
        .into_iter()
        .enumerate()
        {
            subs.push(cx.subscribe(input, move |_, state, ev: &InputEvent, cx| {
                let save = match idx {
                    2 => matches!(ev, InputEvent::Change | InputEvent::PressEnter { .. } | InputEvent::Blur),
                    _ => matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur),
                };
                if save {
                    let typed = state.read(cx).value().trim().to_string();
                    settings::update(cx, |st| set(st, typed));
                    if idx == 2 && matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        crate::dock::easy_island::refresh_github(true, cx);
                    }
                }
            }));
        }
        subs.push(cx.observe_window_bounds(window, |this: &mut Self, window, _| {
            if !window.is_maximized() {
                let b = window.bounds();
                this.size = (f32::from(b.size.width) as u32, f32::from(b.size.height) as u32);
            }
        }));
        cx.on_release(|this: &mut Self, cx| {
            let (w, h) = this.size;
            if w > 0 {
                settings::update(cx, |st| (st.hub_width, st.hub_height) = (w, h));
            }
        })
        .detach();
        let mut this = Self {
            category: Category::Home,
            scroll: ScrollHandle::new(),
            search_input,
            search_query: String::new(),
            _subs: subs,
            run_at_startup: rf_win::startup::autostart::is_enabled(),
            conservation: rf_win::dock::sysmon::ConservationState::default(),
            saved_snapshot: None,
            reset_armed: false,
            active_preset: None,
            city_input,
            calendar_input,
            github_input,
            dock_running: None,
            last_wake: None,
            last_panic: None,
            update: Update::NotAsked,
            file_note: String::new(),
            size: (0, 0),
        };
        this.look_at_the_shell(cx);
        this
    }

    /// Whether the dock runs, and the last wake and crash in its log (read off the UI thread).
    fn look_at_the_shell(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let (running, (wake, panic)) = cx.background_executor().spawn(async { (crate::dock::control::is_running(), crate::logfile::last_seen()) }).await;
            let _ = this.update(cx, |me, cx| {
                me.dock_running = Some(running);
                me.last_wake = wake;
                me.last_panic = panic;
                cx.notify();
            });
        })
        .detach();
    }

    fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        self.update = Update::Asking;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async {
                    let body = rf_win::weather::http_get(RELEASES_API, 10_000).ok()?;
                    let list: serde_json::Value = serde_json::from_str(&body).ok()?;
                    list.get(0)?.get("tag_name")?.as_str().map(str::to_string)
                })
                .await;
            let _ = this.update(cx, |me, cx| {
                me.update = match found {
                    Some(tag) if is_newer(&tag, env!("CARGO_PKG_VERSION")) => Update::New(tag),
                    Some(_) => Update::Latest,
                    None => Update::Failed,
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn export_settings(&mut self, cx: &mut Context<Self>) {
        let home = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from).unwrap_or_default();
        let asked = cx.prompt_for_new_path(&home, Some("easyspace-settings.toml"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = asked.await else { return };
            let _ = this.update(cx, |me, cx| {
                let done = exported(cx.global::<Settings>()).and_then(|text| std::fs::write(&path, text).map_err(|e| e.to_string()));
                me.file_note = match done {
                    Ok(()) => t!("Ayarlar dışa aktarıldı").to_string(),
                    Err(e) => e,
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn import_settings(&mut self, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = asked.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |me, cx| {
                let done = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|text| imported(&text, cx.global::<Settings>()));
                me.file_note = match done {
                    Ok(new) => {
                        // (the way back, as after a preset)
                        me.saved_snapshot = Some(cx.global::<Settings>().clone());
                        settings::update(cx, |st| *st = new);
                        t!("Ayarlar içe aktarıldı").to_string()
                    }
                    Err(e) => t!("Dosya okunamadı: {why}").replace("{why}", &e),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_startup(&mut self, cx: &mut Context<Self>) {
        let target = !rf_win::startup::autostart::is_enabled();
        if let Err(err) = rf_win::startup::autostart::set_enabled(target) {
            log::warn!("easydock hub: failed to update Windows startup entry: {err}");
        }
        self.run_at_startup = rf_win::startup::autostart::is_enabled();
        cx.notify();
    }
}

/// When the report was last copied: the button says so for a moment.
static DIAGNOSTICS_COPIED: parking_lot::Mutex<Option<std::time::Instant>> = parking_lot::Mutex::new(None);
const COPIED_FOR: std::time::Duration = std::time::Duration::from_secs(2);

fn diagnostics_label() -> &'static str {
    if DIAGNOSTICS_COPIED.lock().is_some_and(|t| t.elapsed() < COPIED_FOR) { t!("Kopyalandı") } else { t!("Tanılamayı kopyala") }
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

/// The window's size: as it was left (or 1080x780), and never more than the screen holds beside a bar.
fn window_size(saved: (u32, u32), screen: Option<(f32, f32)>) -> (f32, f32) {
    let (w, h) = if saved.0 >= 780 && saved.1 >= 560 { (saved.0 as f32, saved.1 as f32) } else { (1080.0, 780.0) };
    match screen {
        Some((sw, sh)) => (w.min(sw - 40.0), h.min(sh - 80.0)),
        None => (w, h),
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
    let st = cx.global::<Settings>();
    let screen = cx.primary_display().map(|d| d.bounds().size);
    let (w, h) = window_size((st.hub_width, st.hub_height), screen.map(|s| (f32::from(s.width), f32::from(s.height))));
    let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("EasySpace Hub".into()),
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

impl Render for SettingsAppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window);
        let s = cx.global::<Settings>().clone();
        let active = self.category;
        let query_trimmed = self.search_query.trim().to_lowercase();
        let searching = !query_trimmed.is_empty();
        let (search_cards, matched, items) = {
            let ctx = pages::Ctx { p: &p, s: &s, hub: self, view: cx.entity().downgrade() };
            if searching {
                let matched = pages::matching(&pages::rows(), &query_trimmed).len();
                (pages::search(&query_trimmed, &ctx, cx), matched, Vec::new())
            } else {
                (Vec::new(), 0, pages::page(active, &ctx, cx))
            }
        };

        let active_tab = active.tab();
        let subtabs = active_tab.subtabs();
        let mut nav_elements: Vec<AnyElement> = Vec::new();
        for tab in HubTab::ALL {
            let selected = !searching && tab == active_tab;
            let first_cat = tab.subtabs()[0];
            nav_elements.push(
                h_flex()
                    .id(("sa-hub-tab", tab as usize))
                    .relative()
                    .w_full()
                    .h(px(42.))
                    .px_2p5()
                    .gap_2p5()
                    .items_center()
                    .rounded(px(10.))
                    .cursor_pointer()
                    .tab_index(0)
                    .border_1()
                    .border_color(transparent_black())
                    .focus_visible(|st| st.border_color(p.accent))
                    .when(selected, |d| {
                        d.bg(p.selection)
                            .border_1()
                            .border_color(p.selection_border)
                            .child(div().absolute().left(px(0.)).top(px(9.)).bottom(px(9.)).w(px(3.)).rounded_full().bg(p.accent))
                    })
                    .when(!selected, |d| d.hover(|st| st.bg(p.hover)))
                    .active(|st| st.opacity(0.76))
                    .child(
                        div()
                            .w(px(28.))
                            .h(px(28.))
                            .rounded(px(8.))
                            .bg(if selected { p.content_bg } else { transparent_black() })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(tab.icon()).size(px(15.5)).text_color(if selected { p.accent } else { p.text_secondary })),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(if selected { FontWeight::BOLD } else { FontWeight::SEMIBOLD })
                                    .text_color(if selected { p.text } else { p.text_secondary })
                                    .child(tab.title()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(p.text_tertiary)
                                    .truncate()
                                    .child(format!("{} sections", tab.subtabs().len())),
                            ),
                    )
                    .on_click(cx.listener(move |me, _, window, cx| {
                        if me.category.tab() != tab {
                            me.category = first_cat;
                        }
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
                .tab_index(0)
                .focus_visible(|st| st.border_color(p.accent))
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
            .on_key_down(|ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "tab" {
                    if ev.keystroke.modifiers.shift { window.focus_prev(cx) } else { window.focus_next(cx) }
                    cx.stop_propagation();
                }
            })
            .child(
                TitleBar::new().child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .children(logo_small.or_else(|| Some(Icon::new(L::PanelBottom).size(px(14.)).text_color(p.accent).into_any_element())))
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("EasySpace Hub")),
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
                        .child(t!("Son değişiklik kaydedilemedi. AppData içindeki EasyDock klasörünün salt okunur olmadığını denetleyin; sonraki değişiklikte yeniden denenir.")),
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
                                            .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(p.text).child("EasySpace"))
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(div().size(px(6.5)).rounded_full().bg(if dock_on { rgb(0x22C55E) } else { rgb(0x64748B) }))
                                                    .child(div().text_size(px(11.0)).text_color(p.text_secondary).child(format!("{} · v{}", if dock_on { t!("Etkin") } else { t!("Duraklatıldı") }, env!("CARGO_PKG_VERSION")))),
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
                                            .tab_index(0)
                                            .border_1()
                                            .focus_visible(|st| st.border_color(p.text))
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
                                            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(p.accent_text).child(t!("Kabuğu başlat / yeniden başlat")))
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
                                            .tab_index(0)
                                            .border_1()
                                            .focus_visible(|st| st.border_color(p.text))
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
                                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(p.text).child(t!("Görev çubuğunu geri getir")))
                                            .on_click(|_, _, _| crate::shell::taskbar_hide::emergency_restore_now()),
                                    )
                                    .child(
                                        h_flex()
                                            .id("sa-copy-diagnostics")
                                            .tab_index(0)
                                            .border_1()
                                            .focus_visible(|st| st.border_color(p.text))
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
                                                    .child(div().text_lg().font_weight(FontWeight::BOLD).text_color(p.text).child(if searching { t!("Arama: {q}").replace("{q}", self.search_query.trim()) } else { active.title().into() }))
                                                    .child(div().text_xs().text_color(p.text_secondary).overflow_hidden().whitespace_nowrap().text_ellipsis().child(if searching { t!("{n} ayar bulundu").replace("{n}", &matched.to_string()) } else { active.subtitle().into() })),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_shrink_0()
                                            .gap_2()
                                            .items_center()
                                            .when(has_snapshot, |d| {
                                                let v = view_weak.clone();
                                                d.child(status_chip("sa-q-restore", L::RotateCcw, t!("Geri yükle"), true).on_click(move |_, _, cx| {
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
                                                d.child(status_chip("sa-q-snap", L::ShieldCheck, t!("Kayıt noktası"), false).on_click(move |_, _, cx| {
                                                    let cur = cx.global::<Settings>().clone();
                                                    if let Some(ent) = v.upgrade() {
                                                        let _ = ent.update(cx, |me, cx| {
                                                            me.saved_snapshot = Some(cur);
                                                            cx.notify();
                                                        });
                                                    }
                                                }))
                                            })
                                            .child(status_chip("sa-q-shell", L::Power, "EasySpace", dock_on).on_click(move |_, _, cx| {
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
                                            .child(status_chip("sa-q-tb", L::EyeOff, if tb_hidden { t!("Görev çubuğu gizli") } else { t!("Görev çubuğu açık") }, tb_hidden).on_click(move |_, _, cx| {
                                                settings::update(cx, |st| st.shell_hide_taskbar = !tb_hidden);
                                            }))
                                            .when(cons_supported, |d| {
                                                let v = view_weak.clone();
                                                d.child(status_chip("sa-q-bypass", L::ShieldCheck, t!("Pil koruma"), cons_on).on_click(move |_, _, cx| {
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
                            .when(!searching && subtabs.len() > 1, |col| {
                                col.child(
                                    h_flex()
                                        .w_full()
                                        .px_6()
                                        .py_2()
                                        .gap_1p5()
                                        .items_center()
                                        .bg(p.sidebar_bg)
                                        .border_b_1()
                                        .border_color(p.divider)
                                        .children(subtabs.iter().copied().map(|sub| {
                                            let is_sub = sub == active;
                                            h_flex()
                                                .id(("sa-subtab", sub as usize))
                                                .px_3()
                                                .py_1p5()
                                                .gap_1p5()
                                                .items_center()
                                                .rounded_full()
                                                .bg(if is_sub { p.accent } else { p.card_bg })
                                                .border_1()
                                                .border_color(if is_sub { p.accent } else { p.border })
                                                .text_xs()
                                                .font_weight(if is_sub { FontWeight::BOLD } else { FontWeight::MEDIUM })
                                                .text_color(if is_sub { p.accent_text } else { p.text_secondary })
                                                .cursor_pointer()
                                                .hover(|st| if is_sub { st } else { st.bg(p.hover) })
                                                .active(|st| st.opacity(0.76))
                                                .on_click(cx.listener(move |me, _, _, cx| {
                                                    me.category = sub;
                                                    me.scroll.scroll_to_item(0);
                                                    cx.notify();
                                                }))
                                                .child(Icon::new(sub.icon()).size(px(12.5)).text_color(if is_sub { p.accent_text } else { p.text_secondary }))
                                                .child(sub.title())
                                        })),
                                )
                            })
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
                                                let count = matched;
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
                                                            .child(t!("Eşleşen ayar yok")),
                                                    )
                                                })
                                                .children(search_cards)
                                            })
                                            .when(!searching, |d| {
                                                let body = v_flex().w_full().gap_2p5().children(items);
                                                if crate::settings::animations() {
                                                    let anim = Animation::new(std::time::Duration::from_millis(190)).with_easing(ease_out_quint());
                                                    d.child(body.with_animation(
                                                        SharedString::from(format!("hub-body-{}", active as usize)),
                                                        anim,
                                                        |el, t| el.relative().top(px((1.0 - t) * 7.0)).opacity(0.32 + 0.68 * t),
                                                    ))
                                                } else {
                                                    d.child(body)
                                                }
                                            }),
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

#[cfg(test)]
mod file_tests {
    use super::{Settings, exported, imported, is_newer, window_size};

    #[test]
    fn exported_settings_come_back_without_the_secret() {
        let mine = Settings { dock_corner_radius: 8, dock_calendar_url: "https://secret".into(), ..Settings::default() };
        let text = exported(&mine).unwrap();
        assert!(!text.contains("https://secret"));
        let back = imported(&text, &mine).unwrap();
        assert_eq!((back.dock_corner_radius, back.dock_calendar_url.as_str()), (8, "https://secret"));
        assert!(imported("not = [toml", &mine).is_err());
    }

    #[test]
    fn a_newer_release_is_told_by_its_numbers() {
        assert!(is_newer("v1.0.11-beta", "1.0.10-beta"));
        assert!(is_newer("v1.1.0", "1.0.10-beta"));
        assert!(!is_newer("v1.0.10-beta", "1.0.10-beta"));
        assert!(!is_newer("v1.0.9-beta", "1.0.10-beta"));
    }

    #[test]
    fn the_window_is_never_larger_than_the_screen() {
        assert_eq!(window_size((0, 0), Some((1366.0, 768.0))), (1080.0, 688.0));
        assert_eq!(window_size((900, 600), Some((1920.0, 1080.0))), (900.0, 600.0));
    }
}
