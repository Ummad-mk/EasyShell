//! EasyDock Hub desktop settings app: focused categories for Layout & Mode,
//! Appearance & Theme (including Translucent), Apps Edge Panel, Top Pill (Search & Tools),
//! and System & Behavior. Changes save to `settings.toml` and notify the running dock live.

use std::rc::Rc;
use std::sync::atomic::Ordering;

use futures::StreamExt;
use gpui_kit::assets::IconName as L;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Icon, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::settings::{
    self, AnimPref, BackdropPref, DockAppsWhere, DockLayoutMode, DockMagnify, DockPosition, DockSearch, EasyClockStyle, EasyWeatherStyle,
    EdgePanelSide, Settings, ThemePref, TopPillIdleStyle,
};
use crate::settings_view::{
    SliderSpec, button, card, dropdown, hg_focus, section, shell, slider_dragged, slider_for, sw, switch,
};
use crate::theme::{self, Palette};

pub const SETTINGS_APP: &str = "easydock-hub";

fn clock_style_options() -> Vec<(EasyClockStyle, String)> {
    vec![
        (EasyClockStyle::CyberFlip, "Nexus Flip — Cyber Steel".into()),
        (EasyClockStyle::BrassFlip, "Chronos Flip — Brass & Charcoal".into()),
        (EasyClockStyle::PrismFlip, "Aether Flip — Iridescent Crystal".into()),
        (EasyClockStyle::CyberAnalog, "Vortex Skeleton — Cyber Dial".into()),
        (EasyClockStyle::BrassAnalog, "Sovereign Tourbillon — Brass Analog".into()),
        (EasyClockStyle::PrismAnalog, "Celestial Prism — Crystal Dial".into()),
        (EasyClockStyle::CyberHud, "Nova HUD — Cyan Telemetry".into()),
        (EasyClockStyle::BrassTelemetry, "Atelier HUD — Amber Telemetry".into()),
        (EasyClockStyle::PrismDigital, "Crystal Monolith — Prism Digital".into()),
    ]
}

fn weather_style_options() -> Vec<(EasyWeatherStyle, String)> {
    vec![
        (EasyWeatherStyle::GlassHorizon, "Horizon Glass Weather".into()),
        (EasyWeatherStyle::AstrolabeStation, "Aether Celestial Station".into()),
        (EasyWeatherStyle::TacticalSys04, "Atmos SYS-04 Barometer".into()),
    ]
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
            Category::Layout | Category::Appearance | Category::EdgePanel | Category::TopPill | Category::Widgets => "SHELL & INTERFACE",
            Category::PowerStats => "EASYSTATS & POWER",
            Category::System | Category::Help => "SYSTEM & HELP",
        }
    }

    fn tab_label(self) -> &'static str {
        match self {
            Category::Layout => "Layout",
            Category::Appearance => "Appearance",
            Category::EdgePanel => "Edge Panel",
            Category::TopPill => "EasyBar & Pill",
            Category::Widgets => "EasyWidgets",
            Category::PowerStats => "Power & Stats",
            Category::System => "System",
            Category::Help => "Help",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Category::Layout => "Layout & Mode",
            Category::Appearance => "Appearance & Theme",
            Category::EdgePanel => "Apps Edge Panel",
            Category::TopPill => "Top Pill & EasyBar",
            Category::Widgets => "Desktop EasyWidgets",
            Category::PowerStats => "EasyStats & Power",
            Category::System => "System & Behavior",
            Category::Help => "Help & Guide",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Category::Layout => "Choose Classic Dock, Edge Panel + Top Pill, or macOS Menu Bar, and tune edge handle size.",
            Category::Appearance => "Theme, Translucent glass opacity, Seasonal Snow theme, icon size, and magnification.",
            Category::EdgePanel => "Configure apps, hover previews, places, and behavior on the Apps Edge Panel.",
            Category::TopPill => "Switch between the floating Top Pill and edge-to-edge EasyBar, customize EasyBar items, Search & Tray.",
            Category::Widgets => "Pin replaceable 9 Clocks, 3 Weather Stations, and Resonance Studio Now Playing widgets directly on your desktop.",
            Category::PowerStats => "Control EasyStats Menus, EasyBattery (Lenovo Bypass/Conservation Mode), and EasyAwake.",
            Category::System => "EasyShell lifecycle, Windows Startup auto-launch, taskbar visibility, and animations.",
            Category::Help => "Complete guide to every feature in EasyShell, EasyStats Menus, EasyBattery, EasyWidgets, and EasyAwake.",
        }
    }

    fn icon(self) -> L {
        match self {
            Category::Layout => L::LayoutGrid,
            Category::Appearance => L::Palette,
            Category::EdgePanel => L::PanelRight,
            Category::TopPill => L::Search,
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
        ("sa-bar-c-start", L::LayoutGrid, "EasyBar: Start Grid Icon", "Show or hide the Start menu grid icon on the left of EasyBar.", "easybar start grid left", |t| t.bar_show_start, |s, v| s.dock_top_pill.bar_show_start = v),
        ("sa-bar-c-brand", L::AppWindow, "EasyBar: EasyShell Title", "Show or hide the bold EasyShell brand button on the left of EasyBar.", "easybar easyshell brand title left", |t| t.bar_show_brand, |s, v| s.dock_top_pill.bar_show_brand = v),
        ("sa-bar-c-search", L::Search, "EasyBar: Search Button", "Show or hide the quick Search trigger on the left of EasyBar.", "easybar search button left", |t| t.bar_show_search, |s, v| s.dock_top_pill.bar_show_search = v),
        ("sa-bar-c-cpu", L::Activity, "EasyBar: CPU Stats Button", "Show or hide the CPU icon in EasyBar's EasyStats cluster.", "easybar stats cpu icon", |t| t.bar_show_stats_cpu, |s, v| s.dock_top_pill.bar_show_stats_cpu = v),
        ("sa-bar-c-mem", L::HardDrive, "EasyBar: Memory Stats Button", "Show or hide the Memory icon in EasyBar's EasyStats cluster.", "easybar stats memory ram icon", |t| t.bar_show_stats_mem, |s, v| s.dock_top_pill.bar_show_stats_mem = v),
        ("sa-bar-c-sens", L::Thermometer, "EasyBar: Sensors Stats Button", "Show or hide the Sensors temperature icon in EasyBar.", "easybar stats sensors temp icon", |t| t.bar_show_stats_sensors, |s, v| s.dock_top_pill.bar_show_stats_sensors = v),
        ("sa-bar-c-bat", L::Zap, "EasyBar: EasyBattery Stats Button", "Show or hide the EasyBattery lightning icon in EasyBar.", "easybar stats battery power icon", |t| t.bar_show_stats_battery, |s, v| s.dock_top_pill.bar_show_stats_battery = v),
        ("sa-bar-c-tray", L::ChevronUp, "EasyBar: System Tray Area", "Show or hide the Windows system tray icons & chevron on EasyBar.", "easybar system tray icons", |t| t.bar_show_tray, |s, v| s.dock_top_pill.bar_show_tray = v),
        ("sa-bar-c-awake", L::Coffee, "EasyBar: EasyAwake Coffee Button", "Show or hide the EasyAwake keep-screen-awake Coffee icon on EasyBar.", "easybar easyawake coffee icon", |t| t.bar_show_awake, |s, v| s.dock_top_pill.bar_show_awake = v),
        ("sa-bar-c-status", L::Wifi, "EasyBar: Status Icons (Wi-Fi / Sound / Battery %)", "Show or hide the Wi-Fi, Volume, Battery %, and Language status cluster.", "easybar wifi volume battery status", |t| t.bar_show_status_icons, |s, v| s.dock_top_pill.bar_show_status_icons = v),
        ("sa-bar-c-clock", L::Clock, "EasyBar: Date & Clock", "Show or hide the inline date & time display on EasyBar.", "easybar clock time date", |t| t.bar_show_clock, |s, v| s.dock_top_pill.bar_show_clock = v),
        ("sa-bar-c-bell", L::Bell, "EasyBar: Notification Bell", "Show or hide the notification bell & DND badge on EasyBar.", "easybar bell notifications dnd", |t| t.bar_show_bell, |s, v| s.dock_top_pill.bar_show_bell = v),
    ]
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
            dropdown(
                "sa-srch-dock-theme",
                p,
                s.dock_theme,
                vec![
                    (ThemePref::System, "System".into()),
                    (ThemePref::Light, "Light".into()),
                    (ThemePref::Dark, "Dark".into()),
                    (ThemePref::Black, "Black (OLED)".into()),
                    (ThemePref::Emperor, "Emperor (White & Gold)".into()),
                    (ThemePref::EmperorDark, "Emperor Dark (Obsidian & Gold)".into()),
                    (ThemePref::Translucent, "Translucent (No Edge Bending)".into()),
                    (ThemePref::Acrylic, "Acrylic".into()),
                ],
                |st, v| {
                    st.dock_theme = v;
                    st.dock_opaque = matches!(v, ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark);
                },
            ),
        ));
    }
    if matches_q("hub theme easyshell window system light dark black oled translucent acrylic emperor obsidian white gold") {
        out.push(card(
            p,
            L::Palette,
            "EasyShell Hub Theme",
            Some("Applies only to the EasyShell Hub window."),
            dropdown(
                "sa-srch-hub-theme",
                p,
                s.theme,
                vec![
                    (ThemePref::System, "System".into()),
                    (ThemePref::Light, "Light".into()),
                    (ThemePref::Dark, "Dark".into()),
                    (ThemePref::Black, "Black (OLED)".into()),
                    (ThemePref::Emperor, "Emperor (White & Gold)".into()),
                    (ThemePref::EmperorDark, "Emperor Dark (Obsidian & Gold)".into()),
                    (ThemePref::Translucent, "Translucent".into()),
                    (ThemePref::Acrylic, "Acrylic".into()),
                ],
                |st, v| {
                    st.theme = v;
                    st.backdrop = match v {
                        ThemePref::Translucent | ThemePref::Acrylic => BackdropPref::Acrylic,
                        ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark => BackdropPref::Solid,
                        ThemePref::System | ThemePref::Light | ThemePref::Dark => BackdropPref::Glass,
                    };
                },
            ),
        ));
    }
    if matches_q("easybar macos menu bar top bar edge to edge reserve space") {
        out.push(card(
            p,
            L::Monitor,
            "EasyBar (Edge-to-Edge Top Bar)",
            Some("Replace the floating Top Pill with a sharp, edge-to-edge EasyBar that reserves top screen space."),
            sw("sa-srch-menubar", p, tp.menu_bar_mode, |st, v| st.dock_top_pill.menu_bar_mode = v),
        ));
    }
    if matches_q("easybar active app name window menu foreground") {
        out.push(card(p, L::AppWindow, "EasyBar: Active App & Window Menu", Some("Show the focused app name & quick window actions on EasyBar."), sw("sa-srch-bar-app", p, tp.bar_show_app_name, |st, v| st.dock_top_pill.bar_show_app_name = v)));
    }
    if matches_q("easybar now playing media music play pause center") {
        out.push(card(p, L::Music, "EasyBar: Now Playing Media Pill", Some("Show a centered Now Playing track pill with play/pause & skip on EasyBar."), sw("sa-srch-bar-media", p, tp.bar_show_media, |st, v| st.dock_top_pill.bar_show_media = v)));
    }
    if matches_q("easybar live stats numbers cpu ram temperature power") {
        out.push(card(p, L::Activity, "EasyBar: Live Stats Numbers", Some("Show live numeric CPU %, RAM %, temp, and power next to EasyBar stats icons."), sw("sa-srch-bar-stats-num", p, tp.bar_show_stats_numbers, |st, v| st.dock_top_pill.bar_show_stats_numbers = v)));
    }
    if matches_q("easybar weather temperature chip") {
        out.push(card(p, L::Sun, "EasyBar: Weather Chip", Some("Show an inline weather icon & temperature on EasyBar."), sw("sa-srch-bar-weather", p, tp.bar_show_weather, |st, v| st.dock_top_pill.bar_show_weather = v)));
    }
    if matches_q("easybar privacy mic camera indicator") {
        out.push(card(p, L::Mic, "EasyBar: Mic & Camera Privacy Indicator", Some("Show a live indicator on EasyBar when an app uses your microphone or camera."), sw("sa-srch-bar-privacy", p, tp.bar_show_privacy, |st, v| st.dock_top_pill.bar_show_privacy = v)));
    }
    if matches_q("easybar awake countdown timer coffee") {
        out.push(card(p, L::Coffee, "EasyBar: Keep-Awake Timer Readout", Some("Show remaining minutes next to the Coffee icon when timed EasyAwake is active."), sw("sa-srch-bar-awake", p, tp.bar_show_awake_timer, |st, v| st.dock_top_pill.bar_show_awake_timer = v)));
    }
    if matches_q("easybar quick snip screenshot button") {
        out.push(card(p, L::Scissors, "EasyBar: Quick Screen Snip Button", Some("Add a 1-click Screen Snip button to EasyBar."), sw("sa-srch-bar-snip", p, tp.bar_show_quick_snip, |st, v| st.dock_top_pill.bar_show_quick_snip = v)));
    }
    if matches_q("easybar quick dark light theme toggle") {
        out.push(card(p, L::Moon, "EasyBar: Quick Dark/Light Toggle", Some("Add a 1-click Windows Dark/Light mode toggle button to EasyBar."), sw("sa-srch-bar-dark", p, tp.bar_show_quick_dark, |st, v| st.dock_top_pill.bar_show_quick_dark = v)));
    }
    if matches_q("easybar battery power mode cycler balanced performance") {
        out.push(card(p, L::Zap, "EasyBar: Battery Power Mode Cycler", Some("Middle-click the Battery icon on EasyBar to cycle Balanced / Performance / Efficiency."), sw("sa-srch-bar-pwr", p, tp.bar_show_power_cycler, |st, v| st.dock_top_pill.bar_show_power_cycler = v)));
    }
    if matches_q("easybar clock details uptime week") {
        out.push(card(p, L::Clock, "EasyBar: Clock Uptime & Week Tooltip", Some("Show system uptime and week number when hovering or middle-clicking the clock."), sw("sa-srch-bar-clk", p, tp.bar_show_clock_details, |st, v| st.dock_top_pill.bar_show_clock_details = v)));
    }
    if matches_q("do not disturb dnd focus notifications mute") {
        out.push(card(p, L::BellOff, "Do Not Disturb (DND)", Some("Mute notification badges across EasyBar, Notifications panel, and Control Centre Focus."), sw("sa-srch-dnd", p, s.dock_dnd, |st, v| st.dock_dnd = v)));
    }
    if matches_q("app mixer mute per app audio control centre") {
        out.push(card(p, L::VolumeX, "Per-App Mute in Control Centre Mixer", Some("Show a 1-click mute toggle next to each app in Control Centre's App Mixer."), sw("sa-srch-mixer-mute", p, s.dock_mixer_mute, |st, v| st.dock_mixer_mute = v)));
    }
    if matches_q("easystats gpu fan multi drive end task network speed") {
        out.push(card(p, L::Fan, "EasyStats: GPU Fan %", Some("Show NVIDIA GPU fan percentage in EasyStats Menus Sensors tab."), sw("sa-srch-gpu-fan", p, s.dock_sysmon_gpu_fan, |st, v| st.dock_sysmon_gpu_fan = v)));
        out.push(card(p, L::HardDrive, "EasyStats: Show All Drives", Some("Show all fixed drives instead of C:\\ only in EasyStats Menus."), sw("sa-srch-all-drives", p, s.dock_sysmon_all_drives, |st, v| st.dock_sysmon_all_drives = v)));
        out.push(card(p, L::X, "EasyStats: End Task on Process Rows", Some("Show an End Task button on top CPU/Memory process rows."), sw("sa-srch-end-task", p, s.dock_sysmon_end_task, |st, v| st.dock_sysmon_end_task = v)));
        out.push(card(p, L::Wifi, "EasyStats & CC: Live Network Rx/Tx Speed", Some("Display real-time download/upload throughput in EasyStats and Control Centre."), sw("sa-srch-net-speed", p, s.dock_sysmon_net_speed, |st, v| st.dock_sysmon_net_speed = v)));
    }
    if matches_q("media scrub seek timeline control centre") {
        out.push(card(p, L::Play, "Interactive Media Timeline Scrubbing", Some("Click the Control Centre media progress bar to seek playback position."), sw("sa-srch-media-scrub", p, s.dock_media_scrub, |st, v| st.dock_media_scrub = v)));
    }
    if matches_q("window snap move monitor fit screen hover preview app menu") {
        out.push(card(p, L::Maximize2, "Quick Window Snap & Move Actions", Some("Add Snap Left/Right, Fit to Screen, and Move to Monitor to dock app menus."), sw("sa-srch-win-snap", p, s.dock_win_snap_actions, |st, v| st.dock_win_snap_actions = v)));
    }
    if matches_q("calendar focus timer pomodoro countdown") {
        out.push(card(p, L::Timer, "Calendar Focus / Pomodoro Timer", Some("Add a quick countdown / Pomodoro timer inside the Calendar flyout."), sw("sa-srch-cal-timer", p, s.dock_cal_timer, |st, v| st.dock_cal_timer = v)));
    }
    if matches_q("easybar theme menu bar top bar dark light black oled translucent acrylic emperor obsidian white gold") {
        out.push(card(
            p,
            L::Palette,
            "EasyBar Theme",
            Some("Independent theme for EasyBar without changing the dock or Hub."),
            dropdown(
                "sa-srch-bar-theme",
                p,
                tp.menu_bar_theme,
                vec![
                    (None, "Follow Shell Theme".into()),
                    (Some(ThemePref::Dark), "Dark".into()),
                    (Some(ThemePref::Light), "Light".into()),
                    (Some(ThemePref::Black), "Black (OLED)".into()),
                    (Some(ThemePref::Emperor), "Emperor (White & Gold)".into()),
                    (Some(ThemePref::EmperorDark), "Emperor Dark (Obsidian & Gold)".into()),
                    (Some(ThemePref::Translucent), "Translucent".into()),
                    (Some(ThemePref::Acrylic), "Acrylic".into()),
                ],
                |st, v| st.dock_top_pill.menu_bar_theme = v,
            ),
        ));
    }
    if matches_q("easywidgets widget desktop clock analog digital flip weather animated spotify now playing resonance music") {
        let wd = s.dock_widgets;
        out.push(card(p, L::Clock, "EasyWidgets: Desktop Clock Widget", Some("Show a replaceable, draggable Clock widget on your desktop."), sw("sa-srch-wd-clk", p, wd.clock_enabled, |st, v| st.dock_widgets.clock_enabled = v)));
        out.push(card(
            p,
            L::Palette,
            "EasyWidgets: Clock Style (9 Designs)",
            Some("Switch between 3 Flip Clocks, 3 Skeleton Analog dials, and 3 Telemetry HUDs."),
            dropdown("sa-srch-wd-clk-style", p, wd.clock_style, clock_style_options(), |st, v| st.dock_widgets.clock_style = v),
        ));
        out.push(card(p, L::Sun, "EasyWidgets: Animated Weather Station", Some("Show a live animated Weather Station widget on your desktop."), sw("sa-srch-wd-weather", p, wd.weather_enabled, |st, v| st.dock_widgets.weather_enabled = v)));
        out.push(card(
            p,
            L::CloudSun,
            "EasyWidgets: Weather Station Style (3 Designs)",
            Some("Choose Horizon Glass, Aether Celestial Station, or Atmos SYS-04 Barometer."),
            dropdown("sa-srch-wd-weather-style", p, wd.weather_style, weather_style_options(), |st, v| st.dock_widgets.weather_style = v),
        ));
        out.push(card(p, L::Music, "EasyWidgets: Resonance Studio (Spotify / Now Playing)", Some("Show the live audio waveform, album art & volume controller widget on desktop."), sw("sa-srch-wd-np", p, wd.now_playing_enabled, |st, v| st.dock_widgets.now_playing_enabled = v)));
    }
    for (id, icon, title, desc, kw, get, set) in bar_core_items() {
        if matches_q(kw) {
            out.push(card(p, icon, title, Some(desc), sw(id, p, get(&tp), set)));
        }
    }
    if matches_q("layout mode classic dock edge panel top pill split") {
        out.push(card(
            p,
            L::LayoutGrid,
            "Layout Mode",
            Some("Switch between Classic Dock and Edge Panel + Top Pill / EasyBar."),
            dropdown(
                "sa-srch-layout-mode",
                p,
                s.dock_layout_mode,
                vec![
                    (DockLayoutMode::EdgeAndTopPill, "Edge Panel + Top Pill".into()),
                    (DockLayoutMode::Classic, "Classic Dock".into()),
                ],
                |st, v| st.dock_layout_mode = v,
            ),
        ));
    }
    if matches_q("edge panel side left right handle") {
        out.push(card(
            p,
            L::PanelRight,
            "Edge Panel Side",
            Some("Move the Apps Edge Panel handle to the Left or Right screen edge."),
            dropdown(
                "sa-srch-edge-side",
                p,
                ep.side,
                vec![(EdgePanelSide::Left, "Left Edge".into()), (EdgePanelSide::Right, "Right Edge".into())],
                |st, v| st.dock_edge_panel.side = v,
            ),
        ));
    }
    if matches_q("edge panel handle visible invisible hide strip trigger") {
        out.push(card(
            p,
            L::EyeOff,
            "Show Edge Panel Handle",
            Some("Turn off to make the collapsed Edge Panel trigger strip completely invisible."),
            sw("sa-srch-handle-vis", p, ep.handle_visible, |st, v| st.dock_edge_panel.handle_visible = v),
        ));
    }
    if matches_q("edge handle width 1px 4px thickness size slider") {
        let hw = (ep.handle_width.round().clamp(1.0, 24.0) - 1.0) as u8;
        out.push(live_slider_row(
            p,
            90,
            L::SlidersHorizontal,
            "Edge Handle Width",
            "Thickness of the collapsed edge trigger strip (1 to 24 px, default 4 px).",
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
        out.push(card(
            p,
            L::CloudSnow,
            "Seasonal Snow Theme",
            Some("Show or hide the seasonal snow cap decorations on dock islands."),
            sw("sa-srch-snow", p, s.seasonal_decor, |st, v| st.seasonal_decor = v),
        ));
    }
    if matches_q("translucent opacity transparency slider glass acrylic") {
        let op_pos = (((s.translucent_opacity.clamp(0.15, 0.85) * 100.0 - 15.0) / 5.0).round()) as u8;
        let op_pct = (s.translucent_opacity.clamp(0.15, 0.85) * 100.0).round() as u32;
        out.push(live_slider_row(
            p,
            91,
            L::SlidersHorizontal,
            "Translucent Opacity",
            "Adjust glass surface opacity (15% to 85%).",
            format!("{op_pct}%"),
            op_pos,
            14,
            2,
            Rc::new(|cx| (((cx.global::<Settings>().translucent_opacity.clamp(0.15, 0.85) * 100.0 - 15.0) / 5.0).round()) as u8),
            Rc::new(|pos, cx| settings::update_live(cx, |st| st.translucent_opacity = (f32::from(pos) * 5.0 + 15.0) / 100.0)),
            cx,
        ));
    }
    if matches_q("temperature unit celsius fahrenheit temp degree c f") {
        out.push(card(
            p,
            L::Thermometer,
            "Temperature Unit",
            Some("Display CPU, GPU, sensor, and battery temperatures in Celsius (°C) or Fahrenheit (°F)."),
            dropdown(
                "sa-srch-temp-unit",
                p,
                s.temp_unit_fahrenheit,
                vec![(false, "Celsius (°C)".into()), (true, "Fahrenheit (°F)".into())],
                |st, v| st.temp_unit_fahrenheit = v,
            ),
        ));
    }
    if matches_q("battery easybattery bypass conservation lenovo 80 limit charge") {
        let v_cons = view.clone();
        out.push(card(
            p,
            L::ShieldCheck,
            "Bypass / Conservation Mode (80% Limit)",
            Some("Limit battery charging to ~80% directly without Lenovo Vantage."),
            switch("sa-srch-bypass", p, cons.conservation_on, move |_, cx| {
                let target = !cons.conservation_on;
                let v = v_cons.clone();
                cx.spawn(async move |cx| {
                    let next = cx
                        .background_executor()
                        .spawn(async move {
                            rf_win::dock::sysmon::set_conservation(target)
                                .unwrap_or_else(|_| rf_win::dock::sysmon::query_conservation())
                        })
                        .await;
                    let _ = cx.update(|cx| {
                        let _ = v.update(cx, |me, cx| {
                            me.conservation = next;
                            cx.notify();
                        });
                    });
                })
                .detach();
            }),
        ));
    }
    if matches_q("rapid charge fast charging battery lenovo") {
        let v_rapid = view;
        out.push(card(
            p,
            L::Zap,
            "Rapid Charge Mode",
            Some("Enable Lenovo Rapid Charge when Conservation Mode is off."),
            switch("sa-srch-rapid", p, cons.rapid_charge_on, move |_, cx| {
                let target = !cons.rapid_charge_on;
                let v = v_rapid.clone();
                cx.spawn(async move |cx| {
                    let next = cx
                        .background_executor()
                        .spawn(async move {
                            rf_win::dock::sysmon::set_rapid_charge(target)
                                .unwrap_or_else(|_| rf_win::dock::sysmon::query_conservation())
                        })
                        .await;
                    let _ = cx.update(|cx| {
                        let _ = v.update(cx, |me, cx| {
                            me.conservation = next;
                            cx.notify();
                        });
                    });
                })
                .detach();
            }),
        ));
    }
    if matches_q("easyawake awake keep screen display sleep coffee") {
        let awake = rf_win::sysstatus::toggles::is_awake();
        out.push(card(
            p,
            L::Coffee,
            "EasyAwake (Keep Screen Awake)",
            Some("Prevent Windows display timeout and system sleep."),
            switch("sa-srch-awake", p, awake, move |_, cx| {
                rf_win::sysstatus::toggles::set_awake(!awake);
                cx.refresh_windows();
            }),
        ));
    }
    if matches_q("clock seconds time timestamp show") {
        out.push(card(
            p,
            L::Clock,
            "Show Seconds in Clock",
            Some("Display live seconds in EasyBar, Top Pill, and Classic Dock clock."),
            sw("sa-srch-clock-sec", p, s.dock_clock_seconds, |st, v| st.dock_clock_seconds = v),
        ));
    }
    if matches_q("enable easyshell start stop overlay power") {
        out.push(card(
            p,
            L::Power,
            "Enable EasyShell",
            Some("Start or stop the EasyShell overlay process."),
            sw("sa-srch-enable", p, s.dock_enabled, |st, v| {
                st.dock_enabled = v;
                if !v {
                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(1200));
                        crate::shell::taskbar_hide::emergency_restore_now();
                    });
                }
            }),
        ));
    }
    if matches_q("startup autostart windows login boot launch") {
        out.push(card(
            p,
            L::Play,
            "Start EasyShell at Windows Startup",
            Some("Automatically launch EasyShell when you sign in to Windows."),
            switch("sa-srch-startup", p, run_at_startup, on_startup_toggle),
        ));
    }
    if matches_q("hide windows taskbar restore show") {
        out.push(card(
            p,
            L::EyeOff,
            "Hide Windows Taskbar",
            Some("Hide the built-in Windows taskbar while EasyShell is running."),
            sw("sa-srch-hide-tb", p, s.shell_hide_taskbar, |st, v| st.shell_hide_taskbar = v),
        ));
    }
    if matches_q("restore windows taskbar fix recovery emergency") {
        out.push(card(
            p,
            L::RotateCcw,
            "Restore Windows Taskbar",
            Some("Immediately show the Windows taskbar, restore work areas, and reset Explorer auto-hide."),
            div()
                .id("sa-srch-restore-tb")
                .px(px(12.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .bg(p.content_bg)
                .border_1()
                .border_color(p.border)
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover))
                .on_click(|_, _, _| crate::shell::taskbar_hide::emergency_restore_now())
                .child("Restore Now")
                .into_any_element(),
        ));
    }
    if matches_q("hover previews window thumbnails apps") {
        out.push(card(
            p,
            L::AppWindow,
            "Hover Previews",
            Some("Show live window thumbnails when hovering apps on the Edge Panel or Dock."),
            sw("sa-srch-previews", p, s.dock_hover_previews, |st, v| st.dock_hover_previews = v),
        ));
    }
    if matches_q("magnify magnification hover zoom icon") {
        out.push(card(
            p,
            L::Maximize,
            "Icon Magnification",
            Some("Control hover magnification on Dock and Edge Panel app icons."),
            dropdown(
                "sa-srch-magnify",
                p,
                s.dock_magnify,
                vec![
                    (DockMagnify::Full, "Full (1.55x)".into()),
                    (DockMagnify::Subtle, "Subtle (1.25x)".into()),
                    (DockMagnify::Off, "Off".into()),
                ],
                |st, v| st.dock_magnify = v,
            ),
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
    let bounds = Bounds::centered(None, size(px(940.), px(720.)), cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("EasyShell Hub".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        window_min_size: Some(size(px(680.), px(500.))),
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
    let slider = slider_for(
        SliderSpec { id, max, big, get, apply, release: None },
        p,
        pos,
        focus,
        dragging,
    );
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
                .text_color(p.text_secondary)
                .child(value_label),
        )
        .into_any_element();
    card(p, icon, title, Some(desc), control)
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
        (Surface::Emperor, "Emperor"),
        (Surface::EmperorDark, "Emperor Dark"),
    ];
    let row = h_flex().gap_1p5().flex_wrap().children(pills.into_iter().enumerate().map(|(ix, (mode, label))| {
        let on = mode == active;
        let bg = if on { p.accent } else { p.hover };
        let fg = if on { p.accent_text } else { p.text };
        let border = if on { p.accent } else { p.border };
        div()
            .id((id_prefix, ix))
            .h(px(28.))
            .px_3()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_xs()
            .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .text_color(fg)
            .cursor_pointer()
            .when(!on, |d| d.hover(|st| st.bg(p.pressed)))
            .child(label)
            .on_click(move |_, _, cx| {
                settings::update(cx, |st| match mode {
                    Surface::Glass => {
                        st.dock_opaque = false;
                        if matches!(st.dock_theme, ThemePref::Translucent | ThemePref::Acrylic | ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark) {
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
        L::Palette,
        "Shell & Pill Material",
        Some("Switch the Edge Panel, Top-Center Pill, and flyouts without changing EasyShell Hub's own theme."),
        row.into_any_element(),
    )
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
            vec![
                section(p, "DOCK LAYOUT"),
                surface_preset_row("sa-layout-surface", p, s),
                card(
                    p,
                    L::LayoutGrid,
                    "Layout Mode",
                    Some("Switch between the Classic 3-island dock and the Edge Panel + Top-Center Pill layout."),
                    dropdown(
                        "sa-layout-mode",
                        p,
                        s.dock_layout_mode,
                        vec![
                            (DockLayoutMode::EdgeAndTopPill, "Edge Panel + Top Pill".into()),
                            (DockLayoutMode::Classic, "Classic Dock".into()),
                        ],
                        |st, v| st.dock_layout_mode = v,
                    ),
                ),
                card(
                    p,
                    L::PanelBottom,
                    "Classic Dock Edge",
                    Some("Screen edge used when Layout Mode is set to Classic Dock."),
                    dropdown(
                        "sa-classic-pos",
                        p,
                        s.dock_position,
                        vec![(DockPosition::Bottom, "Bottom".into()), (DockPosition::Right, "Right".into())],
                        |st, v| st.dock_position = v,
                    ),
                ),
                section(p, "ANDROID-STYLE EDGE PANEL HANDLE"),
                card(
                    p,
                    L::PanelRight,
                    "Edge Panel Side",
                    Some("Move the Apps Edge Panel handle horizontally to the Left or Right edge of the screen."),
                    dropdown(
                        "sa-edge-side",
                        p,
                        ep.side,
                        vec![(EdgePanelSide::Left, "Left Edge".into()), (EdgePanelSide::Right, "Right Edge".into())],
                        |st, v| st.dock_edge_panel.side = v,
                    ),
                ),
                card(
                    p,
                    L::EyeOff,
                    "Show Edge Panel Handle",
                    Some("Visible by default. Turn off to make the collapsed Edge Panel trigger strip completely invisible while still opening on hover."),
                    sw("sa-edge-handle-visible", p, ep.handle_visible, |st, v| st.dock_edge_panel.handle_visible = v),
                ),
                live_slider_row(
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
                ),
                live_slider_row(
                    p,
                    11,
                    L::SlidersHorizontal,
                    "Edge Handle Height",
                    "Vertical span of the collapsed edge trigger strip (60 to 900 logical px).",
                    format!("{} px", ep.handle_height.round() as u32),
                    hh,
                    42,
                    5,
                    Rc::new(|cx| ((cx.global::<Settings>().dock_edge_panel.handle_height.round().clamp(60.0, 900.0) - 60.0) / 20.0).round() as u8),
                    Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.handle_height = f32::from(pos) * 20.0 + 60.0)),
                    cx,
                ),
                live_slider_row(
                    p,
                    12,
                    L::SlidersHorizontal,
                    "Vertical Position",
                    "Vertical placement of the Edge Handle and panel along the screen edge.",
                    format!("{}%", ep.handle_offset_y.round() as u32),
                    hy,
                    16,
                    2,
                    Rc::new(|cx| ((cx.global::<Settings>().dock_edge_panel.handle_offset_y.round().clamp(10.0, 90.0) - 10.0) / 5.0).round() as u8),
                    Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.handle_offset_y = f32::from(pos) * 5.0 + 10.0)),
                    cx,
                ),
                live_slider_row(
                    p,
                    13,
                    L::Clock,
                    "Hover Open Delay",
                    "How long the pointer rests on the handle before opening the Apps dock.",
                    format!("{} ms", ep.hover_open_ms),
                    h_open,
                    15,
                    5,
                    Rc::new(|cx| (cx.global::<Settings>().dock_edge_panel.hover_open_ms.min(300) / 20) as u8),
                    Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.hover_open_ms = u32::from(pos) * 20)),
                    cx,
                ),
                live_slider_row(
                    p,
                    14,
                    L::Clock,
                    "Hover Close Delay",
                    "Grace delay before collapsing back to the handle after the pointer leaves.",
                    format!("{} ms", ep.hover_close_ms),
                    h_close,
                    14,
                    2,
                    Rc::new(|cx| ((cx.global::<Settings>().dock_edge_panel.hover_close_ms.clamp(100, 800) - 100) / 50) as u8),
                    Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_edge_panel.hover_close_ms = u32::from(pos) * 50 + 100)),
                    cx,
                ),
            ]
        }
        Category::Appearance => {
            let op_pos = (((s.translucent_opacity.clamp(0.15, 0.85) * 100.0 - 15.0) / 5.0).round()) as u8;
            let op_pct = (s.translucent_opacity.clamp(0.15, 0.85) * 100.0).round() as u32;
            let radius_opts: Vec<(u8, String)> = [0, 8, 12, 16, 20, 24, 28, 32].into_iter().map(|r| (r, format!("{r} px"))).collect();
            vec![
                section(p, "THEME & TRANSLUCENCY"),
                surface_preset_row("sa-app-surface", p, s),
                card(
                    p,
                    L::Palette,
                    "Dock & Pill Theme",
                    Some("Applies only to the Dock, Edge Panel, Top Pill, and flyouts (independent of EasyDock Hub)."),
                    dropdown(
                        "sa-dock-theme",
                        p,
                        s.dock_theme,
                        vec![
                            (ThemePref::System, "System".into()),
                            (ThemePref::Light, "Light".into()),
                            (ThemePref::Dark, "Dark".into()),
                            (ThemePref::Black, "Black (OLED)".into()),
                            (ThemePref::Emperor, "Emperor (White & Gold)".into()),
                            (ThemePref::EmperorDark, "Emperor Dark (Obsidian & Gold)".into()),
                            (ThemePref::Translucent, "Translucent (No Edge Bending)".into()),
                            (ThemePref::Acrylic, "Acrylic".into()),
                        ],
                        |st, v| {
                            st.dock_theme = v;
                            st.dock_opaque = matches!(v, ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark);
                        },
                    ),
                ),
                card(
                    p,
                    L::Palette,
                    "EasyShell Hub Theme",
                    Some("Applies only to the EasyShell Hub settings window without changing the Dock or EasyBar."),
                    dropdown(
                        "sa-hub-theme",
                        p,
                        s.theme,
                        vec![
                            (ThemePref::System, "System".into()),
                            (ThemePref::Light, "Light".into()),
                            (ThemePref::Dark, "Dark".into()),
                            (ThemePref::Black, "Black (OLED)".into()),
                            (ThemePref::Emperor, "Emperor (White & Gold)".into()),
                            (ThemePref::EmperorDark, "Emperor Dark (Obsidian & Gold)".into()),
                            (ThemePref::Translucent, "Translucent".into()),
                            (ThemePref::Acrylic, "Acrylic".into()),
                        ],
                        |st, v| {
                            st.theme = v;
                            st.backdrop = match v {
                                ThemePref::Translucent | ThemePref::Acrylic => BackdropPref::Acrylic,
                                ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark => BackdropPref::Solid,
                                ThemePref::System | ThemePref::Light | ThemePref::Dark => BackdropPref::Glass,
                            };
                        },
                    ),
                ),
                live_slider_row(
                    p,
                    15,
                    L::Eye,
                    "Translucent / Acrylic Opacity",
                    "Surface tint opacity for Translucent and Acrylic themes (15% to 85%).",
                    format!("{op_pct}%"),
                    op_pos,
                    14,
                    2,
                    Rc::new(|cx| ((cx.global::<Settings>().translucent_opacity.clamp(0.15, 0.85) * 100.0 - 15.0) / 5.0).round() as u8),
                    Rc::new(|pos, cx| settings::update_live(cx, |st| st.translucent_opacity = (f32::from(pos) * 5.0 + 15.0) / 100.0)),
                    cx,
                ),
                section(p, "SCALE & GLASS"),
                card(
                    p,
                    L::Maximize2,
                    "Dock Size",
                    Some("Scale icons, pills, and spacing from 50% to 150%."),
                    crate::dock::size_slider::control(p, s, cx),
                ),
                card(
                    p,
                    L::Square,
                    "Corner Roundness",
                    Some("Corner radius of the dock pills and Edge Panel."),
                    dropdown("sa-radius", p, s.dock_corner_radius, radius_opts, |st, v| st.dock_corner_radius = v),
                ),
                card(
                    p,
                    L::CloudSnow,
                    "Seasonal Snow Theme",
                    Some("Show or hide the winter snow cap decorations on dock islands."),
                    sw("sa-seasonal-snow", p, s.seasonal_decor, |st, v| st.seasonal_decor = v),
                ),
                card(
                    p,
                    L::SlidersHorizontal,
                    "Icon Magnification",
                    Some("How much app icons grow when hovered."),
                    dropdown(
                        "sa-magnify",
                        p,
                        s.dock_magnify,
                        vec![
                            (DockMagnify::Off, "Off".into()),
                            (DockMagnify::Subtle, "Subtle (1.25x)".into()),
                            (DockMagnify::Full, "Full (1.55x)".into()),
                        ],
                        |st, v| st.dock_magnify = v,
                    ),
                ),
                card(
                    p,
                    L::Sun,
                    "Adaptive Backdrop Tone",
                    Some("Automatically adapt foreground contrast based on what is behind the glass."),
                    sw("sa-adaptive-tone", p, s.dock_adaptive_tone, |st, v| st.dock_adaptive_tone = v),
                ),
                card(
                    p,
                    L::Layers,
                    "Solid Background",
                    Some("Disable glass blur and paint a solid surface fill instead."),
                    sw("sa-opaque", p, s.dock_opaque, |st, v| st.dock_opaque = v),
                ),
            ]
        }
        Category::EdgePanel => vec![
            section(p, "APPS & INTERACTION"),
            card(
                p,
                L::Monitor,
                "Running Apps Across Monitors",
                Some("Choose which monitors display running applications."),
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
            card(p, L::Tag, "Show App Labels", Some("Display app titles next to or under icons."), sw("sa-labels", p, s.dock_labels, |st, v| st.dock_labels = v)),
            card(p, L::Eye, "Hover Window Previews", Some("Show live window thumbnails when resting the pointer on a running app."), sw("sa-previews", p, s.dock_hover_previews, |st, v| st.dock_hover_previews = v)),
            card(p, L::Menu, "App Right-Click Menu", Some("Open EasyDock's jump-list & pin menu on icon right-click."), sw("sa-app-menu", p, s.dock_app_menu, |st, v| st.dock_app_menu = v)),
            section(p, "PLACES & ORDERING"),
            card(p, L::Trash, "Hide Recycle Bin", Some("Remove the Recycle Bin icon from the Apps dock."), sw("sa-hide-bin", p, s.dock_hide_recycle_bin, |st, v| st.dock_hide_recycle_bin = v)),
            card(p, L::Download, "Hide Downloads", Some("Remove the Downloads folder shortcut from the Apps dock."), sw("sa-hide-dl", p, s.dock_hide_downloads, |st, v| st.dock_hide_downloads = v)),
            card(p, L::Minus, "Divider Before Running Apps", Some("Draw a separator between pinned and unpinned running apps."), sw("sa-run-div", p, s.dock_running_divider, |st, v| st.dock_running_divider = v)),
            card(p, L::Lock, "Lock App Order", Some("Prevent dragging icons to reorder pinned and running apps."), sw("sa-lock-icons", p, s.dock_lock_icons, |st, v| st.dock_lock_icons = v)),
        ],
        Category::TopPill => {
            let tp = s.dock_top_pill;
            let iw = (((tp.idle_width.round().clamp(100.0, 300.0) - 100.0) / 10.0).round()) as u8;
            let ih = (((tp.idle_height.round().clamp(24.0, 48.0) - 24.0) / 2.0).round()) as u8;
            let esw = (((tp.edge_strip_width.round().clamp(48.0, 200.0) - 48.0) / 8.0).round()) as u8;
            let esh = (tp.edge_strip_height.round().clamp(4.0, 20.0) - 4.0) as u8;
            vec![
                section(p, "IDLE TOP-CENTER PILL"),
                card(
                    p,
                    L::Monitor,
                    "EasyBar (Edge-to-Edge Top Bar)",
                    Some("Replace the floating Top Pill with a sharp, edge-to-edge EasyBar that reserves top screen space and places CPU, Memory, Sensors, Battery, and EasyAwake as separate icons."),
                    sw("sa-macos-menubar", p, tp.menu_bar_mode, |st, v| st.dock_top_pill.menu_bar_mode = v),
                ),
                card(
                    p,
                    L::Palette,
                    "EasyBar Theme",
                    Some("Set an independent theme for EasyBar without changing the dock or Hub theme."),
                    dropdown(
                        "sa-easybar-theme",
                        p,
                        tp.menu_bar_theme,
                        vec![
                            (None, "Follow Shell Theme".into()),
                            (Some(ThemePref::Dark), "Dark".into()),
                            (Some(ThemePref::Light), "Light".into()),
                            (Some(ThemePref::Black), "Black (OLED)".into()),
                            (Some(ThemePref::Emperor), "Emperor (White & Gold)".into()),
                            (Some(ThemePref::EmperorDark), "Emperor Dark (Obsidian & Gold)".into()),
                            (Some(ThemePref::Translucent), "Translucent".into()),
                            (Some(ThemePref::Acrylic), "Acrylic".into()),
                        ],
                        |st, v| st.dock_top_pill.menu_bar_theme = v,
                    ),
                ),
                card(
                    p,
                    L::LayoutGrid,
                    "Top Pill Idle Mode",
                    Some("Adaptive shows the medium Clock Pill on desktop and morphs to a slim Edge Strip when a maximized app is open."),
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
                ),
                live_slider_row(
                    p,
                    16,
                    L::SlidersHorizontal,
                    "Idle Pill Width",
                    "Compact width of the top-center pill before hovering (100 to 300 px).",
                    format!("{} px", tp.idle_width.round() as u32),
                    iw,
                    20,
                    4,
                    Rc::new(|cx| ((cx.global::<Settings>().dock_top_pill.idle_width.round().clamp(100.0, 300.0) - 100.0) / 10.0).round() as u8),
                    Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_top_pill.idle_width = f32::from(pos) * 10.0 + 100.0)),
                    cx,
                ),
                live_slider_row(
                    p,
                    17,
                    L::SlidersHorizontal,
                    "Idle Pill Height",
                    "Compact height of the top-center pill before hovering (24 to 48 px).",
                    format!("{} px", tp.idle_height.round() as u32),
                    ih,
                    12,
                    2,
                    Rc::new(|cx| ((cx.global::<Settings>().dock_top_pill.idle_height.round().clamp(24.0, 48.0) - 24.0) / 2.0).round() as u8),
                    Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_top_pill.idle_height = f32::from(pos) * 2.0 + 24.0)),
                    cx,
                ),
                live_slider_row(
                    p,
                    22,
                    L::SlidersHorizontal,
                    "Compact Edge Strip Width",
                    "Width of the slim top-center edge strip when a maximized window is open (48 to 200 px).",
                    format!("{} px", tp.edge_strip_width.round() as u32),
                    esw,
                    19,
                    4,
                    Rc::new(|cx| ((cx.global::<Settings>().dock_top_pill.edge_strip_width.round().clamp(48.0, 200.0) - 48.0) / 8.0).round() as u8),
                    Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_top_pill.edge_strip_width = f32::from(pos) * 8.0 + 48.0)),
                    cx,
                ),
                live_slider_row(
                    p,
                    23,
                    L::SlidersHorizontal,
                    "Compact Edge Strip Height",
                    "Thickness of the slim top-center edge strip (4 to 20 px).",
                    format!("{} px", tp.edge_strip_height.round() as u32),
                    esh,
                    16,
                    2,
                    Rc::new(|cx| (cx.global::<Settings>().dock_top_pill.edge_strip_height.round().clamp(4.0, 20.0) - 4.0) as u8),
                    Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_top_pill.edge_strip_height = f32::from(pos) + 4.0)),
                    cx,
                ),
                card(p, L::Clock, "Show Clock in Idle Pill", Some("Display compact time inside the unhovered top-center pill."), sw("sa-idle-clock", p, tp.show_clock_in_idle, |st, v| st.dock_top_pill.show_clock_in_idle = v)),
                card(p, L::Bell, "Show Notification Dot in Idle Pill", Some("Highlight unread notifications with a dot in the idle pill."), sw("sa-idle-dot", p, tp.show_notif_dot_in_idle, |st, v| st.dock_top_pill.show_notif_dot_in_idle = v)),
                card(p, L::Gauge, "Show EasyStats Menus in Idle Pill", Some("Show the EasyStats Menus icon inside the medium idle Clock Pill (click for CPU, Memory, Sensors & Bypass Charging)."), sw("sa-idle-sysmon", p, tp.show_sysmon_in_idle, |st, v| st.dock_top_pill.show_sysmon_in_idle = v)),
                section(p, "SEARCH & TOOLS COMPONENTS"),
                card(
                    p,
                    L::Search,
                    "Search Bar Mode",
                    Some("Show a full search field, a compact search icon, or hide search."),
                    dropdown(
                        "sa-search-mode",
                        p,
                        s.dock_search,
                        vec![
                            (DockSearch::Field, "Search Field".into()),
                            (DockSearch::Icon, "Icon Only".into()),
                            (DockSearch::Hidden, "Hidden".into()),
                        ],
                        |st, v| st.dock_search = v,
                    ),
                ),
                card(p, L::LayoutGrid, "EasyShell Start Menu", Some("Use EasyShell's Start & Search flyout instead of Windows Start."), sw("sa-own-start", p, s.dock_own_start, |st, v| st.dock_own_start = v)),
                card(p, L::SlidersHorizontal, "EasyShell Control Centre", Some("Use EasyShell's Wi-Fi, Volume, and Brightness flyout."), sw("sa-own-cc", p, s.dock_own_control_centre, |st, v| st.dock_own_control_centre = v)),
                card(p, L::Calendar, "EasyShell Calendar", Some("Open EasyShell's calendar flyout when clicking the clock."), sw("sa-own-cal", p, s.dock_own_calendar, |st, v| st.dock_own_calendar = v)),
                card(p, L::Bell, "EasyShell Notifications", Some("Open EasyShell's notification panel from the bell icon."), sw("sa-own-notif", p, s.dock_own_notifications, |st, v| st.dock_own_notifications = v)),
                card(p, L::Clock, "Show Seconds on Clock", Some("Include seconds in the expanded Tools clock."), sw("sa-clock-sec", p, s.dock_clock_seconds, |st, v| st.dock_clock_seconds = v)),
                card(p, L::BatteryCharging, "Show Battery Percentage", Some("Show numeric battery percentage next to the battery icon."), sw("sa-batt-pct", p, s.dock_battery_level, |st, v| st.dock_battery_level = v)),
                card(p, L::ChevronUp, "Compact System Tray", Some("Move extra tray icons into the overflow flyout."), sw("sa-tray-compact", p, s.dock_tray_compact, |st, v| st.dock_tray_compact = v)),
                card(p, L::Rows2, "Two-Row System Tray", Some("Stack tray icons across two compact rows."), sw("sa-tray-2row", p, s.dock_tray_two_rows, |st, v| st.dock_tray_two_rows = v)),
                section(p, "EASYBAR WIDGETS & MODULES - CHOOSE WHAT SHOWS ON EASYBAR"),
                card(p, L::AppWindow, "Active App Name & Window Menu", Some("Show the focused app name on EasyBar with quick window actions."), sw("sa-bar-app", p, tp.bar_show_app_name, |st, v| st.dock_top_pill.bar_show_app_name = v)),
                card(p, L::Music, "Centered Now Playing Pill", Some("Show a compact Now Playing track pill with Play/Pause & Next in the center of EasyBar."), sw("sa-bar-media", p, tp.bar_show_media, |st, v| st.dock_top_pill.bar_show_media = v)),
                card(p, L::Activity, "Live Telemetry Numbers on Stats Icons", Some("Display fixed-width CPU %, RAM %, temp, and wattage next to EasyBar's stats icons."), sw("sa-bar-stats-num", p, tp.bar_show_stats_numbers, |st, v| st.dock_top_pill.bar_show_stats_numbers = v)),
                card(p, L::Sun, "Inline Weather Chip", Some("Show weather icon & temperature on EasyBar (hover for full forecast text)."), sw("sa-bar-weather", p, tp.bar_show_weather, |st, v| st.dock_top_pill.bar_show_weather = v)),
                card(p, L::Mic, "Mic & Camera Privacy Indicator", Some("Show an indicator on EasyBar whenever an app accesses your microphone or webcam."), sw("sa-bar-privacy", p, tp.bar_show_privacy, |st, v| st.dock_top_pill.bar_show_privacy = v)),
                card(p, L::Coffee, "Keep-Awake Countdown Badge", Some("Show remaining minutes next to the Coffee icon when timed EasyAwake is active."), sw("sa-bar-awake", p, tp.bar_show_awake_timer, |st, v| st.dock_top_pill.bar_show_awake_timer = v)),
                card(p, L::Scissors, "Quick Screen Snip Button", Some("Add a 1-click Screen Snip icon to EasyBar."), sw("sa-bar-snip", p, tp.bar_show_quick_snip, |st, v| st.dock_top_pill.bar_show_quick_snip = v)),
                card(p, L::Moon, "Quick Dark / Light Mode Button", Some("Add a 1-click Windows Dark/Light appearance toggle icon to EasyBar."), sw("sa-bar-dark", p, tp.bar_show_quick_dark, |st, v| st.dock_top_pill.bar_show_quick_dark = v)),
                card(p, L::Zap, "Middle-Click Battery Power Mode Cycler", Some("Middle-click the EasyBar Battery icon to cycle Balanced / Performance / Efficiency."), sw("sa-bar-pwr-cyc", p, tp.bar_show_power_cycler, |st, v| st.dock_top_pill.bar_show_power_cycler = v)),
                card(p, L::Clock, "Clock Uptime & Week Details", Some("Hover or middle-click the EasyBar clock for uptime & week number."), sw("sa-bar-clk-det", p, tp.bar_show_clock_details, |st, v| st.dock_top_pill.bar_show_clock_details = v)),
                section(p, "EASYBAR BUILT-IN ITEMS - SHOW OR HIDE"),
            ]
            .into_iter()
            .chain(bar_core_items().into_iter().map(|it| card(p, it.1, it.2, Some(it.3), sw(it.0, p, (it.5)(&tp), it.6))))
            .collect::<Vec<_>>()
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
            vec![
                section(p, "DESKTOP EASYWIDGETS (REPLACEABLE • DRAG ANYWHERE)"),
                card(
                    p,
                    L::Clock,
                    "Desktop Clock Widget",
                    Some("Pin an animated, replaceable Clock widget on your desktop (drag anywhere across monitors)."),
                    sw("sa-wd-clk", p, wd.clock_enabled, |st, v| st.dock_widgets.clock_enabled = v),
                ),
                card(
                    p,
                    L::Palette,
                    "Clock Style (9 Carbon-Copy Designs)",
                    Some("Replace seamlessly between 3 Flip Clocks, 3 Skeleton Analog dials, and 3 Telemetry HUDs."),
                    dropdown("sa-wd-clk-style", p, wd.clock_style, clock_style_options(), |st, v| st.dock_widgets.clock_style = v),
                ),
                card(
                    p,
                    L::CloudSun,
                    "Animated Weather Station Widget",
                    Some("Show a live, particle-animated Weather Station widget on your desktop (drag anywhere)."),
                    sw("sa-wd-weather", p, wd.weather_enabled, |st, v| st.dock_widgets.weather_enabled = v),
                ),
                card(
                    p,
                    L::Globe,
                    "Weather Station Style (3 Carbon-Copy Designs)",
                    Some("Switch between Horizon Glass, Aether Celestial Station, and Atmos SYS-04 Barometer."),
                    dropdown("sa-wd-weather-style", p, wd.weather_style, weather_style_options(), |st, v| st.dock_widgets.weather_style = v),
                ),
                card(
                    p,
                    L::Music,
                    "Resonance Studio — Now Playing / Spotify Widget",
                    Some("Live album art, animated frequency waveform visualizer, playback controls & master volume bar."),
                    sw("sa-wd-np", p, wd.now_playing_enabled, |st, v| st.dock_widgets.now_playing_enabled = v),
                ),
                section(p, "WEATHER SOURCE & WIDGET POSITIONING"),
                card(
                    p,
                    L::MapPin,
                    "Use Windows Location for Weather",
                    Some("Automatically detect your local city for both EasyWidgets Weather and EasyBar's Weather chip."),
                    sw("sa-wd-loc", p, s.dock_weather_location, |st, v| st.dock_weather_location = v),
                ),
                card(
                    p,
                    L::Globe,
                    "Weather City Preset",
                    Some("Select a city for both EasyWidgets Weather and EasyBar Weather chip (or Automatic Location)."),
                    dropdown(
                        "sa-wd-city",
                        p,
                        city_choice,
                        vec![
                            ("", "Automatic (Windows Location)".into()),
                            ("London", "London".into()),
                            ("New York", "New York".into()),
                            ("Tokyo", "Tokyo".into()),
                            ("Dubai", "Dubai".into()),
                            ("Lahore", "Lahore".into()),
                            ("Karachi", "Karachi".into()),
                            ("Islamabad", "Islamabad".into()),
                        ],
                        |st, v| st.dock_weather_city = v.to_string(),
                    ),
                ),
                card(
                    p,
                    L::RefreshCw,
                    "Reset Widget Positions",
                    Some("Move Clock, Weather Station, and Resonance Studio back to their default positions."),
                    button("sa-wd-reset", p, "Reset Positions", |_, cx| {
                        settings::update(cx, |st| {
                            st.dock_widgets.clock_x = 48;
                            st.dock_widgets.clock_y = 64;
                            st.dock_widgets.weather_x = 316;
                            st.dock_widgets.weather_y = 64;
                            st.dock_widgets.now_playing_x = 48;
                            st.dock_widgets.now_playing_y = 336;
                        });
                    }),
                ),
            ]
        }
        Category::PowerStats => {
            let awake = rf_win::sysstatus::toggles::is_awake();
            let tp = s.dock_top_pill;
            let cons_desc = if cons.supported {
                "Limit battery charging to ~80% (Lenovo Bypass / Conservation Mode) directly without Lenovo Vantage."
            } else if cons.access_denied {
                "Lenovo EnergyDrv detected but requires elevated permissions."
            } else {
                "Lenovo EnergyDrv driver not detected on this machine."
            };
            let v_cons = view.clone();
            let v_rapid = view;
            vec![
                section(p, "EASYBATTERY — LENOVO CONSERVATION & BYPASS"),
                card(
                    p,
                    L::ShieldCheck,
                    "Bypass / Conservation Mode (80% Limit)",
                    Some(cons_desc),
                    switch("sa-conservation-mode", p, cons.conservation_on, move |_, cx| {
                        let target = !cons.conservation_on;
                        let v = v_cons.clone();
                        cx.spawn(async move |cx| {
                            let next = cx
                                .background_executor()
                                .spawn(async move {
                                    rf_win::dock::sysmon::set_conservation(target)
                                        .unwrap_or_else(|_| rf_win::dock::sysmon::query_conservation())
                                })
                                .await;
                            let _ = cx.update(|cx| {
                                let _ = v.update(cx, |me, cx| {
                                    me.conservation = next;
                                    cx.notify();
                                });
                            });
                        })
                        .detach();
                    }),
                ),
                card(
                    p,
                    L::Zap,
                    "Rapid Charge Mode",
                    Some("Enable Lenovo Rapid Charge for faster charging when Conservation Mode is off."),
                    switch("sa-rapid-charge", p, cons.rapid_charge_on, move |_, cx| {
                        let target = !cons.rapid_charge_on;
                        let v = v_rapid.clone();
                        cx.spawn(async move |cx| {
                            let next = cx
                                .background_executor()
                                .spawn(async move {
                                    rf_win::dock::sysmon::set_rapid_charge(target)
                                        .unwrap_or_else(|_| rf_win::dock::sysmon::query_conservation())
                                })
                                .await;
                            let _ = cx.update(|cx| {
                                let _ = v.update(cx, |me, cx| {
                                    me.conservation = next;
                                    cx.notify();
                                });
                            });
                        })
                        .detach();
                    }),
                ),
                section(p, "EASYAWAKE & EASYSTATS MENUS"),
                card(
                    p,
                    L::Coffee,
                    "EasyAwake (Keep Screen Awake)",
                    Some("Prevent Windows display timeout and system sleep. Also accessible from the expanded Top Pill island."),
                    switch("sa-easyawake", p, awake, move |_, cx| {
                        rf_win::sysstatus::toggles::set_awake(!awake);
                        cx.refresh_windows();
                    }),
                ),
                card(
                    p,
                    L::Thermometer,
                    "Temperature Unit",
                    Some("Choose Celsius (°C) or Fahrenheit (°F) for CPU, GPU, Sensors, Battery temperature, and Heat Guard."),
                    dropdown(
                        "sa-temp-unit",
                        p,
                        s.temp_unit_fahrenheit,
                        vec![
                            (false, "Celsius (°C)".into()),
                            (true, "Fahrenheit (°F)".into()),
                        ],
                        |st, v| st.temp_unit_fahrenheit = v,
                    ),
                ),
                card(
                    p,
                    L::Gauge,
                    "Show EasyStats Menus in Idle Pill",
                    Some("Display the EasyStats Menus icon inside the unhovered medium Top Pill."),
                    sw("sa-idle-sysmon-power", p, tp.show_sysmon_in_idle, |st, v| st.dock_top_pill.show_sysmon_in_idle = v),
                ),
                section(p, "EASYSTATS, CONTROL CENTRE & SHELL MODULES"),
                card(p, L::BellOff, "Do Not Disturb (DND)", Some("Suppress notification badges across EasyBar, Notifications header, and Control Centre Focus."), sw("sa-dnd", p, s.dock_dnd, |st, v| st.dock_dnd = v)),
                card(p, L::VolumeX, "Per-App Mute in Control Centre Mixer", Some("Show a 1-click mute button next to each app slider in Control Centre App Mixer."), sw("sa-mixer-mute", p, s.dock_mixer_mute, |st, v| st.dock_mixer_mute = v)),
                card(p, L::Fan, "GPU Fan % in EasyStats Menus", Some("Display NVIDIA GPU fan percentage in the EasyStats Sensors tab."), sw("sa-sysmon-fan", p, s.dock_sysmon_gpu_fan, |st, v| st.dock_sysmon_gpu_fan = v)),
                card(p, L::HardDrive, "All Fixed Drives in EasyStats Menus", Some("Show all fixed drives instead of C:\\ only in EasyStats Menus."), sw("sa-sysmon-drives", p, s.dock_sysmon_all_drives, |st, v| st.dock_sysmon_all_drives = v)),
                card(p, L::X, "End Task Button on Top Processes", Some("Allow ending high-CPU or high-memory processes directly from EasyStats Menus."), sw("sa-sysmon-end", p, s.dock_sysmon_end_task, |st, v| st.dock_sysmon_end_task = v)),
                card(p, L::Wifi, "Live Network Rx/Tx Throughput", Some("Display live download/upload speeds in EasyStats Menus and Control Centre Network."), sw("sa-sysmon-net", p, s.dock_sysmon_net_speed, |st, v| st.dock_sysmon_net_speed = v)),
                card(p, L::Play, "Interactive Media Timeline Scrubbing", Some("Click the Control Centre media progress bar to seek playback position."), sw("sa-media-scrub", p, s.dock_media_scrub, |st, v| st.dock_media_scrub = v)),
                card(p, L::Maximize2, "Quick Window Snap & Move Actions", Some("Add Snap Left/Right, Fit to Screen, and Move to Monitor to dock app menus."), sw("sa-win-snap", p, s.dock_win_snap_actions, |st, v| st.dock_win_snap_actions = v)),
                card(p, L::Timer, "Calendar Focus / Pomodoro Timer", Some("Show a built-in Focus / Pomodoro countdown timer inside the Calendar flyout."), sw("sa-cal-timer", p, s.dock_cal_timer, |st, v| st.dock_cal_timer = v)),
                card(p, L::Volume2, "Scroll App Icon for Volume", Some("Scroll the mouse wheel over a running dock app icon to adjust its volume."), sw("sa-scroll-vol", p, s.dock_scroll_volume, |st, v| st.dock_scroll_volume = v)),
                card(p, L::Monitor, "Show Desktop Strip", Some("Show the thin Show Desktop strip at the far end of the bar/dock."), sw("sa-show-desk", p, s.dock_show_desktop, |st, v| st.dock_show_desktop = v)),
                card(p, L::Sparkles, "Start Menu Recommended Files", Some("Show recent documents in the Start & Search flyout."), sw("sa-start-rec", p, s.dock_start_recommended, |st, v| st.dock_start_recommended = v)),
            ]
        }
        Category::System => {
            let mot = s.dock_motion;
            let exp_pos = ((mot.expand_ms.clamp(160, 600) - 160) / 20) as u8;
            let col_pos = ((mot.collapse_ms.clamp(140, 500) - 140) / 20) as u8;
            let bnc_pos = (mot.spring_bounce_pct.min(25) / 5) as u8;
            let hov_pos = ((mot.hover_ms.clamp(80, 360) - 80) / 20) as u8;
            vec![
            section(p, "EASYSHELL LIFECYCLE"),
            card(p, L::Power, "Enable EasyShell", Some("Start or stop the EasyShell overlay process."), sw("sa-dock-enabled", p, s.dock_enabled, |st, v| {
                st.dock_enabled = v;
                if !v {
                    // Secondary safety net: after giving EasyShell 1.2s to stop cleanly, verify Windows taskbar & auto-hide are restored.
                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(1200));
                        crate::shell::taskbar_hide::emergency_restore_now();
                    });
                }
            })),
            card(
                p,
                L::Play,
                "Start EasyShell at Windows Startup",
                Some("Automatically launch EasyShell when you sign in to Windows (path updates automatically if you move the executable)."),
                switch("sa-run-at-startup", p, run_at_startup, on_startup_toggle),
            ),
            card(p, L::EyeOff, "Hide Windows Taskbar", Some("Hide the built-in Windows taskbar while EasyShell is running."), sw("sa-hide-tb", p, s.shell_hide_taskbar, |st, v| st.shell_hide_taskbar = v)),
            card(
                p,
                L::RotateCcw,
                "Restore Windows Taskbar",
                Some("Immediately show the Windows taskbar, restore work areas, and reset Explorer auto-hide."),
                div()
                    .id("sa-restore-taskbar-btn")
                    .px(px(12.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(p.content_bg)
                    .border_1()
                    .border_color(p.border)
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.hover))
                    .on_click(|_, _, _| {
                        crate::shell::taskbar_hide::emergency_restore_now();
                    })
                    .child("Restore Now")
                    .into_any_element(),
            ),
            card(p, L::Monitor, "Show on All Monitors", Some("Display EasyShell across every connected monitor."), sw("sa-all-mons", p, s.dock_all_monitors, |st, v| st.dock_all_monitors = v)),
            section(p, "CLASSIC BEHAVIOUR & ANIMATIONS"),
            card(p, L::ArrowDownToLine, "Auto-Hide (Classic Mode)", Some("Automatically tuck the classic dock away when idle."), sw("sa-autohide", p, s.dock_autohide, |st, v| st.dock_autohide = v)),
            card(p, L::Maximize, "Reserve Screen Space (Classic Mode)", Some("Keep maximized windows from overlapping the classic dock."), sw("sa-reserve", p, s.dock_reserve, |st, v| st.dock_reserve = v)),
            card(
                p,
                L::Zap,
                "Animations",
                Some("Control transition and hover motion."),
                dropdown(
                    "sa-anim",
                    p,
                    s.animations,
                    vec![(AnimPref::System, "System".into()), (AnimPref::On, "On".into()), (AnimPref::Off, "Off".into())],
                    |st, v| st.animations = v,
                ),
            ),
            section(p, "APPLE HIG SPRING MOTION"),
            live_slider_row(
                p,
                18,
                L::Zap,
                "Expand Animation Speed",
                "Spring response time when opening the Edge Panel and Top Pill (lower = snappier, higher = silkier).",
                format!("{} ms", mot.expand_ms.clamp(160, 600)),
                exp_pos,
                22,
                5,
                Rc::new(|cx| ((cx.global::<Settings>().dock_motion.expand_ms.clamp(160, 600) - 160) / 20) as u8),
                Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_motion.expand_ms = u32::from(pos) * 20 + 160)),
                cx,
            ),
            live_slider_row(
                p,
                19,
                L::Zap,
                "Collapse Animation Speed",
                "Critically damped exit spring response when closing the Edge Panel and Top Pill.",
                format!("{} ms", mot.collapse_ms.clamp(140, 500)),
                col_pos,
                18,
                5,
                Rc::new(|cx| ((cx.global::<Settings>().dock_motion.collapse_ms.clamp(140, 500) - 140) / 20) as u8),
                Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_motion.collapse_ms = u32::from(pos) * 20 + 140)),
                cx,
            ),
            live_slider_row(
                p,
                20,
                L::Activity,
                "Spring Bounce (Expand)",
                "0% = Apple Smooth (critically damped, zero overshoot); 10-25% = Snappy organic bounce on expand.",
                if mot.spring_bounce_pct == 0 { "Smooth (0%)".into() } else { format!("{}%", mot.spring_bounce_pct.min(25)) },
                bnc_pos,
                5,
                1,
                Rc::new(|cx| (cx.global::<Settings>().dock_motion.spring_bounce_pct.min(25) / 5) as u8),
                Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_motion.spring_bounce_pct = (pos * 5).min(25))),
                cx,
            ),
            live_slider_row(
                p,
                21,
                L::SlidersHorizontal,
                "Hover Magnification Speed",
                "Spring response time when hovering across app icons on the dock.",
                format!("{} ms", mot.hover_ms.clamp(80, 360)),
                hov_pos,
                14,
                3,
                Rc::new(|cx| ((cx.global::<Settings>().dock_motion.hover_ms.clamp(80, 360) - 80) / 20) as u8),
                Rc::new(|pos, cx| settings::update_live(cx, |st| st.dock_motion.hover_ms = u32::from(pos) * 20 + 80)),
                cx,
            ),
            section(p, "RESET"),
            shell(p)
                .child(crate::settings_view::card_body(
                    p,
                    L::RotateCcw,
                    "Reset EasyDock Settings".into(),
                    Some("Restore layout mode, Edge Panel dimensions, Top Pill, motion, and opacity settings to defaults.".into()),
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
        ]
        }
        Category::Help => {
            let help_card = |icon: L, title: &'static str, body: &'static str| {
                h_flex()
                    .w_full()
                    .p_3p5()
                    .gap_3()
                    .items_start()
                    .rounded(px(8.))
                    .bg(p.content_bg)
                    .border_1()
                    .border_color(p.divider)
                    .child(div().pt_0p5().child(Icon::new(icon).size(px(16.)).text_color(p.accent)))
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
                            .child(div().text_xs().text_color(p.text_secondary).child(body)),
                    )
                    .into_any_element()
            };
            vec![
                section(p, "LAYOUT & NAVIGATION"),
                help_card(
                    L::Monitor,
                    "macOS Menu Bar Mode vs. Top Pill",
                    "In Top Pill & Menu Bar, toggle macOS Menu Bar Mode to replace the floating Top Pill with a full-width top bar. It registers a native Windows AppBar so maximized windows stop cleanly below it and never go under or above it. Every tool (Start, Search, EasyAwake, EasyStats Menus, EasyBattery, Tray, Control Centre, Calendar, Notifications) has its own dedicated icon.",
                ),
                help_card(
                    L::PanelRight,
                    "Apps Edge Panel (Invisible Handle & 1px Width)",
                    "The vertical Apps Edge Panel sits on the Left or Right screen edge and opens smoothly on hover. Under Layout & Mode you can adjust its collapsed handle width down to 1 px (default 4 px) or turn off 'Show Edge Panel Handle' to make the trigger strip completely invisible while still opening on edge hover.",
                ),
                section(p, "EASYSTATS MENUS, EASYBATTERY & EASYAWAKE"),
                help_card(
                    L::Gauge,
                    "EasyStats Menus (CPU, Memory & Sensors)",
                    "Click the gauge icon on the Top Pill or Menu Bar to open EasyStats Menus. Switch tabs at the top between CPU (live User/System history graph, per-core rings, Top 5 CPU processes, GPU rings, Load, Uptime), Memory (Pressure & multi-segment RAM ring, App/Wired/Cached/Free, Top 5 RAM processes, Swap, Disk), and Sensors (CPU/GPU temp rings, thermal zones, Power, Voltage, Current, Frequency).",
                ),
                help_card(
                    L::BatteryCharging,
                    "EasyBattery (Bypass, Top Up & 40°C Heat Guard)",
                    "Switch to the Battery tab (or click the battery icon in Menu Bar mode) to open EasyBattery. 'Bypass' toggles Lenovo Conservation Mode (~80% charge limit) directly via EnergyDrv without Lenovo Vantage. 'Top Up' disables Bypass and forces charging to 100% (overriding Heat Guard). Click the Laptop icon (3 badge) to expand the curved Sankey power flow, or click the Grid icon for Health, Cycles, Capacity, Voltage, 40°C Heat Guard, and EasyAwake.",
                ),
                help_card(
                    L::Coffee,
                    "EasyAwake (Keep Screen Awake)",
                    "Click the Coffee icon on the expanded Top Pill / Menu Bar (or toggle it in EasyStats & Power) to keep your display awake and prevent Windows sleep. The icon glows amber while active.",
                ),
                section(p, "THEMES & WINDOWS STARTUP"),
                help_card(
                    L::CloudSnow,
                    "Translucent Glass & Seasonal Snow Theme",
                    "Under Appearance & Theme, choose Dark, Light, OLED Black, Acrylic, or Translucent glass and tune opacity. Toggle 'Seasonal Snow Theme' anytime to enable or disable winter snow decorations on the dock.",
                ),
                help_card(
                    L::Power,
                    "Windows Startup & Automatic Path Refresh",
                    "Enable 'Start EasyShell at Windows Startup' under System & Behavior. EasyShell writes a per-user Windows Run entry pointing to the main EasyShell executable and automatically refreshes the path whenever you launch EasyShell from a new folder.",
                ),
            ]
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
            build_live_search_cards(
                &query_trimmed,
                &p,
                &s,
                run_at_startup,
                on_startup_toggle,
                self.conservation,
                cx.entity().downgrade(),
                cx,
            )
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

        let mut tab_elements: Vec<AnyElement> = Vec::new();
        for cat in Category::ALL {
            let selected = !searching && cat == active;
            tab_elements.push(
                h_flex()
                    .id(("sa-tab", cat as usize))
                    .relative()
                    .h(px(36.))
                    .px_3()
                    .gap_2()
                    .items_center()
                    .rounded(px(9.))
                    .cursor_pointer()
                    .when(selected, |d| {
                        d.bg(p.selection)
                            .border_1()
                            .border_color(p.selection_border)
                            .child(
                                div()
                                    .absolute()
                                    .left(px(10.))
                                    .right(px(10.))
                                    .bottom(px(0.))
                                    .h(px(2.5))
                                    .rounded_full()
                                    .bg(p.accent),
                            )
                    })
                    .when(!selected, |d| d.hover(|st| st.bg(p.hover)))
                    .child(Icon::new(cat.icon()).size(px(14.5)).text_color(if selected { p.accent } else { p.text_secondary }))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(if selected { FontWeight::BOLD } else { FontWeight::MEDIUM })
                            .text_color(if selected { p.text } else { p.text_secondary })
                            .child(cat.tab_label()),
                    )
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
            .w(px(260.))
            .h(px(34.))
            .px_3()
            .gap_2()
            .items_center()
            .rounded(px(9.))
            .bg(p.content_bg)
            .border_1()
            .border_color(p.border)
            .child(Icon::new(L::Search).size(px(14.)).text_color(p.text_secondary))
            .child(div().flex_1().min_w_0().child(crate::text_menu::input(&self.search_input).appearance(false)))
            .when(searching, |d| {
                d.child(
                    div()
                        .id("sa-search-clear")
                        .w(px(20.))
                        .h(px(20.))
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
                        .child(Icon::new(L::X).size(px(12.)).text_color(p.text_secondary)),
                )
            });

        let logo_small = app_logo_image().map(|im| gpui_kit::img(im).size(px(18.)).rounded(px(4.)).into_any_element());
        let logo_hero = app_logo_image().map(|im| gpui_kit::img(im).size(px(36.)).rounded(px(9.)).into_any_element());

        let dock_on = s.dock_enabled;
        let bar_on = s.dock_layout_mode == DockLayoutMode::EdgeAndTopPill && s.dock_top_pill.menu_bar_mode;
        let tb_hidden = s.shell_hide_taskbar;
        let cons_on = self.conservation.conservation_on;
        let cons_supported = self.conservation.supported;
        let view_weak = cx.entity().downgrade();

        let quick_pill = |id: &'static str, icon: L, label: &'static str, state: &'static str, lit: bool| {
            h_flex()
                .id(id)
                .flex_1()
                .h(px(46.))
                .px_3()
                .gap_2p5()
                .items_center()
                .rounded(px(11.))
                .bg(if lit { p.selection } else { p.hover })
                .border_1()
                .border_color(if lit { p.selection_border } else { p.border })
                .cursor_pointer()
                .hover(|st| st.bg(p.pressed))
                .child(
                    div()
                        .w(px(28.))
                        .h(px(28.))
                        .rounded(px(8.))
                        .bg(p.content_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(Icon::new(icon).size(px(14.5)).text_color(if lit { p.accent } else { p.text_secondary })),
                )
                .child(
                    v_flex()
                        .min_w_0()
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(label))
                        .child(div().text_size(px(10.5)).text_color(if lit { p.accent } else { p.text_secondary }).child(state)),
                )
        };

        let quick_strip = h_flex()
            .w_full()
            .gap_2p5()
            .pb_1()
            .child(quick_pill("sa-q-shell", L::Power, "EasyShell", if dock_on { "Active" } else { "Paused" }, dock_on).on_click(move |_, _, cx| {
                let next = !dock_on;
                settings::update(cx, |st| st.dock_enabled = next);
                if !next {
                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(1200));
                        crate::shell::taskbar_hide::emergency_restore_now();
                    });
                }
            }))
            .child(quick_pill("sa-q-bar", L::PanelTop, "EasyBar", if bar_on { "Enabled" } else { "Top Pill" }, bar_on).on_click(move |_, _, cx| {
                settings::update(cx, |st| {
                    st.dock_layout_mode = DockLayoutMode::EdgeAndTopPill;
                    st.dock_top_pill.menu_bar_mode = !bar_on;
                });
            }))
            .child(quick_pill("sa-q-tb", L::EyeOff, "Taskbar", if tb_hidden { "Hidden" } else { "Visible" }, tb_hidden).on_click(move |_, _, cx| {
                settings::update(cx, |st| st.shell_hide_taskbar = !tb_hidden);
            }))
            .when(cons_supported, |d| {
                let v = view_weak.clone();
                d.child(quick_pill("sa-q-bypass", L::ShieldCheck, "Bypass 80%", if cons_on { "Active" } else { "Off" }, cons_on).on_click(move |_, _, cx| {
                    let target = !cons_on;
                    let v = v.clone();
                    cx.spawn(async move |cx| {
                        let next = cx
                            .background_executor()
                            .spawn(async move {
                                rf_win::dock::sysmon::set_conservation(target)
                                    .unwrap_or_else(|_| rf_win::dock::sysmon::query_conservation())
                            })
                            .await;
                        let _ = cx.update(|cx| {
                            let _ = v.update(cx, |me, cx| {
                                me.conservation = next;
                                cx.notify();
                            });
                        });
                    })
                    .detach();
                }))
            });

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
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        // Top Header Bar: Brand + Live Search + Quick Launch & Taskbar Restore
                        h_flex()
                            .w_full()
                            .px_5()
                            .py_3()
                            .gap_3()
                            .items_center()
                            .bg(p.sidebar_bg)
                            .border_b_1()
                            .border_color(p.divider)
                            .child(
                                h_flex()
                                    .gap_2p5()
                                    .items_center()
                                    .children(logo_hero)
                                    .child(
                                        v_flex()
                                            .gap_0p5()
                                            .child(div().text_sm().font_weight(FontWeight::BOLD).child("EasyShell Hub"))
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .w(px(7.))
                                                            .h(px(7.))
                                                            .rounded_full()
                                                            .bg(if dock_on { rgb(0x22C55E) } else { rgb(0x64748B) }),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(p.text_secondary)
                                                            .child(format!("{} · v{}", if dock_on { "Active" } else { "Paused" }, env!("CARGO_PKG_VERSION"))),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(div().flex_1())
                            .child(search_bar)
                            .child(
                                h_flex()
                                    .id("sa-launch-dock")
                                    .h(px(34.))
                                    .px_3()
                                    .gap_1p5()
                                    .items_center()
                                    .rounded(px(9.))
                                    .bg(p.selection)
                                    .border_1()
                                    .border_color(p.selection_border)
                                    .hover(|st| st.bg(p.pressed))
                                    .cursor_pointer()
                                    .child(Icon::new(L::Power).size(px(13.5)).text_color(p.accent))
                                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child("Restart"))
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
                                    .h(px(34.))
                                    .px_3()
                                    .gap_1p5()
                                    .items_center()
                                    .rounded(px(9.))
                                    .bg(p.content_bg)
                                    .border_1()
                                    .border_color(p.border)
                                    .hover(|st| st.bg(p.hover))
                                    .cursor_pointer()
                                    .child(Icon::new(L::RotateCcw).size(px(13.)).text_color(p.text_secondary))
                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(p.text).child("Taskbar"))
                                    .on_click(|_, _, _| {
                                        crate::shell::taskbar_hide::emergency_restore_now();
                                    }),
                            ),
                    )
                    .child(
                        // Proper Horizontal Tab Bar
                        h_flex()
                            .w_full()
                            .px_5()
                            .py_2()
                            .gap_1p5()
                            .flex_wrap()
                            .items_center()
                            .bg(p.sidebar_bg)
                            .border_b_1()
                            .border_color(p.divider)
                            .children(tab_elements),
                    )
                    .child(
                        div()
                            .id("sa-content-scroll")
                            .flex_1()
                            .w_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .px_7()
                            .py_5()
                            .child(
                                v_flex()
                                    .mx_auto()
                                    .w_full()
                                    .max_w(px(820.))
                                    .gap_3()
                                    .when(!searching, |d| d.child(quick_strip))
                                    .when(searching, |d| {
                                        let count = search_cards.len();
                                        d.child(
                                            v_flex()
                                                .pb_2()
                                                .gap_1()
                                                .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(format!("Search: \"{}\"", self.search_query.trim())))
                                                .child(div().text_sm().text_color(p.text_secondary).child(format!("{count} live setting(s) found — toggle or change them directly below."))),
                                        )
                                        .when(count == 0, |d| {
                                            d.child(
                                                div()
                                                    .p_5()
                                                    .rounded(px(10.))
                                                    .bg(p.content_bg)
                                                    .border_1()
                                                    .border_color(p.border)
                                                    .text_sm()
                                                    .text_color(p.text_secondary)
                                                    .child("No matching settings found. Try \"emperor\", \"translucent\", \"easybar\", \"bypass\", \"fahrenheit\", \"snow\", \"width\", or \"taskbar\"."),
                                            )
                                        })
                                        .children(search_cards)
                                    })
                                    .when(!searching, |d| {
                                        d.child(
                                            h_flex()
                                                .pb_3()
                                                .mb_1()
                                                .gap_3()
                                                .items_center()
                                                .border_b_1()
                                                .border_color(p.divider)
                                                .child(
                                                    div()
                                                        .w(px(40.))
                                                        .h(px(40.))
                                                        .rounded(px(11.))
                                                        .bg(p.selection)
                                                        .border_1()
                                                        .border_color(p.selection_border)
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .flex_shrink_0()
                                                        .child(Icon::new(active.icon()).size(px(19.)).text_color(p.accent)),
                                                )
                                                .child(
                                                    v_flex()
                                                        .gap_0p5()
                                                        .child(div().text_size(px(21.)).font_weight(FontWeight::BOLD).child(active.title()))
                                                        .child(div().text_sm().text_color(p.text_secondary).child(active.subtitle())),
                                                ),
                                        )
                                        .children(items)
                                    }),
                            ),
                    ),
            )
    }
}
