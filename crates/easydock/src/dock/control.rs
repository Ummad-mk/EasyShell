//! Starting and stopping the dock process from the main rustyfiles, and the dock's side of that conversation.
//!
//! The dock is its own process (`rustyfiles.exe --dock`), a single instance of its own group ("rustyfiles-dock": a named mutex and a
//! named pipe, the same plumbing the main app uses, with the settings-folder suffix so a test copy has a dock of its own). The pipe is
//! also how it is found and told things: a one-word message per line.
//!
//! * `ping`    - "are you there?" (the answer is only that the pipe could be written to)
//! * `reload`  - the settings file changed: read it again
//! * `stop`    - undo everything and exit
//! * `restart` - stop as for `stop`, and start again at once (`rustyfiles --shell-restart`): as the Windows shell the guard starts
//!   it again (exit code 77, which the guard does not count as a crash); beside Explorer it starts a new dock itself
//! * `size <stamp> <permille> <0|1>` - the Dock page's slider moved (1: it was let go): follow it now, without waiting for the file
//!   (`rf_win::dock::size_live`)
//!
//! The dock KEEPS RUNNING when rustyfiles' window closes or rustyfiles quits: it is the user's taskbar. It stops only when the
//! switch in Settings goes off (a `stop` message), when it is asked to from outside the same way, or when Windows ends the session.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::settings::Settings;

/// The single-instance group of the dock.
pub const APP: &str = "easydock";

/// What a message on the dock's pipe asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Stop,
    /// Stop and start again (`rustyfiles --shell-restart`).
    Restart,
    Reload,
    OpenSettings,
    /// The size slider moved or was let go.
    Size(rf_win::dock::size_live::Msg),
    /// A test run only (a dock started with `RUSTYFILES_TOASTS_FAKE`, whose notifications are made up): open or close the bell's
    /// panel. The bell itself follows the real pointer and buttons, so a script cannot press it.
    ToggleNotifications,
    /// A test run only (as `ToggleNotifications`): open or close the clock's panel, which follows the real pointer too.
    ToggleCalendar,
    /// The Hub's EasyAwake switch.
    Awake(bool),
    /// "ping", the hello of a second `--dock` launch, or anything unknown: nothing to do.
    Nothing,
}

pub fn parse_command(line: &str) -> Command {
    match line.trim() {
        "stop" => Command::Stop,
        "restart" => Command::Restart,
        "reload" => Command::Reload,
        "settings" => Command::OpenSettings,
        "awake on" => Command::Awake(true),
        "awake off" => Command::Awake(false),
        "notifications" if rf_win::toasts::fake_from_env().is_some() => Command::ToggleNotifications,
        "calendar" if rf_win::toasts::fake_from_env().is_some() => Command::ToggleCalendar,
        other => rf_win::dock::size_live::parse_message(other).map_or(Command::Nothing, Command::Size),
    }
}

/// What the main rustyfiles does about the dock for a given setting and a given state of the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Start,
    Stop,
    /// Running and wanted: tell it to read the settings again (a city or the reserved space may have changed).
    Reload,
    Nothing,
}

/// `switched_off`: this very change turned the switch off. A process whose copy of the switch is merely off (it read the file before
/// the dock wrote it, or there was no file yet) must not stop a running dock with a change that has nothing to do with it.
pub fn plan(wanted: bool, running: bool, switched_off: bool) -> Step {
    match (wanted, running) {
        (true, false) => Step::Start,
        (true, true) => Step::Reload,
        (false, true) if switched_off => Step::Stop,
        // (the dock reads the file: when the switch is off there it stops by itself, `host::switch_stops`)
        (false, true) => Step::Reload,
        (false, false) => Step::Nothing,
    }
}

/// `EASYDOCK_NO_DOCK=1` (or legacy `RUSTYFILES_NO_DOCK`): disable starting or stopping a dock host (tests).
fn disabled_by_environment() -> bool {
    std::env::var_os("EASYDOCK_NO_DOCK")
        .or_else(|| std::env::var_os("RUSTYFILES_NO_DOCK"))
        .is_some_and(|v| !v.is_empty() && v != "0")
}

/// Whether this process may send the size slider's numbers to a dock: not a side process, not when `RUSTYFILES_NO_DOCK` is set, and not
/// when `RUSTYFILES_CONFIG_DIR` is (a test copy). WHY THE LAST: the pipe's name is the same for every copy, so a test copy would resize
/// the user's own dock with a number from its own test settings, and the user's dock, reading its real file, would keep that number for
/// a while. `sync_process` only asks the dock to read the file again, which can do no such harm.
pub fn may_send_size() -> bool {
    may_send_size_in(false, disabled_by_environment(), std::env::var_os("EASYDOCK_CONFIG_DIR").or_else(|| std::env::var_os("COOLDOCK_CONFIG_DIR")).is_some_and(|d| !d.is_empty()))
}

fn may_send_size_in(side_process: bool, no_dock: bool, config_dir_override: bool) -> bool {
    !side_process && !no_dock && !config_dir_override
}

/// Whether a dock process answers on its pipe right now.
pub fn is_running() -> bool {
    rf_win::single_instance::send_to(APP, "ping")
}

/// Resolves the dock binary to spawn: when invoked from `EasyDockHub.exe`, launches the sibling `EasyDock.exe`.
pub(crate) fn dock_target_exe(current: &std::path::Path) -> std::path::PathBuf {
    let is_hub = current
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| {
            s.eq_ignore_ascii_case("easyspacehub") || s.eq_ignore_ascii_case("easyshellhub")
                || s.eq_ignore_ascii_case("easydockhub")
                || s.eq_ignore_ascii_case("cool-dock-settings")
        });
    if is_hub {
        for candidate in ["EasySpace.exe", "EasyShell.exe", "EasyDock.exe"] {
            let sibling = current.with_file_name(candidate);
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    current.to_path_buf()
}

/// Starts the process. It outlives this one (its own process group, no console).
fn start_process() -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    let exe = dock_target_exe(&std::env::current_exe()?);
    std::process::Command::new(exe)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map(|_| ())
}

/// Launches or cleanly restarts the standalone sibling `EasyDock.exe` process from `EasyDockHub`.
/// Stopping any older running instance first ensures the exact sibling binary next to `EasyDockHub.exe` is started.
pub fn launch_or_restart_dock() {
    std::thread::spawn(|| {
        if is_running() {
            let _ = rf_win::single_instance::send_to(APP, "stop");
            // Ending takes a few seconds on a busy PC (the taskbar is given back first). A dock started before that finds the old
            // one still there and ends at once, which left no dock at all.
            let mut gone = false;
            for _ in 0..300 {
                std::thread::sleep(Duration::from_millis(50));
                if !is_running() && !rf_win::single_instance::is_announced(APP) {
                    gone = true;
                    break;
                }
            }
            if !gone {
                log::warn!("dock: the running dock did not end in 15 s; no new one is started");
                return;
            }
        }
        if let Err(e) = start_process() {
            log::warn!("dock: cannot launch EasySpace.exe: {e}");
        }
    });
}

/// One decision at a time (the start-up thread and the settings thread may both come here).
static BUSY: Mutex<()> = Mutex::new(());

/// When this process last started a dock, and what that dock was told to read: a process that has just been started has no pipe
/// yet, and the "turn it off" that comes in that window must still reach it.
struct Told {
    started: Option<Instant>,
    keys: Option<Keys>,
}

static TOLD: Mutex<Told> = Mutex::new(Told { started: None, keys: None });

/// The settings the dock process acts on. A save that changes none of them does not need the dock to read the file again. The look of
/// the glass (the four HyperGlass sliders), the growth of the icons and the animations setting are the dock's too: it draws its own
/// glass with the engine's process-wide look and decides by the animations setting whether sizes ease or jump.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    pub reserve: bool,
    pub position: crate::settings::DockPosition,
    pub city: String,
    /// The weather from the PC's position: the running dock must start (or stop) asking Windows for it.
    pub weather_location: bool,
    /// Frost, tint, refraction, saturation.
    pub look: [u8; 4],
    pub magnify: crate::settings::DockMagnify,
    pub animations: crate::settings::AnimPref,
    /// Whether the logo and the search field open our own Start panel, and the right island's symbols our own control centre: the dock
    /// reads both from the file when it opens a panel, so a switch in Settings must reach it.
    pub own_start: bool,
    pub own_control_centre: bool,
    /// The clock opens our own calendar and the bell our own notification panel (else Win+N): read from the file when they open.
    pub own_calendar: bool,
    pub own_notifications: bool,
    /// The right island's own buttons: their order and which are hidden. The island draws them from the settings it holds.
    pub status: [Vec<String>; 2],
    /// The side islands are as tall as the middle one: the running dock lays its islands out again.
    pub side_tall: bool,
    /// The New Year's decorations (snow on the islands): the islands are drawn again.
    pub seasonal: bool,
    pub side_same: bool,
    pub side_size: u8,
    /// The compact tray: the running dock lays its tray strip out again.
    pub tray_compact: bool,
    /// The tray in two rows: the same.
    pub tray_two_rows: bool,
    /// The "Show desktop" strip and the names under the icons: the islands are drawn again.
    pub show_desktop: bool,
    /// The clock's seconds: the right island's clock changes its text and its pace.
    pub clock_seconds: bool,
    /// The battery's percentage and colour: the right island is drawn again.
    pub battery_level: bool,
    pub labels: bool,
    pub pins_left: bool,
    /// The bottom dock's apps beside Start and search (issue 2004): the islands are laid out again.
    pub apps_left: bool,
    /// The previews and the menu of the middle island's icons: read from the file when they are asked for.
    pub hover_previews: bool,
    pub app_menu: bool,
    /// The room between the islands opens the dock's menu on a right click: the running dock makes or removes the windows for it.
    pub gap_menu: bool,
    /// The middle island is thin while a window is maximised: the running dock starts or stops following the windows when it reads the file.
    pub thin_when_maximized: bool,
    /// The thin middle island is also narrower (issue 998): the running dock lays itself out again when it reads the file.
    pub compact_when_thin: bool,
    /// Backdrop strip behind the Dock while a window is maximised and space is reserved.
    pub maximized_backdrop: crate::settings::DockMaximizedBackdrop,
    /// Keep the backdrop bar active even without a maximised window (issue 984).
    pub backdrop_always: bool,
    /// The Start panel's "Önerilenler" section: read from the settings when the panel opens.
    pub start_recommended: bool,
    /// The Start panel grows out of the left island: read from the settings when the panel opens.
    pub start_grow: bool,
    /// The dock's size: the islands, the icons and everything else change with it, so the running dock must read the file again.
    pub size: super::size_pref::DockSizePref,
    /// A dock on every monitor, and which dock shows which app: the running dock opens or closes the other monitors' docks and filters
    /// its apps when it reads the file.
    pub all_monitors: bool,
    pub apps_where: crate::settings::DockAppsWhere,
    /// The middle island's places, ignored apps and line between pinned and running apps: the island is built again when they change.
    pub middle_shape: (bool, bool, bool, String),
    /// Which of the dock's five parts run (`parts::run_flags`), in this order: desktop cover, hiding Windows' taskbar, the Windows key,
    /// Alt+Tab, the tray host. The dock starts or stops each of them when it reads the file, so the reload must not wait for its 5 s
    /// look at the file's date. These are the RESULT of the one switch and each part's own value, so the one switch moves all five.
    pub shell: [bool; 5],
    /// The islands' corner radius: the running dock lays its islands out again.
    pub corner_radius: u8,
    /// The previews' size: read when a preview opens.
    pub preview_size: u8,
    /// Transparent desktop cover + shell-mode wallpaper host (issues #1310, #961, #332): must reach the running cover immediately.
    pub desktop_live_wallpaper: bool,
    pub desktop_video_path: String,
    pub desktop_video_paused: bool,
    pub theme: crate::settings::ThemePref,
    pub translucent_opacity_pct: u8,
    pub opaque: bool,
    pub adaptive_tone: bool,
    pub layout_mode: crate::settings::DockLayoutMode,
    pub edge_side: crate::settings::EdgePanelSide,
    pub edge_handle: [u16; 5],
    pub top_pill: [u16; 8],
    pub motion: [u16; 4],
    pub bar_flags: u32,
    pub menu_bar_mode: bool,
    pub menu_bar_theme: Option<crate::settings::ThemePref>,
    pub hub_theme: crate::settings::ThemePref,
    pub backdrop: crate::settings::BackdropPref,
    pub bar_opaque: Option<bool>,
    pub bar_opacity_pct: Option<u8>,
    pub bar_adaptive_tone: Option<bool>,
    pub handle_visible: bool,
    pub dnd: bool,
    pub widgets: crate::settings::EasyWidgetsSettings,
}

impl Keys {
    pub fn of(s: &Settings) -> Keys {
        let tp = s.dock_top_pill;
        let bar_flags = [
            tp.bar_show_app_name,
            tp.bar_show_media,
            tp.bar_show_stats_numbers,
            tp.bar_show_weather,
            tp.bar_show_privacy,
            tp.bar_show_awake_timer,
            tp.bar_show_quick_snip,
            tp.bar_show_quick_dark,
            tp.bar_show_power_cycler,
            tp.bar_show_clock_details,
            tp.bar_show_start,
            tp.bar_show_brand,
            tp.bar_show_search,
            tp.bar_show_stats_cpu,
            tp.bar_show_stats_mem,
            tp.bar_show_stats_sensors,
            tp.bar_show_stats_battery,
            tp.bar_show_tray,
            tp.bar_show_awake,
            tp.bar_show_status_icons,
            tp.bar_show_clock,
            tp.bar_show_bell,
            s.temp_unit_fahrenheit,
        ]
        .iter()
        .enumerate()
        .fold(0u32, |acc, (i, &b)| acc | (u32::from(b) << i));
        Keys {
            reserve: s.dock_reserve,
            position: s.dock_position,
            city: s.dock_weather_city.trim().to_string(),
            weather_location: s.dock_weather_location,
            look: [s.hg_frost, s.hg_tint, s.hg_refraction, s.hg_saturation],
            magnify: s.dock_magnify,
            animations: s.animations,
            own_start: s.dock_own_start,
            own_control_centre: s.dock_own_control_centre,
            own_calendar: s.dock_own_calendar,
            own_notifications: s.dock_own_notifications,
            status: [s.dock_status_order.clone(), s.dock_status_hidden.clone()],
            side_tall: s.dock_side_tall,
            seasonal: s.seasonal_decor,
            side_same: s.dock_side_same,
            side_size: s.dock_side_size,
            tray_compact: s.dock_tray_compact,
            tray_two_rows: s.dock_tray_two_rows,
            show_desktop: s.dock_show_desktop,
            clock_seconds: s.dock_clock_seconds,
            battery_level: s.dock_battery_level,
            labels: s.dock_labels,
            pins_left: s.dock_pins_left,
            apps_left: s.dock_apps_left,
            hover_previews: s.dock_hover_previews,
            app_menu: s.dock_app_menu,
            gap_menu: s.dock_gap_menu,
            thin_when_maximized: s.dock_thin_when_maximized,
            compact_when_thin: s.dock_compact_when_thin,
            maximized_backdrop: s.dock_maximized_backdrop,
            backdrop_always: s.dock_backdrop_always,
            start_recommended: s.dock_start_recommended,
            start_grow: s.dock_start_grow,
            size: s.dock_size,
            all_monitors: s.dock_all_monitors,
            apps_where: s.dock_apps_where,
            middle_shape: (s.dock_hide_recycle_bin, s.dock_hide_downloads, s.dock_running_divider, s.dock_ignored_apps.clone()),
            shell: super::parts::run_flags(s),
            corner_radius: s.dock_corner_radius,
            preview_size: s.dock_preview_size,
            desktop_live_wallpaper: s.desktop_live_wallpaper,
            desktop_video_path: s.desktop_video_path.clone(),
            desktop_video_paused: s.desktop_video_paused,
            theme: s.dock_theme,
            translucent_opacity_pct: (s.translucent_opacity.clamp(0.15, 0.85) * 100.0).round() as u8,
            opaque: s.dock_opaque || s.dock_performance,
            adaptive_tone: s.dock_adaptive_tone,
            layout_mode: s.dock_layout_mode,
            edge_side: s.dock_edge_panel.side,
            edge_handle: [
                s.dock_edge_panel.handle_width.round().clamp(1.0, 100.0) as u16,
                s.dock_edge_panel.handle_height.round().clamp(1.0, 1000.0) as u16,
                s.dock_edge_panel.handle_offset_y.round().clamp(0.0, 100.0) as u16,
                s.dock_edge_panel.hover_open_ms.min(5000) as u16,
                s.dock_edge_panel.hover_close_ms.min(5000) as u16,
            ],
            top_pill: [
                s.dock_top_pill.idle_width.round().clamp(40.0, 600.0) as u16,
                s.dock_top_pill.idle_height.round().clamp(16.0, 100.0) as u16,
                u16::from(s.dock_top_pill.show_clock_in_idle),
                u16::from(s.dock_top_pill.show_notif_dot_in_idle),
                s.dock_top_pill.idle_style as u16,
                s.dock_top_pill.edge_strip_width.round().clamp(48.0, 200.0) as u16,
                s.dock_top_pill.edge_strip_height.round().clamp(4.0, 20.0) as u16,
                u16::from(s.dock_top_pill.show_sysmon_in_idle),
            ],
            motion: [
                s.dock_motion.expand_ms.clamp(160, 600) as u16,
                s.dock_motion.collapse_ms.clamp(140, 500) as u16,
                u16::from(s.dock_motion.spring_bounce_pct.min(25)),
                s.dock_motion.hover_ms.clamp(80, 360) as u16,
            ],
            bar_flags,
            menu_bar_mode: s.dock_top_pill.menu_bar_mode,
            menu_bar_theme: s.dock_top_pill.menu_bar_theme,
            hub_theme: s.theme,
            backdrop: s.backdrop,
            bar_opaque: s.dock_top_pill.bar_opaque,
            bar_opacity_pct: s.dock_top_pill.bar_opacity.map(|o| (o.clamp(0.15, 0.85) * 100.0).round() as u8),
            bar_adaptive_tone: s.dock_top_pill.bar_adaptive_tone,
            handle_visible: s.dock_edge_panel.handle_visible,
            dnd: s.dock_dnd,
            widgets: s.dock_widgets,
        }
    }
}

/// Whether a `reload` has to be sent: the dock has not been told these keys yet. Remembers them when it says yes.
pub fn needs_reload(told: &mut Option<Keys>, now: Keys) -> bool {
    if told.as_ref() == Some(&now) {
        return false;
    }
    *told = Some(now);
    true
}

/// How long after a start a dock may still be coming up (it has no pipe before that).
const STARTING: Duration = Duration::from_secs(8);

/// Whether a dock started at `started` can still be starting at `now`.
pub fn may_still_be_starting(started: Option<Instant>, now: Instant) -> bool {
    started.is_some_and(|t| now.saturating_duration_since(t) < STARTING)
}

/// Waits (a bounded time) for a dock that has been started to answer on its pipe. True when it does.
fn wait_until_running(started: Option<Instant>) -> bool {
    while may_still_be_starting(started, Instant::now()) {
        if is_running() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    is_running()
}

/// Brings the dock process in line with the settings: starts it when it is wanted and not there, stops it when it is there and not
/// wanted, tells it to read the file again when it stays and a setting it acts on changed. Blocks briefly (a pipe write, a process
/// spawn, at most a few seconds when a dock that was just started has to be stopped again): call it off the UI thread.
/// Does nothing in a side process (DirectLook, the dock itself) or when `RUSTYFILES_NO_DOCK` is set.
pub fn sync_process(s: &Settings, switched_off: bool) {
    if disabled_by_environment() || std::env::args().nth(1).as_deref() == Some("--pick") {
        return;
    }
    let _one_at_a_time = BUSY.lock().unwrap_or_else(|p| p.into_inner());
    let mut running = is_running();
    if !running {
        // A process this rustyfiles started is still coming up and has no pipe yet. Switched off meanwhile: wait for its pipe, then
        // stop it. Still wanted (the start at sign-in starts the dock first, `start_early`): wait too, or a second dock is started.
        let started = TOLD.lock().unwrap_or_else(|p| p.into_inner()).started;
        if may_still_be_starting(started, Instant::now()) {
            running = wait_until_running(started);
        }
    }
    match plan(s.dock_enabled, running, switched_off) {
        // rustyfiles is this session's shell: its guard's host runs the dock. A dock started here would be met by that host, which
        // leaves to it, and the guard would count that as a crash (2026-12-11, after an update had ended the guard).
        Step::Start if shell_owns_the_dock(shell_switch_on(), rf_win::shell_switch::explorer_is_shell()) => {
            log::info!("dock: rustyfiles is this session's shell: its guard starts the dock, not this process");
        }
        Step::Start => match start_process() {
            Ok(()) => {
                log::info!("dock: started");
                let mut told = TOLD.lock().unwrap_or_else(|p| p.into_inner());
                told.started = Some(Instant::now());
                // the new process reads the file itself
                told.keys = Some(Keys::of(s));
            }
            Err(e) => log::warn!("dock: cannot start: {e}"),
        },
        Step::Stop => {
            if tell_to_stop() {
                log::info!("dock: asked to stop");
            } else {
                // (it reads the settings file itself, told or not, and stops when the switch is off there: `host::switch_stops`)
                log::warn!("dock: could not be told to stop; it stops by itself when it reads the settings");
            }
            let mut told = TOLD.lock().unwrap_or_else(|p| p.into_inner());
            told.started = None;
            told.keys = None;
        }
        Step::Reload => {
            let send = needs_reload(&mut TOLD.lock().unwrap_or_else(|p| p.into_inner()).keys, Keys::of(s));
            if send {
                let _ = rf_win::single_instance::send_to(APP, "reload");
            }
        }
        Step::Nothing => {}
    }
}

/// Tells the dock to stop, and says it again for up to two seconds while the dock still answers and the word did not get through
/// (issue 18: a `stop` sent right after the `ping` that found the dock was dropped by a busy pipe, and nothing said it twice).
/// True when the word was written to the dock's pipe.
fn tell_to_stop() -> bool {
    for _ in 0..20 {
        if rf_win::single_instance::send_to(APP, "stop") {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
        if !is_running() {
            // (gone meanwhile: nothing left to tell)
            return false;
        }
    }
    false
}

/// Before an update or an uninstall replaces the program files: a running dock holds `rustyfiles.exe` open (it outlives the
/// window), so it is asked to stop and given a moment to let go. The settings switch stays as it is: the new version's start brings
/// the dock back. Blocks up to a few seconds: call it where waiting is fine (the update's restart, the uninstall hook).
pub fn stop_for_update() {
    if disabled_by_environment() || !is_running() {
        return;
    }
    if tell_to_stop() {
        log::info!("dock: asked to stop for an update");
    }
    // the process ends itself: wait for its pipe to go
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if !is_running() {
            break;
        }
    }
    let mut told = TOLD.lock().unwrap_or_else(|p| p.into_inner());
    told.started = None;
    told.keys = None;
}

/// "Çıkış" (`background::quit_all`): the running dock is told to end, at once and without waiting for it (the process that asks is
/// ending). The settings switch stays as it is, so the next start of rustyfiles brings the dock back. False when no dock answered.
pub fn stop_now() -> bool {
    if disabled_by_environment() || !is_running() {
        return false;
    }
    rf_win::single_instance::send_to(APP, "stop")
}

/// The start at sign-in, before the app prepares anything of its own: the dock is started first, when the setting is on and none
/// runs. Until 1.0.10 the dock was started where the app's own start-up was done (`start_if_wanted`), after its window system and
/// its graphics device: in the log of a sign-in (2026-12-03) the app's first line was at 16:23:41.9 and the dock's at 16:23:43.6,
/// with Explorer up since 16:23:38 and the bottom of the screen empty all that time. Costs the read of the settings file, one look
/// for the dock's pipe and one process start; blocks for none of them longer than a moment. Returns whether a dock was started here.
pub fn start_early(s: &Settings) -> bool {
    if !s.dock_enabled || disabled_by_environment() {
        return false;
    }
    if shell_owns_the_dock(shell_switch_on(), rf_win::shell_switch::explorer_is_shell()) {
        log::info!("dock: rustyfiles is this session's shell: its guard starts the dock, not the sign-in start");
        return false;
    }
    let _one_at_a_time = BUSY.lock().unwrap_or_else(|p| p.into_inner());
    if is_running() {
        return false;
    }
    match start_process() {
        Ok(()) => {
            let mut told = TOLD.lock().unwrap_or_else(|p| p.into_inner());
            told.started = Some(Instant::now());
            told.keys = Some(Keys::of(s));
            true
        }
        Err(e) => {
            log::warn!("dock: cannot start at sign-in: {e}");
            false
        }
    }
}

/// Whether the Winlogon Shell value names this installation's guard (rustyfiles as the Windows shell).
fn shell_switch_on() -> bool {
    std::env::current_exe().ok().and_then(|e| rf_win::shell_switch::guard_next_to(&e)).is_some_and(|g| rf_win::shell_switch::is_on(&g))
}

/// Whether the shell host started by rustyfiles' guard owns the dock in this session, so that the sign-in start must not start one
/// too: the shell switch is on and Explorer is not the shell (at sign-in no shell window exists yet, which counts as "not Explorer").
/// Pure.
///
/// WHY (issue 1150: with the shell switch on, "Open rustyfiles when Windows starts" on and the dock on, sign-in fell back to
/// Explorer). Winlogon starts the guard, which starts the shell host; the Run entry and the logon task start `--background`, whose
/// `start_early` started a second dock host when the first was not answering on its pipe yet. The two fought over the single
/// instance, one exited with "clean" and the guard took Explorer back. Switched on in the middle of an Explorer session (it
/// counts from the next sign-in) the dock is started as before.
fn shell_owns_the_dock(switch_on: bool, explorer_is_shell: bool) -> bool {
    switch_on && !explorer_is_shell
}

/// At the start of the main rustyfiles: starts the dock when the setting is on (off the UI thread).
pub fn start_if_wanted(s: &Settings) {
    if !s.dock_enabled || disabled_by_environment() {
        return;
    }
    let s = s.clone();
    std::thread::spawn(move || sync_process(&s, false));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Issue 1150: in a session whose shell is rustyfiles the sign-in start leaves the dock to the guard.
    #[test]
    fn the_sign_in_start_leaves_the_dock_to_the_shell_guard() {
        assert!(shell_owns_the_dock(true, false), "shell mode: the guard's host owns the dock");
        assert!(!shell_owns_the_dock(true, true), "switched on during an Explorer session: started as before");
        assert!(!shell_owns_the_dock(false, false) && !shell_owns_the_dock(false, true), "no shell mode: as before");
    }

    #[test]
    fn messages_are_understood_and_unknown_ones_are_harmless() {
        assert_eq!(parse_command("stop"), Command::Stop);
        assert_eq!(parse_command("stop\r"), Command::Stop);
        assert_eq!(parse_command("  reload "), Command::Reload);
        assert_eq!(parse_command("ping"), Command::Nothing);
        assert_eq!(parse_command("hello"), Command::Nothing);
        assert_eq!(parse_command(""), Command::Nothing);
        assert_eq!(parse_command("STOP now"), Command::Nothing);
    }

    #[test]
    fn only_the_real_settings_may_resize_the_real_dock() {
        assert!(may_send_size_in(false, false, false));
        assert!(!may_send_size_in(true, false, false), "a side process");
        assert!(!may_send_size_in(false, true, false), "RUSTYFILES_NO_DOCK");
        assert!(!may_send_size_in(false, false, true), "a test copy with its own settings folder");
    }

    #[test]
    fn a_size_message_is_a_command_and_a_malformed_one_is_harmless() {
        use rf_win::dock::size_live::Msg;
        assert_eq!(parse_command("size 12 1250 0"), Command::Size(Msg { stamp: 12, permille: 1250, released: false }));
        assert_eq!(parse_command("size 13 1250 1\r"), Command::Size(Msg { stamp: 13, permille: 1250, released: true }));
        for bad in ["size", "size 1", "size 1 2", "size a b c", "size 1 1000 5", "sizes 1 1000 0"] {
            assert_eq!(parse_command(bad), Command::Nothing, "{bad}");
        }
    }

    #[test]
    fn what_to_do_about_the_dock() {
        assert_eq!(plan(true, false, false), Step::Start);
        assert_eq!(plan(true, true, false), Step::Reload);
        assert_eq!(plan(false, true, true), Step::Stop);
        assert_eq!(plan(false, false, true), Step::Nothing);
        // a change that did not touch the switch never stops the dock (a removed widget, a moved slider)
        assert_eq!(plan(false, true, false), Step::Reload);
    }

    fn keys(reserve: bool, city: &str) -> Keys {
        let mut k = Keys::of(&Settings::default());
        k.reserve = reserve;
        k.city = city.into();
        k
    }

    #[test]
    fn the_dock_reads_the_file_again_only_when_a_setting_it_acts_on_changed() {
        let mut told = None;
        assert!(needs_reload(&mut told, keys(true, "Ankara")), "never told anything yet");
        assert!(!needs_reload(&mut told, keys(true, "Ankara")), "an unrelated save");
        assert!(needs_reload(&mut told, keys(false, "Ankara")));
        assert!(needs_reload(&mut told, keys(false, "")));
        assert!(!needs_reload(&mut told, keys(false, "")));
    }

    /// The glass of the dock is drawn by the dock process with the look it read from the file: a slider, the growth of the icons or the
    /// animations setting must make the dock read the file again, or it would hold the old look until its next look at the file's date.
    #[test]
    fn the_look_the_growth_and_the_animations_are_the_docks_to_follow() {
        let base = Settings::default();
        let k = Keys::of(&base);
        let mut told = Some(k.clone());
        assert!(!needs_reload(&mut told, Keys::of(&base)), "nothing changed");
        for change in [
            Settings { hg_frost: 80, ..base.clone() },
            Settings { hg_tint: 10, ..base.clone() },
            Settings { hg_refraction: 100, ..base.clone() },
            Settings { hg_saturation: 0, ..base.clone() },
            Settings { dock_magnify: crate::settings::DockMagnify::Off, ..base.clone() },
            Settings { animations: crate::settings::AnimPref::Off, ..base.clone() },
            Settings { dock_own_start: false, ..base.clone() },
            Settings { dock_own_control_centre: false, ..base.clone() },
            Settings { dock_own_calendar: false, ..base.clone() },
            Settings { dock_own_notifications: false, ..base.clone() },
            Settings { dock_hover_previews: false, ..base.clone() },
            Settings { dock_app_menu: false, ..base.clone() },
            Settings { dock_gap_menu: true, ..base.clone() },
            Settings { dock_thin_when_maximized: false, ..base.clone() },
            Settings { dock_compact_when_thin: true, ..base.clone() },
            Settings { dock_maximized_backdrop: crate::settings::DockMaximizedBackdrop::Blur, ..base.clone() },
            Settings { dock_backdrop_always: true, ..base.clone() },
            Settings { dock_start_recommended: false, ..base.clone() },
            Settings { dock_start_grow: false, ..base.clone() },
            Settings { dock_size: crate::dock::size_pref::DockSizePref::from_permille(1400), ..base.clone() },
            Settings { dock_size: crate::dock::size_pref::DockSizePref::from_permille(1050), ..base.clone() },
            Settings { dock_weather_location: true, ..base.clone() },
            // a dock on every monitor, and which dock shows which app
            Settings { dock_all_monitors: false, ..base.clone() },
            Settings { dock_apps_where: crate::settings::DockAppsWhere::Window, ..base.clone() },
            // the right island's own buttons (their order, a hidden one) and the side islands' height
            Settings { dock_status_order: vec!["volume".into(), "network".into()], ..base.clone() },
            Settings { dock_status_hidden: vec!["security".into()], ..base.clone() },
            Settings { dock_side_tall: true, ..base.clone() },
            Settings { dock_side_same: false, ..base.clone() },
            Settings { dock_side_size: 125, ..base.clone() },
            Settings { dock_position: crate::settings::DockPosition::Right, ..base.clone() },
            Settings { dock_hide_recycle_bin: true, ..base.clone() },
            Settings { dock_hide_downloads: true, ..base.clone() },
            Settings { desktop_live_wallpaper: true, ..base.clone() },
        ] {
            let mut told = Some(k.clone());
            assert!(needs_reload(&mut told, Keys::of(&change)), "{:?}", Keys::of(&change));
        }
        // the surface wash is the app's own business: the dock has none
        let mut told = Some(k);
        assert!(!needs_reload(&mut told, Keys::of(&Settings { hg_surface: 99, ..base })));
    }

    /// The five parts follow the ONE switch and their own values: a change in what runs must reach the running dock at once, and a
    /// change that leaves what runs as it was (an override of a part while the switch is off) need not.
    #[test]
    fn the_dock_reads_the_file_again_when_what_runs_changes_and_not_otherwise() {
        use super::super::parts::Part;
        let base = Settings { dock_enabled: true, ..Default::default() };
        let mut told = Some(Keys::of(&base));
        assert!(!needs_reload(&mut told, Keys::of(&base)));
        // the switch moves all five at once
        let mut told = Some(Keys::of(&base));
        assert!(needs_reload(&mut told, Keys::of(&Settings { dock_enabled: false, ..base.clone() })));
        assert_eq!(Keys::of(&Settings { dock_enabled: false, ..base.clone() }).shell, [false; 5]);
        assert_eq!(Keys::of(&base).shell, [true; 5]);
        // each part's own value moves its own flag while the switch is on
        for (i, p) in Part::ALL.into_iter().enumerate() {
            let mut s = base.clone();
            p.set_own_value(&mut s, false);
            let mut told = Some(Keys::of(&base));
            assert!(needs_reload(&mut told, Keys::of(&s)), "{p:?}");
            let mut want = [true; 5];
            want[i] = false;
            assert_eq!(Keys::of(&s).shell, want);
            // with the switch off the override changes nothing that runs: no reload
            let off = Settings { dock_enabled: false, ..Default::default() };
            let mut off_held = off.clone();
            p.set_own_value(&mut off_held, false);
            let mut told = Some(Keys::of(&off));
            assert!(!needs_reload(&mut told, Keys::of(&off_held)), "{p:?}: nothing runs either way");
        }
    }

    #[test]
    fn the_keys_are_trimmed_like_the_dock_trims_them() {
        let s = Settings { dock_weather_city: "  Erzincan ".into(), dock_reserve: false, ..Default::default() };
        assert_eq!(Keys::of(&s), keys(false, "Erzincan"));
    }

    #[test]
    fn a_dock_just_started_may_not_have_a_pipe_yet() {
        let t0 = Instant::now();
        assert!(!may_still_be_starting(None, t0));
        assert!(may_still_be_starting(Some(t0), t0 + Duration::from_secs(1)));
        assert!(!may_still_be_starting(Some(t0), t0 + Duration::from_secs(9)));
        // a clock that went back is not "starting for ever"
        assert!(may_still_be_starting(Some(t0 + Duration::from_secs(5)), t0));
    }
}
