//! The dock process's centre: the docks (one per monitor), their island windows, their places, the system events they react to (display,
//! DPI, theme, full-screen, time), the settings file, and the clean exit.
//!
//! ONE DOCK PER MONITOR. The host holds a list of [`Dock`]s: a value that is everything ONE monitor has (the monitor, its layout, its three
//! windows and their glass, its widths, its pointer region, what it holds, whether it is hidden for a full-screen program there). The first
//! one, [`MonId::HOME`], is the dock the process always had: it follows the primary monitor, takes its band and holds everything (the
//! weather, the tray strip, the network and volume buttons). The others are the secondary monitors' docks, found by the monitors'
//! DEVICE NAMES (`rf_win::dock::monitors`), opened and closed as monitors come and go, and only there while "Dock'u her ekranda göster"
//! is on. Everything else (the settings, the glass engine, the system watcher, the panels, the icon cache) is shared. With one monitor, or
//! the switch off, the list holds the home dock only and the code below does exactly what it did before the list existed.
//!
//! WHICH MONITOR A QUESTION IS ABOUT. An island's own view always knows its monitor ([`MonId`], asked with the `_on` functions). The
//! panels, the app menu and the previews are shared by all monitors (one at a time), so the functions they use (`visible_glass_rect`,
//! `monitor_work`, `island_window`, ...) answer for the ACTIVE monitor: the one whose island was pressed or hovered last, which an open
//! panel keeps until it is gone ([`set_active`]).
//!
//! THE WINDOWS ARE BIGGER THAN THE GLASS. Each island's window holds its glass plus a transparent margin (a few px; room for the shadow only with `RUSTYFILES_DOCK_SHADOW=1`; for the middle
//! island also headroom for the icons that grow out of the glass and room for the glass to widen). `layout::placements` works out
//! both rectangles; the host keeps the result (`Dock::geo`) for the views, tells the glass engine where the glass is inside its window
//! (`IslandGlass::set_shape`) and gives every window a REGION (`rf_win::dock::hit`) so that the margin lets the pointer through to
//! other programs' windows.
//!
//! WHY WIN32 CALLS GO THROUGH A TASK. Moving or styling a GPUI window sends it messages (`WM_SIZE`, `WM_WINDOWPOSCHANGED`) that GPUI
//! answers by updating the window. When that happens while the app is being updated (inside a click handler, a render, a
//! `cx.update`), the answer cannot be taken and the window keeps its old size in GPUI's eyes. So every call that moves, styles,
//! shows or hides a window is made from a foreground-executor task, which runs from the message loop with nothing borrowed (this is
//! also how GPUI's own `Window::resize` does it).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::hit;
use rf_win::dock::island;
use rf_win::dock::layout::{self, DockEdge, Islands, Placement, Placements, radius, Rect, Widths};
use rf_win::dock::monitors::{self, Change, Content, Search, Wants};
use rf_win::dock::size_live::{self, Act, File as SizeFile, Live as SizeLive, Msg as SizeMsg, Redo, Step};
use rf_win::dock::thin::Squeeze;
use rf_win::dock::{DockSystem, MonitorInfo, SystemEvent};

use super::backdrop::{self, IslandGlass};
use super::control::{self, Command};
use super::left::LeftIsland;
use super::look::{Env, Palette};
use super::middle::MiddleIsland;
use super::plan;
use super::right::RightIsland;
use crate::settings::Settings;

/// How often the islands look at the brightness behind their glass: no faster than four times a second.
const TONE_EVERY: Duration = Duration::from_millis(250);

/// How often a full-screen program on a secondary monitor is looked for (the home dock's is the system watcher's, which looks as often).
const SECONDARY_FULLSCREEN_EVERY: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Left,
    Middle,
    Right,
}

/// A dock (one monitor's three islands). Numbers are never reused while the process runs, so a view that outlives its dock by a moment
/// asks for a dock that is not there and gets the answer "none", never another monitor's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MonId(pub u32);

impl MonId {
    /// The dock the process always had: the primary monitor's.
    pub const HOME: MonId = MonId(0);

    pub fn is_home(self) -> bool {
        self == MonId::HOME
    }
}

/// The settings the running dock acts on.
#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    /// Keep other windows from going under the dock (the application desktop toolbar).
    pub reserve: bool,
    /// Backdrop strip behind the Dock while a window is maximised and space is reserved.
    pub maximized_backdrop: crate::settings::DockMaximizedBackdrop,
    /// Keep the chosen backdrop strip active even without a maximised window (issue 984).
    pub backdrop_always: bool,
    pub position: DockEdge,
    /// The weather city, trimmed. Empty: no weather from a city.
    pub city: String,
    /// The weather from the PC's position (Windows' location service); the city is the fallback.
    pub location: bool,
    /// How big the whole dock is.
    pub size: super::size_pref::DockSizePref,
    /// A dock on every monitor.
    pub all_monitors: bool,
    /// Which dock shows which running app.
    pub apps_where: crate::settings::DockAppsWhere,
    /// The pinned apps that are not running in the left island (the middle islands sort their items again).
    pub pins_left: bool,
    /// The bottom dock's apps beside Start and search instead of in the middle (issue 2004).
    pub apps_left: bool,
    /// The side islands are as tall as the middle one.
    pub side_tall: bool,
    /// When true, side islands follow `size`; when false, they use `side_size`.
    pub side_same: bool,
    /// Independent side-island scale in percent (75..=150).
    pub side_size: u8,
    /// The right island's own buttons: their order and the hidden ones (the island draws them from the settings; kept here to see a change).
    pub status: [Vec<String>; 2],
    /// The left island's search: a field, a button, or none.
    pub search: crate::settings::DockSearch,
    /// Start is the main screen's only (`Settings::dock_start_main_only`).
    pub start_main_only: bool,
    /// The dock hides at the bottom edge until the pointer reaches it.
    pub autohide: bool,
    /// The islands on a solid fill, without glass.
    pub opaque: bool,
    /// The islands' corner radius (logical px).
    pub radius: u8,
    /// Classic 3-island dock vs. split Edge Panel + Top-Center Pill mode.
    pub layout_mode: crate::settings::DockLayoutMode,
    /// Edge Panel handle dimensions, side (Left/Right), and hover timing.
    pub edge_panel: crate::settings::EdgePanelSettings,
    /// Top-Center Dynamic-Island pill settings.
    pub top_pill: crate::settings::TopPillSettings,
    /// Apple HIG spring motion tuning (expand/collapse speed, bounce, hover speed).
    pub motion: crate::settings::MotionSettings,
    /// Theme preference (`Acrylic` turns on frosted blur across islands and pill).
    pub theme: crate::settings::ThemePref,
    /// Translucent/Acrylic opacity percent (`15..=85`).
    pub opacity_pct: u8,
    /// Whether glass tone adapts dynamically to underlying brightness.
    pub adaptive_tone: bool,
}

impl Prefs {
    pub fn of(s: &Settings) -> Prefs {
        Prefs {
            reserve: s.dock_reserve,
            maximized_backdrop: s.dock_maximized_backdrop,
            backdrop_always: s.dock_backdrop_always,
            position: s.dock_position.edge(),
            city: s.dock_weather_city.trim().to_string(),
            location: s.dock_weather_location,
            size: s.dock_size,
            all_monitors: s.dock_all_monitors,
            apps_where: s.dock_apps_where,
            pins_left: s.dock_pins_left,
            apps_left: s.dock_apps_left,
            side_tall: s.dock_side_tall,
            side_same: s.dock_side_same,
            side_size: s.dock_side_size,
            status: [s.dock_status_order.clone(), s.dock_status_hidden.clone()],
            search: s.dock_search,
            start_main_only: s.dock_start_main_only,
            autohide: s.dock_autohide,
            opaque: s.dock_opaque || s.dock_performance,
            radius: s.dock_corner_radius,
            layout_mode: s.dock_layout_mode,
            edge_panel: s.dock_edge_panel,
            top_pill: s.dock_top_pill,
            motion: s.dock_motion,
            theme: s.dock_theme,
            opacity_pct: (s.translucent_opacity.clamp(0.15, 0.85) * 100.0).round() as u8,
            adaptive_tone: s.dock_adaptive_tone,
        }
    }

    pub fn split_mode(&self) -> bool {
        self.layout_mode == crate::settings::DockLayoutMode::EdgeAndTopPill
    }

    /// Whether the Top Pill is replaced by a full-width macOS-style Menu Bar that reserves screen space.
    pub fn menu_bar_mode(&self) -> bool {
        self.split_mode() && self.top_pill.menu_bar_mode
    }

    /// Independent theme selected for EasyBar (`menu_bar_theme.unwrap_or(self.theme)`).
    pub fn bar_theme(&self) -> crate::settings::ThemePref {
        self.top_pill.menu_bar_theme.unwrap_or(self.theme)
    }

    /// Independent surface opacity (`0.15..=0.85`) for EasyBar (`bar_opacity.unwrap_or(self.opacity_pct / 100.0)`).
    pub fn bar_opacity(&self) -> f32 {
        self.top_pill
            .bar_opacity
            .unwrap_or(f32::from(self.opacity_pct.clamp(15, 85)) / 100.0)
            .clamp(0.15, 0.85)
    }

    pub fn is_emperor(&self) -> bool {
        matches!(self.theme, crate::settings::ThemePref::Emperor | crate::settings::ThemePref::EmperorDark)
    }

    pub fn is_emperor_dark(&self) -> bool {
        self.theme == crate::settings::ThemePref::EmperorDark
    }

    pub fn bar_is_emperor(&self) -> bool {
        matches!(self.bar_theme(), crate::settings::ThemePref::Emperor | crate::settings::ThemePref::EmperorDark)
    }

    pub fn bar_is_emperor_dark(&self) -> bool {
        self.bar_theme() == crate::settings::ThemePref::EmperorDark
    }

    pub fn dock_is_plain(&self) -> bool {
        self.opaque || self.is_emperor()
    }

    /// Whether EasyBar paints a solid fill instead of live refractive/frosted glass.
    pub fn bar_is_plain(&self) -> bool {
        if !self.menu_bar_mode() {
            return self.dock_is_plain();
        }
        use crate::settings::ThemePref;
        match self.bar_theme() {
            ThemePref::Black | ThemePref::Emperor | ThemePref::EmperorDark => true,
            ThemePref::Translucent | ThemePref::Acrylic => self.top_pill.bar_opaque.unwrap_or(false),
            ThemePref::System | ThemePref::Light | ThemePref::Dark => {
                self.top_pill.bar_opaque.unwrap_or_else(|| {
                    if self.top_pill.menu_bar_theme.is_some() { false } else { self.opaque }
                })
            }
        }
    }

    /// Whether EasyBar is using live-glass composition (including System/Light/Dark Liquid Glass, Translucent, and Acrylic).
    #[allow(dead_code)]
    pub fn menu_bar_uses_glass(&self) -> bool {
        self.menu_bar_mode() && !self.bar_is_plain()
    }

    /// Per-bar HyperGlass shader effects when `menu_bar_mode` is enabled.
    pub fn bar_glass_effects(&self) -> Option<rf_win::glass::GlassEffects> {
        if !self.menu_bar_mode() {
            return None;
        }
        let t = self.bar_theme();
        Some(super::look::glass_effects_for(
            t == crate::settings::ThemePref::Acrylic,
            t == crate::settings::ThemePref::Translucent,
            self.bar_opacity(),
        ))
    }

    /// Optional light/dark glass tone lock for Dock islands (`Some(dark)` for Light/Dark/Emperor, `None` for adaptive).
    pub fn dock_theme_tone(&self, dock_adaptive: bool) -> Option<bool> {
        use crate::settings::ThemePref;
        match self.theme {
            ThemePref::Light | ThemePref::Emperor => Some(false),
            ThemePref::Dark | ThemePref::Black | ThemePref::EmperorDark => Some(true),
            ThemePref::System | ThemePref::Translucent | ThemePref::Acrylic => {
                if dock_adaptive { None } else { Some(rf_win::accent::system_is_dark()) }
            }
        }
    }

    /// Optional light/dark glass tone lock for EasyBar (`Some(dark)` for Light/Dark/Emperor, `None` for adaptive).
    pub fn bar_theme_tone(&self, dock_adaptive: bool) -> Option<bool> {
        if !self.menu_bar_mode() {
            return None;
        }
        use crate::settings::ThemePref;
        match self.bar_theme() {
            ThemePref::Light | ThemePref::Emperor => Some(false),
            ThemePref::Dark | ThemePref::Black | ThemePref::EmperorDark => Some(true),
            ThemePref::System | ThemePref::Translucent | ThemePref::Acrylic => {
                let adapt = self.top_pill.bar_adaptive_tone.unwrap_or(dock_adaptive);
                if adapt { None } else { Some(rf_win::accent::system_is_dark()) }
            }
        }
    }

    /// Whether `Kind::Right` should detach `rf_glass` (`plain` mode).
    pub fn right_is_plain(&self) -> bool {
        if self.menu_bar_mode() { self.bar_is_plain() } else { self.dock_is_plain() }
    }

    /// Whether the dock keeps windows from going under it: never while it hides itself or in split Edge+TopPill mode
    /// (except in macOS Menu Bar mode, which reserves the top bar strip via AppBar).
    pub fn reserves(&self) -> bool {
        self.menu_bar_mode() || (self.reserve && !self.autohide && !self.split_mode())
    }
}

/// What differs between two readings of the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Changes {
    pub reserve: bool,
    /// The weather's source changed: the city or the switch for the PC's position.
    pub city: bool,
    pub size: bool,
    /// The switch for a dock on every monitor.
    pub monitors: bool,
    /// Which dock shows which app.
    pub apps: bool,
    /// The side islands' height.
    pub side: bool,
    /// The side islands' independent scale.
    pub side_size: bool,
    /// The right island's own buttons (order, hidden).
    pub status: bool,
    /// The left island's search.
    pub search: bool,
    pub autohide: bool,
    pub opaque: bool,
    pub theme_fx: bool,
}

impl Changes {
    pub const NONE: Self = Self {
        reserve: false,
        city: false,
        size: false,
        monitors: false,
        apps: false,
        side: false,
        side_size: false,
        status: false,
        search: false,
        autohide: false,
        opaque: false,
        theme_fx: false,
    };
}

pub fn changes(old: &Prefs, new: &Prefs) -> Changes {
    let split = old.layout_mode != new.layout_mode
        || old.edge_panel != new.edge_panel
        || old.top_pill.idle_style != new.top_pill.idle_style
        || old.top_pill.idle_width != new.top_pill.idle_width
        || old.top_pill.idle_height != new.top_pill.idle_height
        || old.top_pill.edge_strip_width != new.top_pill.edge_strip_width
        || old.top_pill.edge_strip_height != new.top_pill.edge_strip_height
        || old.top_pill.show_clock_in_idle != new.top_pill.show_clock_in_idle
        || old.top_pill.show_notif_dot_in_idle != new.top_pill.show_notif_dot_in_idle
        || old.top_pill.show_sysmon_in_idle != new.top_pill.show_sysmon_in_idle
        || old.top_pill.menu_bar_mode != new.top_pill.menu_bar_mode;
    let bar_items = old.top_pill != new.top_pill;
    Changes {
        reserve: old.reserve != new.reserve || old.position != new.position || split,
        city: old.city != new.city || old.location != new.location,
        size: old.size != new.size || old.position != new.position || split,
        monitors: old.all_monitors != new.all_monitors,
        apps: old.apps_where != new.apps_where || old.pins_left != new.pins_left,
        // (a new corner radius: the islands' windows take new regions and their glass new corners, as when their height changes)
        side: old.side_tall != new.side_tall || old.radius != new.radius || old.position != new.position || old.apps_left != new.apps_left || split,
        side_size: old.side_same != new.side_same || old.side_size != new.side_size,
        status: old.status != new.status || old.position != new.position || split || bar_items,
        search: old.search != new.search || old.start_main_only != new.start_main_only || old.position != new.position || split,
        autohide: old.autohide != new.autohide || split,
        opaque: old.opaque != new.opaque
            || old.is_emperor() != new.is_emperor()
            || old.right_is_plain() != new.right_is_plain()
            || old.bar_is_emperor() != new.bar_is_emperor()
            || old.bar_is_emperor_dark() != new.bar_is_emperor_dark(),
        theme_fx: old.theme != new.theme
            || old.opacity_pct != new.opacity_pct
            || old.adaptive_tone != new.adaptive_tone
            || old.top_pill.menu_bar_theme != new.top_pill.menu_bar_theme
            || old.top_pill.bar_opaque != new.top_pill.bar_opaque
            || old.top_pill.bar_opacity != new.top_pill.bar_opacity
            || old.top_pill.bar_adaptive_tone != new.top_pill.bar_adaptive_tone,
    }
}

/// Whether nothing the dock watches ([`super::control::Keys`]) differs but the widgets, which have a short way of their own.
/// [`changes`] alone does not do: it has no flag for the clock's seconds, the desktop strip, the Recycle Bin and more, which then
/// did nothing until a restart.
fn same_but_widgets(prev: &Settings, fresh: &Settings) -> bool {
    use super::control::Keys;
    Keys { widgets: fresh.dock_widgets, ..Keys::of(prev) } == Keys::of(fresh)
}

/// Whether the settings file is new since last looked at (its modification time differs; a file that appears or disappears counts).
pub fn file_changed(before: Option<SystemTime>, now: Option<SystemTime>) -> bool {
    before != now
}

struct Placed {
    kind: Kind,
    handle: AnyWindowHandle,
    hwnd: isize,
    glass: Rc<RefCell<IslandGlass>>,
}

/// Everything the host works out from the display and the islands' widths: the glass rectangles, the windows around them, and how far
/// the middle island's glass may widen. Device px. Kept (see `Dock::geo`) so the views do not ask Windows for it on every frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geo {
    /// The monitor's DPI scale: device px per logical px of a window's own coordinates.
    pub scale: f32,
    /// Device px per dock unit (the monitor's scale times the dock's size): what the layout was worked out with. Equal to `scale` at the
    /// default size.
    pub unit: f32,
    /// Device px per dock unit for the left and right islands (equal to `unit` when `dock_side_same` is on).
    pub side_unit: f32,
    pub islands: Islands,
    pub placements: Placements,
    /// How far the middle glass may widen on each side.
    pub growth_px: i32,
    /// The width of the area the islands were placed in (device px): the display's room, kept so that the left island can tell whether
    /// the weather's condition line fits without asking Windows about the monitor on every frame.
    pub area_width: i32,
}

impl Geo {
    pub fn placement(&self, kind: Kind) -> Placement {
        match kind {
            Kind::Left => self.placements.left,
            Kind::Middle => self.placements.middle,
            Kind::Right => self.placements.right,
        }
    }

    /// An island's visible glass at rest, screen coordinates (device px): see [`visible_glass_rect`].
    pub fn glass(&self, kind: Kind) -> Rect {
        self.placement(kind).glass
    }
}

/// What a view needs to know about its window, logical px: the distances from the window's edges to the glass at rest (left, top, right,
/// bottom) and how far the glass may widen to each side (the middle island's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Insets {
    pub margins: [f32; 4],
    pub growth: f32,
}

impl Insets {
    pub fn of(geo: &Geo, kind: Kind) -> Insets {
        let m = geo.placement(kind).margins();
        Insets { margins: m.map(|v| v as f32 / geo.scale), growth: geo.growth_px as f32 / geo.scale }
    }

    /// What a window has before the host has worked out the real numbers (the first frame): the margins the layout wants, all round,
    /// for a dock of this size factor (logical px of the window's own coordinates).
    pub fn assumed(kind: Kind, size: f32) -> Insets {
        let shadow = layout::shadow_on();
        let (edge, head) = (if shadow { layout::SHADOW_MARGIN } else { layout::EDGE_MARGIN }, layout::window_headroom(shadow));
        let (side, top) = match kind {
            Kind::Middle => (edge + layout::MIDDLE_RESERVE, head),
            _ => (edge, edge),
        };
        let grow = if kind == Kind::Middle { layout::MIDDLE_RESERVE } else { 0.0 };
        Insets { margins: [side * size, top * size, side * size, edge * size], growth: grow * size }
    }
}

/// The insets of an island window of the dock on this monitor, from the host's last layout (real logical px of the window; a view that
/// lays itself out in dock units divides them by the size factor).
///
/// A side island's top margin is to its glass AS IT IS DRAWN NOW: a tall side island of a dock that is thin at the moment has its glass
/// lower than at rest ([`set_side_squeeze`]), and its view is laid out in that glass.
pub fn insets_on(mon: MonId, kind: Kind, cx: &App) -> Insets {
    let Some((geo, drop)) = cx.try_global::<Host>().and_then(|h| h.dock(mon)).and_then(|d| d.geo.map(|g| (g, d.side_drop))) else {
        return Insets::assumed(kind, if kind == Kind::Middle { size_on(mon, cx) } else { side_size_on(mon, cx) });
    };
    let mut insets = Insets::of(&geo, kind);
    if kind != Kind::Middle {
        insets.margins[if vertical(cx) { 0 } else { 1 }] += drop as f32 / geo.scale;
    }
    insets
}

/// Logical `[left, top, width, height]` of an island's glass inside its window (independent of any Win32 minimum window clamp).
pub fn glass_box_logical_on(mon: MonId, kind: Kind, cx: &App) -> Option<[f32; 4]> {
    let (geo, drop, edge) = cx
        .try_global::<Host>()
        .and_then(|h| h.dock(mon).and_then(|d| d.geo.map(|g| (g, d.side_drop, h.prefs.position))))?;
    let pl = geo.placement(kind);
    let g = if kind != Kind::Middle {
        lowered_on_edge(pl.glass_in_window(), drop, edge)
    } else {
        pl.glass_in_window()
    };
    let s = geo.scale.max(0.1);
    Some([g[0] / s, g[1] / s, (g[2] / s).max(1.0), (g[3] / s).max(1.0)])
}

/// ONE MONITOR'S DOCK: the value the host keeps a list of. See the top of this file.
struct Dock {
    id: MonId,
    /// The device name of a secondary dock's monitor (`None` for the home dock, which follows the primary monitor whatever it is called).
    name: Option<String>,
    /// The monitor as this dock was last placed for. The home dock's is only kept for the rectangle lists; it asks the system watcher for
    /// its area (the band) every time.
    monitor: MonitorInfo,
    placed: Vec<Placed>,
    left: Option<Entity<LeftIsland>>,
    /// The middle island, told when the dock's size changes (its icons are asked for again at the new size).
    middle: Option<Entity<MiddleIsland>>,
    right: Option<Entity<RightIsland>>,
    /// The islands' logical widths (what their contents need).
    widths: Widths,
    /// The last layout (see [`Geo`]); `None` until a monitor has been seen.
    geo: Option<Geo>,
    /// What the islands hold at this width (see `rf_win::dock::monitors::content`).
    content: Content,
    /// A full-screen program is in front on this monitor: the islands are hidden.
    fullscreen: bool,
    /// The dock was brought up over a full-screen program for the Start panel ([`peek_over_fullscreen`]): until then it stays up
    /// whatever is said about the program in front.
    peek_until: Option<Instant>,
    /// The region the middle window has been given last (`None`: none yet, or it must be given again).
    region: Option<Vec<hit::Part>>,
    /// How far (device px) the side islands' glass is lowered inside their windows now ([`side_drop`]): nothing for the usual side
    /// islands and for a dock at its full height.
    side_drop: i32,
    /// The bands (device px) told to this monitor's work area lately, newest first (`monitors::remember_band`); empty for the home dock,
    /// whose band is the desktop toolbar's.
    told_bands: Vec<i32>,
    /// Auto-hide: the islands are away below the screen's edge ([`autohide_step`]).
    tucked: bool,
    /// Auto-hide: when the pointer was last over the dock (or a panel of it was open).
    inside_at: Option<Instant>,
    /// Auto-hide's slide ([`slide_tuck`]): counts the slides begun, so that a later one (or a show or hide at once) stops the one under
    /// way; and whether one is under way now (the windows are off their places).
    slide_gen: u32,
    sliding: bool,
    /// Where the slide under way has got to (0 up, 1 away): a slide the other way begins there, not at its own start.
    slide_p: f32,
    /// Split mode (`EdgeAndTopPill`): whether the Apps Edge Panel is expanded (true) or showing the collapsed Edge Handle (false).
    edge_open: bool,
    edge_hover_since: Option<Instant>,
    edge_leave_since: Option<Instant>,
    edge_opened_at: Option<Instant>,
    /// Smooth 0.0 (collapsed handle) -> 1.0 (expanded Edge Panel) spring track.
    edge_spring: super::split_motion::SpringTrack,
    /// Split mode (`EdgeAndTopPill`): whether the Top-Center Pill is expanded to show Search + Tools (true) or idle (false).
    top_pill_open: bool,
    top_hover_since: Option<Instant>,
    top_leave_since: Option<Instant>,
    /// Smooth 0.0 (idle) -> 1.0 (expanded) spring track for the unified Top-Center Pill.
    top_spring: super::split_motion::SpringTrack,
    /// Whether any visible app window is currently maximized on this monitor (Adaptive Top Pill mode).
    top_has_max: bool,
    /// Last hit-test region given to the right (top-pill) window so split animations deduplicate SetWindowRgn calls.
    right_region: Option<Vec<hit::Part>>,
    /// Smooth 0.0 (Clock Pill) -> 1.0 (Slim Edge Strip) idle morph spring track for the Top-Center Pill.
    compact_spring: super::split_motion::SpringTrack,
    top_last_max_check_ms: u64,
}

impl Dock {
    fn placed_of(&self, kind: Kind) -> Option<&Placed> {
        self.placed.iter().find(|p| p.kind == kind)
    }
}

pub struct Host {
    system: Option<DockSystem>,
    /// The docks: the home dock first, then the secondary monitors' in the order of `monitors::order`.
    docks: Vec<Dock>,
    /// The next number for a secondary dock.
    next_id: u32,
    /// The monitor the panels, the app menu and the previews work on (see the top of this file).
    active: MonId,
    /// The width of the clock block (dock units): the secondary right islands are made of it and the bell.
    clock_width: f32,
    prefs: Prefs,
    settings_stamp: Option<SystemTime>,
    /// The Dock's switch (`dock_enabled`) as this host last read it: a host that has seen it on stops when it reads it off
    /// ([`switch_stops`]).
    switch_on: bool,
    started: Instant,
    /// The size the Dock page's slider gives while it is dragged (see `rf_win::dock::size_live`): the dock follows the slider's messages
    /// and keeps the settings file from overruling it until the drag is over.
    live: SizeLive,
    /// Looks for a full-screen program on the secondary monitors; there only while one exists.
    secondary_watch: Option<Task<()>>,
    /// Auto-hide: watches the pointer at the screen's bottom edge; there only while the setting is on.
    autohide_watch: Option<Task<()>>,
    /// The primary monitor as the last layout saw it: a layout event that comes from another monitor's change does not move the home
    /// dock, and a panel open on the home dock stays where it is for it.
    last_primary: Option<MonitorInfo>,
    /// Our hide of Explorer's taskbar is in force: the work areas of the monitors with a dock of ours hold the docks' bands.
    hide_in_force: bool,
}

impl Global for Host {}

impl Host {
    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn dock(&self, mon: MonId) -> Option<&Dock> {
        self.docks.iter().find(|d| d.id == mon)
    }

    fn dock_mut(&mut self, mon: MonId) -> Option<&mut Dock> {
        self.docks.iter_mut().find(|d| d.id == mon)
    }

    fn home(&self) -> &Dock {
        &self.docks[0]
    }

    /// The dock the panels work on (the home dock when it is gone).
    fn active_dock(&self) -> &Dock {
        self.dock(self.active).unwrap_or_else(|| self.home())
    }

    /// The monitor and the area a dock's islands are placed in. The home dock: the work area with our own toolbar band put back, so the
    /// islands do not climb the screen by the band's height. A secondary dock: its monitor's work area, with the band the host holds
    /// there (while Explorer's taskbar is hidden by us) put back (`monitors::placement_area`).
    fn area_of(&self, dock: &Dock) -> Option<(MonitorInfo, Rect)> {
        if dock.id.is_home() {
            self.system.as_ref().and_then(|s| s.placement_area()).or_else(|| rf_win::dock::primary_monitor().map(|m| (m, m.work)))
        } else {
            let told: &[i32] = if self.hide_in_force { &dock.told_bands } else { &[] };
            let edge = self.prefs.position;
            let area = monitors::placement_area(layout::edge_axes(dock.monitor.rect, edge), layout::edge_axes(dock.monitor.work, edge), told);
            Some((dock.monitor, layout::edge_axes(area, edge)))
        }
    }

    /// The monitor and the area the HOME dock's islands are placed in.
    fn area(&self) -> Option<(MonitorInfo, Rect)> {
        self.area_of(self.home())
    }

    /// The layout for a dock's display as it is now.
    fn compute_geo(&self, dock: &Dock) -> Option<Geo> {
        let (mon, area) = self.area_of(dock)?;
        let size = fitted_factor(self.prefs.size, &mon, self.prefs.position);
        let side_size = fitted_side_factor(&self.prefs, &mon);
        if self.prefs.split_mode() {
            Some(geo_for_split(&mon, dock.widths, size, side_size, &self.prefs, dock.edge_spring.value, dock.top_spring.value, dock.compact_spring.value))
        } else {
            Some(geo_for(&mon, area, dock.widths, size, side_size, self.prefs.side_tall, self.prefs.apps_left, self.prefs.position))
        }
    }

    /// The scale and the size factor a dock is drawn at.
    fn scale_size_of(&self, dock: &Dock) -> Option<(f32, f32)> {
        let (mon, _) = self.area_of(dock)?;
        Some((mon.scale(), fitted_factor(self.prefs.size, &mon, self.prefs.position)))
    }

    /// The scale and the side-island size factor a dock is drawn at.
    fn scale_side_size_of(&self, dock: &Dock) -> Option<(f32, f32)> {
        let (mon, _) = self.area_of(dock)?;
        Some((mon.scale(), fitted_side_factor(&self.prefs, &mon)))
    }

    /// What a dock holds at its width now (the home dock: everything, at every width).
    fn content_of(&self, dock: &Dock) -> Content {
        if dock.id.is_home() {
            return Content::HOME;
        }
        let Some((mon, area)) = self.area_of(dock) else { return dock.content };
        let unit = rf_win::dock::size::unit(mon.scale(), fitted_factor(self.prefs.size, &mon, self.prefs.position)).max(0.01);
        let side_unit = rf_win::dock::size::unit(mon.scale(), fitted_side_factor(&self.prefs, &mon)).max(0.01);
        monitors::content(
            false,
            &Wants {
                area: layout::edge_axes(area, self.prefs.position).width() as f32 / side_unit,
                left_field: plan::left_width_secondary(Search::Field),
                left_button: plan::left_width_secondary(Search::Button),
                right_with_bell: plan::right_width_secondary(self.clock_width, true),
                middle: dock.widths.middle * (unit / side_unit),
            },
        )
    }

    /// Whether there is more than the home dock (apps shown where their windows are only make sense then).
    fn has_secondary(&self) -> bool {
        self.docks.len() > 1
    }
}

/// The layout for a monitor, the area the islands are placed in, the islands' widths (dock units) and the dock's size factors. Every
/// length of the layout is a number of dock units, so the layout is given the unit (the monitor's scale times the size) where it used
/// to be given the monitor's scale: the one place the size enters.
/// `side_size`: the independent size factor for the left and right islands (equal to `size` when `dock_side_same` is on).
/// `side_tall`: the side islands are as tall as the middle one (the setting); the layout then gives them at least that height at rest.
/// `apps_left`: the middle island beside the left one (the bottom edge only, issue 2004).
fn geo_for(mon: &MonitorInfo, area: Rect, widths: Widths, size: f32, side_size: f32, side_tall: bool, apps_left: bool, edge: DockEdge) -> Geo {
    let scale = mon.scale();
    let unit = rf_win::dock::size::unit(scale, size);
    let side_unit = rf_win::dock::size::unit(scale, side_size);
    let islands = layout::islands_sized_on_edge(area, unit, side_unit, widths, side_tall || edge == DockEdge::Right, edge, apps_left);
    Geo {
        scale,
        unit,
        side_unit,
        islands,
        placements: layout::placements_on_edge(&islands, mon.rect, unit, layout::shadow_on(), edge),
        growth_px: layout::growth_room_on_edge(&islands, unit, edge),
        area_width: layout::edge_axes(area, edge).width(),
    }
}

/// The size factor the dock is drawn at on this monitor: the setting, cut to what the screen's width can hold (`size_live::fit_to_width`).
/// The ONE place the setting becomes a factor, so the layout, the band and the views cannot disagree about it.
fn fitted_factor(size: super::size_pref::DockSizePref, mon: &MonitorInfo, edge: DockEdge) -> f32 {
    size_live::factor(size_live::fit_to_width(size.permille(), layout::edge_axes(mon.work, edge).width() as f32 / mon.scale()))
}

/// The size factor the left and right islands are drawn at on this monitor: `dock_side_size` (or `dock_size` when `dock_side_same`
/// is on), cut to what the screen's width can hold so the two side islands never overlap on a narrow display.
fn fitted_side_factor(prefs: &Prefs, mon: &MonitorInfo) -> f32 {
    let permille = super::size_pref::side_permille(prefs.side_same, prefs.side_size, prefs.size);
    size_live::factor(size_live::fit_to_width(permille, layout::edge_axes(mon.work, prefs.position).width() as f32 / mon.scale()))
}

fn split_left_section_width(search: crate::settings::DockSearch) -> f32 {
    use crate::settings::DockSearch;
    let search_part = match search {
        DockSearch::Field => super::plan::LOGO_GAP + super::plan::SEARCH_W,
        DockSearch::Icon => super::plan::LOGO_GAP + super::plan::SEARCH_BUTTON,
        DockSearch::Hidden => 0.0,
    };
    super::plan::SIDE_PAD + super::plan::LOGO + search_part + super::plan::SIDE_PAD
}

fn split_compact_target(style: crate::settings::TopPillIdleStyle, has_max: bool) -> f32 {
    match style {
        crate::settings::TopPillIdleStyle::Adaptive => {
            if has_max {
                1.0
            } else {
                0.0
            }
        }
        crate::settings::TopPillIdleStyle::ClockPill => 0.0,
        crate::settings::TopPillIdleStyle::EdgeStrip => 1.0,
    }
}

fn split_top_idle_dims(tp: crate::settings::TopPillSettings, top_compact: f32) -> (f32, f32) {
    let c = top_compact.clamp(0.0, 1.0);
    let sw = tp.edge_strip_width.clamp(48.0, 200.0);
    let sh = tp.edge_strip_height.clamp(4.0, 20.0);
    let w = tp.idle_width + (sw - tp.idle_width) * c;
    let h = tp.idle_height + (sh - tp.idle_height) * c;
    (w, h)
}

fn geo_for_split(mon: &MonitorInfo, widths: Widths, size: f32, side_size: f32, prefs: &Prefs, edge_anim: f32, top_anim: f32, top_compact: f32) -> Geo {
    let scale = mon.scale();
    let unit = rf_win::dock::size::unit(scale, size);
    let side_unit = rf_win::dock::size::unit(scale, side_size);
    let shadow = layout::shadow_on();
    let ep = prefs.edge_panel;
    let tp = prefs.top_pill;
    let side_left = ep.side == crate::settings::EdgePanelSide::Left;

    let edge_anim = edge_anim.clamp(0.0, 1.0);
    let full_g = layout::edge_panel_rect(mon.rect, side_left, widths.middle, ep.handle_offset_y, unit);
    let handle_g = layout::edge_handle_rect(mon.rect, side_left, ep.handle_width, ep.handle_height, ep.handle_offset_y, scale);
    // Keep a single stable swapchain window covering BOTH the expanded Edge Panel and the collapsed
    // Edge Handle (even when the handle is taller than the expanded dock). Because the Win32 window
    // never resizes on expand/collapse, DirectComposition never flashes on settle and height morphs smoothly.
    let union_g = Rect::new(
        full_g.left.min(handle_g.left),
        full_g.top.min(handle_g.top),
        full_g.right.max(handle_g.right),
        full_g.bottom.max(handle_g.bottom),
    );
    let union_pl = layout::edge_panel_placement(union_g, mon.rect, side_left, unit, shadow);
    let middle_glass = if edge_anim > 0.0 { full_g } else { handle_g };
    let middle_pl = layout::Placement { window: union_pl.window, glass: middle_glass };

    let (top_rect, top_pl) = if prefs.menu_bar_mode() {
        let bar_h = menu_bar_height_px(scale, side_size);
        let bar_rect = Rect::from_xywh(mon.rect.left, mon.rect.top, mon.rect.width(), bar_h);
        (bar_rect, layout::Placement { window: bar_rect, glass: bar_rect })
    } else {
        let left_w = split_left_section_width(prefs.search);
        let expanded_w = left_w + layout::TOP_PILL_DIVIDER + widths.right.max(120.0);
        let top_anim = top_anim.clamp(0.0, 1.0);
        let top_compact = top_compact.clamp(0.0, 1.0);
        let (idle_w, idle_h) = split_top_idle_dims(tp, top_compact);
        let top_rect = layout::top_pill_unified_rect(mon.rect, idle_w, idle_h, expanded_w, layout::SIDE_HEIGHT, top_anim, side_unit);
        // Keep a single stable swapchain window at the expanded pill bounds across idle, morph, and expanded
        // states; `hit::set_region` and `glass.set_shape` clip both input and rendering strictly to `top_rect`,
        // eliminating the 1-frame swapchain resize flicker when the Top Pill finishes contracting.
        let max_idle_w = tp.idle_width.max(tp.edge_strip_width.clamp(48.0, 200.0));
        let max_idle_h = tp.idle_height.max(tp.edge_strip_height.clamp(4.0, 20.0));
        let full_top_rect = layout::top_pill_unified_rect(
            mon.rect,
            max_idle_w,
            max_idle_h,
            expanded_w.max(max_idle_w),
            layout::SIDE_HEIGHT.max(max_idle_h),
            1.0,
            side_unit,
        );
        let full_top_pl = layout::top_pill_placement(full_top_rect, mon.rect, side_unit, shadow);
        (top_rect, layout::Placement { window: full_top_pl.window, glass: top_rect })
    };

    let islands = Islands { left: top_rect, middle: middle_glass, right: top_rect };
    let placements = Placements { left: top_pl, middle: middle_pl, right: top_pl };
    let growth_px = if edge_anim > 0.02 { layout::px(layout::MIDDLE_RESERVE, unit) } else { 0 };
    Geo { scale, unit, side_unit, islands, placements, growth_px, area_width: mon.rect.width() }
}

/// The edge that reserves screen work area: `DockEdge::Top` in macOS Menu Bar mode,
/// otherwise the configured dock edge (`prefs.position`).
pub fn reserve_edge(cx: &App) -> DockEdge {
    cx.try_global::<Host>().map_or_else(
        || {
            cx.try_global::<Settings>().map_or(DockEdge::Bottom, |s| {
                if s.dock_layout_mode == crate::settings::DockLayoutMode::EdgeAndTopPill && s.dock_top_pill.menu_bar_mode {
                    DockEdge::Top
                } else {
                    s.dock_position.edge()
                }
            })
        },
        |h| if h.prefs.menu_bar_mode() { DockEdge::Top } else { h.prefs.position },
    )
}

/// Whether a size slider is at work: the islands follow it but the deferred work (the band, the icons) has not been done yet.
pub fn dock_edge(cx: &App) -> DockEdge {
    cx.try_global::<Host>().map_or_else(|| cx.try_global::<Settings>().map_or(DockEdge::Bottom, |s| s.dock_position.edge()), |h| h.prefs.position)
}

pub fn split_mode(cx: &App) -> bool {
    cx.try_global::<Host>().map_or_else(
        || cx.try_global::<Settings>().is_some_and(|s| s.dock_layout_mode == crate::settings::DockLayoutMode::EdgeAndTopPill),
        |h| h.prefs.split_mode(),
    )
}

pub fn middle_edge(cx: &App) -> DockEdge {
    if split_mode(cx) {
        let left = cx.try_global::<Host>().map_or_else(
            || cx.try_global::<Settings>().is_some_and(|s| s.dock_edge_panel.side == crate::settings::EdgePanelSide::Left),
            |h| h.prefs.edge_panel.side == crate::settings::EdgePanelSide::Left,
        );
        if left { DockEdge::Left } else { DockEdge::Right }
    } else {
        dock_edge(cx)
    }
}

pub fn side_edge(cx: &App) -> DockEdge {
    if split_mode(cx) { DockEdge::Top } else { dock_edge(cx) }
}

pub fn island_edge(kind: Kind, cx: &App) -> DockEdge {
    match kind {
        Kind::Middle => middle_edge(cx),
        Kind::Left | Kind::Right => side_edge(cx),
    }
}

pub fn vertical(cx: &App) -> bool {
    !split_mode(cx) && dock_edge(cx) == DockEdge::Right
}

pub fn middle_vertical(cx: &App) -> bool {
    matches!(middle_edge(cx), DockEdge::Left | DockEdge::Right)
}

pub fn edge_panel_collapsed(mon: MonId, cx: &App) -> bool {
    cx.try_global::<Host>().is_some_and(|h| h.prefs.split_mode() && h.dock(mon).is_some_and(|d| d.edge_spring.value <= 0.0))
}

pub fn edge_panel_closing(mon: MonId, cx: &App) -> bool {
    cx.try_global::<Host>().is_some_and(|h| h.prefs.split_mode() && h.dock(mon).is_some_and(|d| !d.edge_open && d.edge_spring.value > 0.0))
}

pub fn edge_panel_open(mon: MonId, cx: &App) -> bool {
    cx.try_global::<Host>().is_some_and(|h| h.prefs.split_mode() && h.dock(mon).is_some_and(|d| d.edge_open))
}

pub fn edge_panel_anim(mon: MonId, cx: &App) -> Option<f32> {
    let h = cx.try_global::<Host>()?;
    if !h.prefs.split_mode() {
        return None;
    }
    h.dock(mon).map(|d| d.edge_spring.value)
}

/// Exact device-pixel `[x, y, w, h]` of the collapsed Edge Handle inside the stable Middle island
/// window, so `middle.rs` can smoothly interpolate both width AND height (including when the handle
/// is taller than the expanded dock) with zero jump at settle.
pub fn edge_handle_box_in_window(mon: MonId, cx: &App) -> Option<[f32; 4]> {
    let h = cx.try_global::<Host>()?;
    if !h.prefs.split_mode() {
        return None;
    }
    let d = h.dock(mon)?;
    let geo = d.geo?;
    let (mon_info, _) = h.area_of(d)?;
    let ep = h.prefs.edge_panel;
    let side_left = ep.side == crate::settings::EdgePanelSide::Left;
    let handle_g = layout::edge_handle_rect(
        mon_info.rect,
        side_left,
        ep.handle_width,
        ep.handle_height,
        ep.handle_offset_y,
        mon_info.scale(),
    );
    let win = geo.placement(Kind::Middle).window;
    Some([
        (handle_g.left - win.left) as f32,
        (handle_g.top - win.top) as f32,
        handle_g.width() as f32,
        handle_g.height() as f32,
    ])
}

/// Fast per-frame update for the split-mode Edge Panel or Top Pill inside its stable expanded swapchain window.
fn apply_split_frame(mon: MonId, target_kind: Kind, cx: &mut App) {
    let Some(host) = host_mut(cx) else { return };
    let edge = host.prefs.position;
    let Some(dock) = host.dock(mon) else { return };
    let Some(geo) = host.compute_geo(dock) else { return };
    let pl = geo.placement(target_kind);
    let mut right_job: Option<(isize, AnyWindowHandle, Rc<RefCell<IslandGlass>>, [f32; 4], Option<Vec<hit::Part>>)> = None;
    let mut notify_entity_middle = None;
    let mut notify_entity_right = None;
    if let Some(dock) = host.dock_mut(mon) {
        dock.geo = Some(geo);
        if target_kind == Kind::Middle {
            notify_entity_middle = dock.middle.clone();
        } else {
            notify_entity_right = dock.right.clone();
            if let Some((hwnd, handle, glass)) = dock.placed_of(target_kind).map(|p| (p.hwnd, p.handle, p.glass.clone())) {
                let parts = side_parts(&pl, geo.side_unit, 0, edge);
                let changed = region_differs(dock.right_region.as_deref(), &parts);
                if changed {
                    dock.right_region = Some(parts.clone());
                }
                right_job = Some((hwnd, handle, glass, pl.glass_in_window(), changed.then_some(parts)));
            }
        }
    }
    if let Some((hwnd, handle, glass, shape, maybe_parts)) = right_job {
        if let Some(parts) = maybe_parts {
            on_message_loop(cx, move || {
                hit::set_region(hwnd, &parts);
                glass.borrow_mut().set_shape(shape);
            });
        } else {
            glass.borrow_mut().set_shape(shape);
        }
        let _ = handle.update(cx, |_, window, _| window.refresh());
    } else if let Some(e) = notify_entity_right {
        e.update(cx, |_, cx| cx.notify());
    }
    if let Some(e) = notify_entity_middle {
        e.update(cx, |_, cx| cx.notify());
    }
}

fn animate_split_spring(mon: MonId, target_kind: Kind, open: bool, cx: &mut App) {
    let animations_on = crate::settings::animations();
    let now = backdrop::now_ms();
    let Some(host) = host_mut(cx) else { return };
    let to = if open { 1.0 } else { 0.0 };
    let motion = host.prefs.motion;
    let duration_ms = if open {
        (motion.expand_ms.clamp(160, 600)) as f32
    } else {
        (motion.collapse_ms.clamp(140, 500)) as f32
    };
    // Apple HIG rule: subtle bounce is allowed on expand when user enables it, while collapse stays critically damped (0.0).
    let bounce = if open { f32::from(motion.spring_bounce_pct.min(25)) / 100.0 } else { 0.0 };
    let Some(dock) = host.dock_mut(mon) else { return };
    let track = if target_kind == Kind::Middle { &mut dock.edge_spring } else { &mut dock.top_spring };
    let (anim_gen, needs_anim, needs_swapchain_grow) = track.retarget(to, duration_ms, bounce, animations_on, now);
    if !needs_anim {
        request_layout(cx);
        return;
    }
    if needs_swapchain_grow {
        request_layout(cx);
    }
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(16)).await;
            let keep_going = cx.update(|cx| {
                let t = backdrop::now_ms();
                let Some(host) = host_mut(cx) else { return false };
                let Some(d) = host.dock_mut(mon) else { return false };
                let tr = if target_kind == Kind::Middle { &mut d.edge_spring } else { &mut d.top_spring };
                let Some(done) = tr.tick(anim_gen, t) else { return false };
                if done {
                    request_layout(cx);
                } else {
                    apply_split_frame(mon, target_kind, cx);
                }
                !done
            });
            if !keep_going {
                break;
            }
        }
    })
    .detach();
}

fn animate_edge_panel(mon: MonId, open: bool, cx: &mut App) {
    animate_split_spring(mon, Kind::Middle, open, cx);
}

pub const MENU_BAR_HEIGHT: f32 = 30.0;

/// Device-pixel height of EasyBar for a given monitor scale and Bar Size factor (`0.5..=1.5`).
pub fn menu_bar_height_px(scale: f32, side_size: f32) -> i32 {
    (MENU_BAR_HEIGHT * side_size.clamp(0.5, 1.5) * scale).round().max(18.0) as i32
}

pub fn menu_bar_mode(cx: &App) -> bool {
    cx.try_global::<Host>().is_some_and(|h| h.prefs.menu_bar_mode())
}

pub fn top_pill_collapsed(mon: MonId, cx: &App) -> bool {
    cx.try_global::<Host>().is_some_and(|h| h.prefs.split_mode() && !h.prefs.menu_bar_mode() && h.dock(mon).is_some_and(|d| d.top_spring.value < 0.35))
}

pub fn top_pill_anim(mon: MonId, cx: &App) -> Option<(bool, f32)> {
    let h = cx.try_global::<Host>()?;
    if !h.prefs.split_mode() {
        return None;
    }
    if h.prefs.menu_bar_mode() {
        return Some((true, 1.0));
    }
    let d = h.dock(mon)?;
    Some((d.top_pill_open, d.top_spring.value))
}

pub fn top_pill_compact(mon: MonId, cx: &App) -> f32 {
    cx.try_global::<Host>().and_then(|h| h.dock(mon)).map_or(0.0, |d| d.compact_spring.value)
}

fn animate_top_compact(mon: MonId, to: f32, cx: &mut App) {
    let to = to.clamp(0.0, 1.0);
    let animations_on = crate::settings::animations();
    let now = backdrop::now_ms();
    let Some(host) = host_mut(cx) else { return };
    let morph_ms = ((host.prefs.motion.expand_ms + host.prefs.motion.collapse_ms) / 2).clamp(150, 550) as f32;
    let Some(dock) = host.dock_mut(mon) else { return };
    let (cur_x, _, _) = dock.compact_spring.sample(now);
    let grow_bounds = to < cur_x && (cur_x >= 0.999 || cur_x <= 0.001);
    let (anim_gen, needs_anim, _) = dock.compact_spring.retarget(to, morph_ms, 0.0, animations_on, now);
    if !needs_anim {
        request_layout(cx);
        return;
    }
    if to < 1.0 && dock.compact_spring.value >= 1.0 {
        dock.compact_spring.value = 0.998;
    } else if to > 0.0 && dock.compact_spring.value <= 0.0 {
        dock.compact_spring.value = 0.002;
    }
    if grow_bounds {
        request_layout(cx);
    }
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(16)).await;
            let keep_going = cx.update(|cx| {
                let t = backdrop::now_ms();
                let Some(host) = host_mut(cx) else { return false };
                let Some(d) = host.dock_mut(mon) else { return false };
                let Some(settled) = d.compact_spring.tick(anim_gen, t) else { return false };
                if settled {
                    request_layout(cx);
                } else {
                    apply_split_frame(mon, Kind::Right, cx);
                }
                !settled
            });
            if !keep_going {
                break;
            }
        }
    })
    .detach();
}

pub fn split_top_left_width(_mon: MonId, cx: &App) -> f32 {
    let search = cx.try_global::<Host>().map_or(crate::settings::DockSearch::Field, |h| h.prefs.search);
    split_left_section_width(search) + layout::TOP_PILL_DIVIDER
}

pub fn snap_top_pill_open(mon: MonId, cx: &mut App) {
    let now = backdrop::now_ms();
    let changed = host_mut(cx).and_then(|h| {
        if !h.prefs.split_mode() {
            return None;
        }
        let d = h.dock_mut(mon)?;
        let was = d.top_pill_open && (d.top_spring.value - 1.0).abs() < 0.01;
        d.top_pill_open = true;
        d.top_spring.snap(1.0, now);
        d.top_hover_since = None;
        d.top_leave_since = None;
        Some(!was)
    });
    if changed == Some(true) {
        request_layout(cx);
    }
}

fn animate_top_pill(mon: MonId, open: bool, cx: &mut App) {
    animate_split_spring(mon, Kind::Right, open, cx);
}

pub fn size_drag_active(cx: &App) -> bool {
    cx.try_global::<Host>().is_some_and(|h| h.live.dragging())
}

fn host_mut(cx: &mut App) -> Option<&mut Host> {
    if cx.has_global::<Host>() { Some(cx.global_mut::<Host>()) } else { None }
}

// ---------------------------------------------------------------- what the views and the panels ask

/// The screen rectangle (device px) of an island's VISIBLE glass at rest, on the ACTIVE monitor: what a panel is put above and lined up
/// with, and what a click on the island's own button is told from a click outside. NOT the island's window: that is larger (a transparent
/// margin, the middle island's headroom and widening room) and, besides, keeps the system's invisible resize frame. The numbers are the
/// layout's own (`Placement::glass`), the very rectangle the glass is drawn in, so they cannot disagree with it and do not ask Windows
/// anything.
pub fn visible_glass_rect(kind: Kind, cx: &App) -> Option<Rect> {
    let h = cx.try_global::<Host>()?;
    let k = if h.prefs.split_mode() && kind == Kind::Left { Kind::Right } else { kind };
    h.active_dock().geo.map(|g| g.glass(k))
}

/// [`visible_glass_rect`] for the dock on this monitor.
pub fn visible_glass_rect_on(mon: MonId, kind: Kind, cx: &App) -> Option<Rect> {
    let h = cx.try_global::<Host>()?;
    let k = if h.prefs.split_mode() && kind == Kind::Left { Kind::Right } else { kind };
    h.dock(mon)?.geo.map(|g| g.glass(k))
}

/// A side island's glass as it is DRAWN NOW on this monitor's dock (device px, screen coordinates): [`visible_glass_rect_on`] with its
/// top where a thin dock's tall side island has it at the moment. For what is placed on the island's own content (the tray strip's
/// cells, which are centred in the glass); a panel is placed by the glass at rest, because an open panel makes the dock full.
pub fn current_glass_rect_on(mon: MonId, kind: Kind, cx: &App) -> Option<Rect> {
    let dock = cx.try_global::<Host>()?.dock(mon)?;
    let glass = dock.geo?.glass(kind);
    Some(if kind == Kind::Middle { glass } else { layout::edge_axes(lowered_rect(layout::edge_axes(glass, dock_edge(cx)), dock.side_drop), dock_edge(cx)) })
}

/// The glass of this monitor's dock that is FULL height, as one rectangle: what a window docked to the band's edge is measured against
/// (`rf_win::dock::thin::docked_under`: a window that lies under it makes the dock thin, because the full glass reaches into the work
/// area). The middle island's glass; with side islands as tall as the dock it reaches from the left island's left edge to the right
/// island's right edge, so a window snapped beside the middle island counts too (a tall side island would lie on its lowest rows).
pub fn full_glass_span_on(mon: MonId, cx: &App) -> Option<Rect> {
    let host = cx.try_global::<Host>()?;
    let geo = host.dock(mon)?.geo?;
    let edge = host.prefs.position;
    let axes = |r| layout::edge_axes(r, edge);
    let logical = Islands { left: axes(geo.islands.left), middle: axes(geo.islands.middle), right: axes(geo.islands.right) };
    Some(axes(full_glass_span(&logical, host.prefs.side_tall || edge == DockEdge::Right)))
}

fn full_glass_span(islands: &Islands, side_tall: bool) -> Rect {
    if side_tall { Rect { left: islands.left.left, right: islands.right.right, ..islands.middle } } else { islands.middle }
}

/// How high the side islands' glass is on this monitor's dock at this moment, in side-island dock units: the usual height, the middle
/// island's with the setting for tall side islands, and between the two while such a dock goes thin or grows back.
pub fn side_height_on(mon: MonId, cx: &App) -> f32 {
    let Some(host) = cx.try_global::<Host>() else { return layout::SIDE_HEIGHT };
    match host.dock(mon).and_then(|d| d.geo.map(|g| (g, d.side_drop))) {
        Some((g, drop)) => (layout::edge_axes(g.glass(Kind::Left), host.prefs.position).height() - drop) as f32 / g.side_unit.max(0.01),
        None => layout::side_height(host.prefs.side_tall),
    }
}

/// The active monitor's scale and work area (device px): what a panel is kept inside.
pub fn monitor_work(cx: &App) -> Option<(f32, Rect)> {
    let h = cx.try_global::<Host>()?;
    let (mon, _) = h.area_of(h.active_dock())?;
    Some((mon.scale(), mon.work))
}

/// The scale and work area of the monitor `mon`: what a pop-up opened from its dock is sized and kept inside by.
pub fn work_on(mon: MonId, cx: &App) -> Option<(f32, Rect)> {
    let h = cx.try_global::<Host>()?;
    let (mon, _) = h.area_of(h.dock(mon)?)?;
    Some((mon.scale(), mon.work))
}

/// The home (primary) monitor's scale and work area: what the tray strip, which is the home dock's, works from.
pub fn home_work(cx: &App) -> Option<(f32, Rect)> {
    let (mon, _) = cx.try_global::<Host>()?.area()?;
    Some((mon.scale(), mon.work))
}

#[derive(Clone, Copy, Debug)]
pub(super) struct HomeMonitor {
    pub work: Rect,
    pub scale: f32,
}

pub(super) fn home_monitor(cx: &App) -> Option<HomeMonitor> {
    let (mon, _) = cx.try_global::<Host>()?.area()?;
    Some(HomeMonitor { work: mon.work, scale: mon.scale() })
}

pub(super) fn is_dark(cx: &App) -> bool {
    cx.try_global::<Env>().is_none_or(|e| e.dark)
}

pub(super) fn lowest_island_hwnd(cx: &App) -> isize {
    let Some(h) = cx.try_global::<Host>() else { return 0 };
    let hwnds: Vec<isize> = h.home().placed.iter().map(|p| p.hwnd).collect();
    rf_win::dock::band_backdrop::lowest_island(&hwnds)
}

pub(super) fn dock_window_rects(cx: &App) -> Vec<Rect> {
    let Some(h) = cx.try_global::<Host>() else { return Vec::new() };
    let Some(geo) = h.home().geo else { return Vec::new() };
    [Kind::Left, Kind::Middle, Kind::Right].into_iter().map(|k| geo.glass(k)).collect()
}

/// Device px per dock unit (the monitor's scale times the dock's size) as of the last layout, for the dock on this monitor.
/// `None` before a layout.
pub fn dock_unit_on(mon: MonId, cx: &App) -> Option<f32> {
    cx.try_global::<Host>()?.dock(mon)?.geo.map(|g| g.unit)
}

/// Device px per side-island dock unit on the active monitor (equal to `unit` when `dock_side_same` is on).
pub fn side_unit(cx: &App) -> Option<f32> {
    let h = cx.try_global::<Host>()?;
    h.active_dock().geo.map(|g| g.side_unit)
}

/// [`side_unit`] for the dock on this monitor.
pub fn side_unit_on(mon: MonId, cx: &App) -> Option<f32> {
    cx.try_global::<Host>()?.dock(mon)?.geo.map(|g| g.side_unit)
}

/// What the left island needs to decide whether its weather has room for the condition line: the display's width (the work area) and
/// the right and the middle islands' widths, all in side-island dock units. From the last layout the host worked out, so no question is
/// asked of Windows (the left island asks at every frame). `None` before the host has seen a monitor. The weather is the home dock's.
pub fn weather_room(cx: &App) -> Option<(f32, f32, f32)> {
    let host = cx.try_global::<Host>()?;
    let home = host.home();
    let geo = home.geo?;
    let su = geo.side_unit.max(0.01);
    Some((geo.area_width as f32 / su, home.widths.right, home.widths.middle * (geo.unit / su)))
}

/// An island's window on the home monitor: for the tray strip, which takes the keyboard for the home dock's right island.
pub fn home_island_window(kind: Kind, cx: &App) -> Option<(AnyWindowHandle, isize)> {
    cx.try_global::<Host>()?.home().placed_of(kind).map(|p| (p.handle, p.hwnd))
}

/// An island's window on this monitor's dock: for the grown glass, which raises the island it grew from (its own monitor's, whatever
/// the pointer has made the active one since).
pub fn island_window_on(mon: MonId, kind: Kind, cx: &App) -> Option<(AnyWindowHandle, isize)> {
    cx.try_global::<Host>()?.dock(mon)?.placed_of(kind).map(|p| (p.handle, p.hwnd))
}

/// An island's glass on the active monitor (its tone is the panel's).
pub fn island_glass(kind: Kind, cx: &App) -> Option<Rc<RefCell<IslandGlass>>> {
    let h = cx.try_global::<Host>()?;
    h.active_dock().placed_of(kind).map(|p| p.glass.clone())
}

/// The right island's view of the dock on this monitor (a panel that grows out of it tells it to draw again when the growth starts and ends).
pub fn right_island_on(mon: MonId, cx: &App) -> Option<Entity<RightIsland>> {
    cx.try_global::<Host>()?.dock(mon)?.right.clone()
}

/// Every dock's right island (the bell's badge is on all of them).
pub fn right_islands(cx: &App) -> Vec<Entity<RightIsland>> {
    cx.try_global::<Host>().map(|h| h.docks.iter().filter_map(|d| d.right.clone()).collect()).unwrap_or_default()
}

/// Every dock's left island (what is typed in the Start panel is shown on the one whose panel it is, and kept on the others).
pub fn left_islands(cx: &App) -> Vec<Entity<LeftIsland>> {
    cx.try_global::<Host>().map(|h| h.docks.iter().filter_map(|d| d.left.clone()).collect()).unwrap_or_default()
}

/// The left island's view of the dock on this monitor.
pub fn left_island_on(mon: MonId, cx: &App) -> Option<Entity<LeftIsland>> {
    cx.try_global::<Host>()?.dock(mon)?.left.clone()
}

/// Whether this window is one of the islands' windows, on any monitor.
pub fn is_island_window(hwnd: isize, cx: &App) -> bool {
    cx.try_global::<Host>().is_some_and(|h| h.docks.iter().any(|d| d.placed.iter().any(|p| p.hwnd == hwnd)))
}

/// The middle island's view of the dock on this monitor.
pub(super) fn middle_island_on(mon: MonId, cx: &App) -> Option<Entity<MiddleIsland>> {
    cx.try_global::<Host>()?.dock(mon)?.middle.clone()
}

/// Every dock's middle island (the thin dock, a new size and the settings tell them all).
pub(super) fn middle_islands(cx: &App) -> Vec<(MonId, Entity<MiddleIsland>)> {
    cx.try_global::<Host>().map(|h| h.docks.iter().filter_map(|d| d.middle.clone().map(|m| (d.id, m))).collect()).unwrap_or_default()
}

/// Whether a full-screen application is in front on the ACTIVE monitor (its islands are hidden): what the panels and the pop-ups ask.
pub fn is_fullscreen(cx: &App) -> bool {
    cx.try_global::<Host>().is_some_and(|h| h.active_dock().fullscreen)
}

/// Whether a full-screen application is in front on ANY monitor that has a dock: the keyboard layer stands down for it.
pub fn any_fullscreen(cx: &App) -> bool {
    cx.try_global::<Host>().is_some_and(|h| h.docks.iter().any(|d| d.fullscreen))
}

/// What the dock on this monitor holds.
pub fn content_on(mon: MonId, cx: &App) -> Content {
    cx.try_global::<Host>().and_then(|h| h.dock(mon)).map_or(Content::HOME, |d| d.content)
}

/// The dock's size factor on this monitor (1.0 before the dock has published its environment). The home dock's is the global `Env`'s.
pub fn size_on(mon: MonId, cx: &App) -> f32 {
    env_on(mon, cx).size
}

/// The left and right islands' size factor on this monitor: follows [`size_on`] when `dock_side_same` is on, otherwise the
/// independent side-island scale fitted to this monitor's width.
pub fn side_size_on(mon: MonId, cx: &App) -> f32 {
    let Some(h) = cx.try_global::<Host>() else { return size_on(mon, cx) };
    if h.prefs.side_same {
        return size_on(mon, cx);
    }
    h.dock(mon)
        .and_then(|d| h.scale_side_size_of(d))
        .map_or_else(|| rf_win::dock::size::sane(size_live::factor(super::size_pref::side_permille(h.prefs.side_same, h.prefs.side_size, h.prefs.size))), |(_, s)| rf_win::dock::size::sane(s))
}

/// The environment of the dock on this monitor: the system's look (shared) with this monitor's scale and size. The home dock's is the
/// global one, bit for bit.
pub fn env_on(mon: MonId, cx: &App) -> Env {
    let env = cx.try_global::<Env>().copied().unwrap_or_else(|| Env::read_sized(1.0, 1.0));
    if mon.is_home() {
        return env;
    }
    let Some(h) = cx.try_global::<Host>() else { return env };
    match h.dock(mon).and_then(|d| h.scale_size_of(d)) {
        Some((scale, size)) => Env { scale: if scale > 0.0 { scale } else { 1.0 }, size: rf_win::dock::size::sane(size), ..env },
        None => env,
    }
}

/// The docks' monitors: the number of each dock and its monitor as it was last placed for. The home dock's is the primary monitor's.
pub fn dock_monitors(cx: &App) -> Vec<(MonId, MonitorInfo)> {
    let Some(h) = cx.try_global::<Host>() else { return Vec::new() };
    h.docks.iter().filter_map(|d| h.area_of(d).map(|(m, _)| (d.id, m))).collect()
}

/// What apps the dock on this monitor shows: the rule and the monitor (its handle) it is applied for. Everywhere (nothing is asked about
/// any window) when there is only one dock: a single monitor, or the switch off, is the dock of before.
pub fn apps_rule(mon: MonId, cx: &App) -> (monitors::AppsWhere, isize) {
    let Some(h) = cx.try_global::<Host>() else { return (monitors::AppsWhere::Everywhere, 0) };
    let handle = h.dock(mon).and_then(|d| h.area_of(d)).map_or(0, |(m, _)| m.handle);
    monitors::rule_for(h.docks.len(), h.prefs.apps_where.rule_on(mon == MonId::HOME), handle)
}

/// How many docks there are (1: today's single dock).
pub fn dock_count(cx: &App) -> usize {
    cx.try_global::<Host>().map_or(1, |h| h.docks.len())
}

/// The dock whose monitor the pointer is on (the home dock when it is on none).
pub fn monitor_at_pointer(cx: &App) -> MonId {
    let pointer = rf_win::dock::zoomwatch::pointer().map(|(x, y, _)| (x, y));
    let rects: Vec<(MonId, Rect)> = dock_monitors(cx).into_iter().map(|(id, m)| (id, m.rect)).collect();
    monitors::panel_target(None, pointer, &rects, &MonId::HOME)
}

/// The monitor the panels, the app menu and the previews work on now.
pub fn active(cx: &App) -> MonId {
    cx.try_global::<Host>().map_or(MonId::HOME, |h| h.active_dock().id)
}

/// An island of this monitor was pressed or hovered: the pop-ups work there from now on. Ignored while a panel is open (it keeps its
/// monitor until it is gone).
pub fn set_active(mon: MonId, cx: &mut App) {
    if super::panel::is_open(cx) {
        return;
    }
    force_active(mon, cx);
}

/// An island of this monitor wants a pop-up (a preview, a menu) placed on its own monitor: true when the pop-ups work there now. False
/// while a panel is open on another monitor's dock: everything the pop-ups ask (work area, glass, unit) would answer for that other
/// monitor, so the pop-up would be placed from the wrong monitor's numbers.
pub fn claim_active(mon: MonId, cx: &mut App) -> bool {
    set_active(mon, cx);
    active(cx) == mon
}

/// A panel is being opened on this monitor.
pub(super) fn force_active(mon: MonId, cx: &mut App) {
    if let Some(h) = host_mut(cx)
        && h.dock(mon).is_some()
    {
        h.active = mon;
    }
}

/// The base of every island view: the window-sized box, text colour, and - only while the glass is not running - the island's own
/// rounded translucent fill, so the dock is never invisible. The colours are the island's palette at this moment (see `tone.rs`);
/// `size` is the dock's size factor (the lengths here are dock units).
pub fn island_box(pal: Palette, fallback: bool, size: f32) -> Div {
    if super::look::emperor() {
        let dark = super::look::emperor_dark();
        let emp_pal = Palette { mix: if dark { 0.0 } else { 1.0 } };
        return div()
            .size_full()
            .text_size(px(13. * size))
            .text_color(emp_pal.text().hsla())
            .bg(rgb(if dark { 0x09090B } else { 0xFFFFFF }))
            .border_1()
            .border_color(rgb(super::look::EMPEROR_GOLD))
            .rounded(px(radius() * size));
    }
    let wash = (!fallback).then(|| super::look::glass_wash(pal.mix < 0.5)).flatten();
    div()
        .size_full()
        .text_size(px(13. * size))
        .text_color(pal.text().hsla())
        .when(fallback, |d| d.bg(pal.fallback_fill().hsla()).rounded(px(radius() * size)))
        .when_some(wash, |d, w| d.bg(w.hsla()).rounded(px(radius() * size)))
}

/// Returns active EasyBar visual configuration when EasyBar mode is enabled:
/// `(bar_theme, bar_opacity, bar_is_plain, bar_is_emperor, bar_is_emperor_dark, bar_adaptive_tone)`.
pub fn bar_visuals(cx: &App) -> Option<(crate::settings::ThemePref, f32, bool, bool, bool, Option<bool>)> {
    let host = cx.try_global::<Host>()?;
    if !host.prefs.menu_bar_mode() {
        return None;
    }
    Some((
        host.prefs.bar_theme(),
        host.prefs.bar_opacity(),
        host.prefs.bar_is_plain(),
        host.prefs.bar_is_emperor(),
        host.prefs.bar_is_emperor_dark(),
        host.prefs.top_pill.bar_adaptive_tone,
    ))
}

/// Returns `(emperor, emperor_dark)` appropriate for panels launched from EasyBar or Dock.
pub fn effective_panel_emperor(cx: &App) -> (bool, bool) {
    if let Some((_, _, _, emp, emp_dark, _)) = bar_visuals(cx) {
        (emp, emp_dark)
    } else {
        (super::look::emperor(), super::look::emperor_dark())
    }
}

/// Active theme preference for panels, widgets, and the OSD pill (respecting EasyBar theme override when in bar mode).
pub fn effective_panel_theme(cx: &App) -> crate::settings::ThemePref {
    if let Some((bar_theme, ..)) = bar_visuals(cx) {
        bar_theme
    } else {
        crate::settings::dock_theme_override()
    }
}

/// Active Translucent/Acrylic surface opacity for panels, widgets, and the OSD pill.
pub fn effective_panel_opacity(cx: &App) -> f32 {
    if let Some((_, op, ..)) = bar_visuals(cx) {
        op
    } else {
        crate::settings::translucent_opacity()
    }
}

/// Raw glass palette and fallback state without global Emperor override (for per-bar theming).
pub fn frame_palette_raw(glass: &RefCell<IslandGlass>, window: &mut Window) -> (Palette, bool) {
    let now = backdrop::now_ms();
    let (pal, settled, fallback) = {
        let g = glass.borrow();
        (g.palette(now), g.tone_settled(now), !g.merged() && (g.fallback() || g.plain()))
    };
    if !settled {
        window.request_animation_frame();
    }
    (pal, fallback)
}

/// What a view needs of its island's glass for one frame: the palette now, and a request for another frame while the foreground is
/// still turning from one look to the other.
pub fn frame_palette(glass: &RefCell<IslandGlass>, window: &mut Window) -> (Palette, bool) {
    if super::look::emperor() {
        return (Palette { mix: if super::look::emperor_dark() { 0.0 } else { 1.0 } }, true);
    }
    frame_palette_raw(glass, window)
}

/// The root of the left and the right island's window: the island's own view, inset by its margin, so that the view
/// sees a box exactly as big as the glass (which is how it was laid out when the window was as big as the glass). The middle island lays
/// itself out in the whole window.
struct Frame<V: Render + 'static> {
    inner: Entity<V>,
    mon: MonId,
    kind: Kind,
    /// Inset the view by the margins (the left and the right island); the middle island lays itself out in the whole window.
    inset: bool,
}

impl<V: Render + 'static> Render for Frame<V> {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.inset {
            return div().size_full().child(self.inner.clone()).into_any_element();
        }
        if let Some([l, t, w, h]) = glass_box_logical_on(self.mon, self.kind, cx) {
            return div()
                .size_full()
                .relative()
                .child(div().absolute().left(px(l)).top(px(t)).w(px(w)).h(px(h)).child(self.inner.clone()))
                .into_any_element();
        }
        let [l, t, r, b] = insets_on(self.mon, self.kind, cx).margins;
        div().size_full().pl(px(l)).pt(px(t)).pr(px(r)).pb(px(b)).child(self.inner.clone()).into_any_element()
    }
}

/// Runs `job` from the message loop, outside any update of the app (see the module docs).
pub(super) fn on_message_loop(cx: &App, job: impl FnOnce() + 'static) {
    cx.foreground_executor()
        .spawn(async move {
            job();
        })
        .detach();
}

/// An island view reports that its contents need another width (logical px): the islands are placed again.
pub fn set_width(mon: MonId, kind: Kind, width: f32, cx: &mut App) {
    let Some(host) = host_mut(cx) else { return };
    let Some(dock) = host.dock_mut(mon) else { return };
    let slot = match kind {
        Kind::Left => &mut dock.widths.left,
        Kind::Middle => &mut dock.widths.middle,
        Kind::Right => &mut dock.widths.right,
    };
    if (*slot - width).abs() < 0.5 {
        return;
    }
    *slot = width;
    request_layout(cx);
}

/// What the system is told about one island's window for a layout: where it is, and which part of it takes the pointer (`None`: the
/// island's own view decides, see [`request_layout`]).
struct Job {
    hwnd: isize,
    window: Rect,
    parts: Option<Vec<hit::Part>>,
}

/// The pieces of a window that take the pointer when nothing sticks out of the glass: the glass itself.
fn rest_parts(pl: &Placement, unit: f32) -> Vec<hit::Part> {
    side_parts(pl, unit, 0, DockEdge::Bottom)
}

/// [`rest_parts`] for a side island whose glass is lowered by `drop` device px.
fn side_parts(pl: &Placement, unit: f32, drop: i32, edge: DockEdge) -> Vec<hit::Part> {
    let shape = lowered_on_edge(pl.glass_in_window(), drop, edge);
    let r = (layout::px(radius(), unit) as f32).min((shape[2].min(shape[3]) * 0.5).max(0.0));
    hit::parts(shape, r, &[], pl.window.width(), pl.window.height())
}

fn square_parts(pl: &Placement) -> Vec<hit::Part> {
    let shape = pl.glass_in_window();
    hit::parts(shape, 0.0, &[], pl.window.width(), pl.window.height())
}

/// A glass rectangle (x, y, w, h) with its top `drop` px lower and its bottom where it was.
fn lowered(glass: [f32; 4], drop: i32) -> [f32; 4] {
    let d = (drop as f32).clamp(0.0, glass[3].max(0.0));
    [glass[0], glass[1] + d, glass[2], glass[3] - d]
}

fn lowered_on_edge(glass: [f32; 4], drop: i32, edge: DockEdge) -> [f32; 4] {
    if edge == DockEdge::Bottom { return lowered(glass, drop); }
    let b = lowered([glass[1], glass[0], glass[3], glass[2]], drop);
    [b[1], b[0], b[3], b[2]]
}

fn lowered_rect(glass: Rect, drop: i32) -> Rect {
    Rect { top: glass.top + drop.clamp(0, glass.height().max(0)), ..glass }
}

/// How far (device px) the side islands' glass is lowered at this moment. With the setting for side islands as tall as the dock the
/// layout makes their glass, and the window around it, as high as the middle island's (`full_px`); while the dock is thin the middle
/// glass is lower, and the side ones follow it pixel for pixel (`thin::glass_height_px`, the same numbers the middle island draws
/// with), so the three are one height at every moment of the motion. Without the setting the side islands never move: nothing.
#[cfg(test)]
pub fn side_drop(tall: bool, full_px: i32, unit: f32, sq: &Squeeze) -> i32 {
    side_drop_for(tall, full_px, unit, unit, sq)
}

/// [`side_drop`] when the side islands have their own `side_unit`: never shrinks a tall side island below its own scaled height
/// (`px(SIDE_HEIGHT, side_unit)`), so enlarged side contents are never clipped while the middle island goes thin.
pub fn side_drop_for(tall: bool, full_px: i32, unit: f32, side_unit: f32, sq: &Squeeze) -> i32 {
    if !tall || sq.is_full() {
        return 0;
    }
    let min_side = layout::px(layout::SIDE_HEIGHT, side_unit);
    let now = (rf_win::dock::thin::glass_height_px(sq, unit, full_px as f32).round() as i32).max(min_side);
    (full_px - now).clamp(0, full_px.max(0))
}

/// The middle island of this dock is drawn at this squeeze (called with every frame of it): side islands that are as tall as the dock
/// get their glass, the part of their window that takes the pointer and their view's box for it. Nothing is done when the height is the
/// one they have. Like the middle island's frame, the region and the glass go in one task from the message loop, the region first.
pub fn set_side_squeeze(mon: MonId, sq: &Squeeze, cx: &mut App) {
    let Some(host) = host_mut(cx) else { return };
    let edge = host.prefs.position;
    let tall = host.prefs.side_tall || edge == DockEdge::Right;
    let Some(dock) = host.dock_mut(mon) else { return };
    let Some(geo) = dock.geo else { return };
    let drop = side_drop_for(tall, layout::edge_axes(geo.glass(Kind::Left), edge).height(), geo.unit, geo.side_unit, sq);
    if drop == dock.side_drop {
        return;
    }
    dock.side_drop = drop;
    let jobs: Vec<(isize, Rc<RefCell<IslandGlass>>, [f32; 4], Vec<hit::Part>)> = dock
        .placed
        .iter()
        .filter(|p| p.kind != Kind::Middle)
        .map(|p| {
            let pl = geo.placement(p.kind);
            (p.hwnd, p.glass.clone(), lowered_on_edge(pl.glass_in_window(), drop, edge), side_parts(&pl, geo.side_unit, drop, edge))
        })
        .collect();
    let (left, right) = (dock.left.clone(), dock.right.clone());
    cx.spawn(async move |cx| {
        for (hwnd, glass, shape, parts) in jobs {
            hit::set_region(hwnd, &parts);
            glass.borrow_mut().set_shape(shape);
        }
        // the views are laid out in the glass as it is now (`insets_on`): they draw again
        cx.update(|cx| {
            if let Some(v) = &left {
                v.update(cx, |_, cx| cx.notify());
            }
            if let Some(v) = &right {
                v.update(cx, |_, cx| cx.notify());
            }
        });
    })
    .detach();
    // (the gaps beside a side island are as high as its glass)
    super::gaps::refresh(cx);
}

/// Places the windows of every dock by the current work area, scale and widths. The rectangles are worked out now, the windows are moved
/// from the message loop. Each side island's glass is told where it is in its window, and its window's region is set to its glass.
/// The middle island is different: its region and its glass follow the icons that stand out of the glass, which only its view knows
/// (a rest region here would cut off an icon that is grown at this moment), so it is only told to draw again, and the region it was
/// last given is forgotten so that the view's next frame sets it for the new window even if its pieces came out the same.
pub fn request_layout(cx: &mut App) {
    refresh_hide_flag(cx);
    // (how thin each dock is right now: a tall side island's glass is placed for it, see `side_drop`)
    let squeezes: Vec<(MonId, Squeeze)> = cx.try_global::<Host>().map(|h| h.docks.iter().map(|d| (d.id, super::thin::squeeze(d.id, cx))).collect()).unwrap_or_default();
    let adaptive = cx.try_global::<Settings>().is_none_or(|s| s.dock_adaptive_tone);
    let Some(host) = host_mut(cx) else { return };
    let edge = host.prefs.position;
    let tall = host.prefs.side_tall || edge == DockEdge::Right;
    let mut jobs: Vec<Job> = Vec::new();
    for (id, sq) in squeezes {
        // (what the dock holds depends on the room it has, and the layout on what it holds: the content first)
        let content = host.dock(id).map(|d| host.content_of(d));
        let Some(dock) = host.dock(id) else { continue };
        let Some(geo) = host.compute_geo(dock) else { continue };
        let menu_bar = host.prefs.menu_bar_mode();
        let right_plain = host.prefs.right_is_plain();
        let dock_plain = host.prefs.dock_is_plain();
        let bar_fx = host.prefs.bar_glass_effects();
        let dock_tone = host.prefs.dock_theme_tone(adaptive);
        let bar_tone = host.prefs.bar_theme_tone(adaptive);
        let now = backdrop::now_ms();
        if let Some(dock) = host.dock_mut(id) {
            if let Some(c) = content {
                dock.content = c;
            }
            dock.geo = Some(geo);
            let drop = side_drop_for(tall, layout::edge_axes(geo.glass(Kind::Left), edge).height(), geo.unit, geo.side_unit, &sq);
            dock.side_drop = drop;
            for p in &dock.placed {
                let pl = geo.placement(p.kind);
                let own = p.kind != Kind::Middle;
                if p.kind == Kind::Right {
                    let mut g = p.glass.borrow_mut();
                    g.set_square(menu_bar);
                    g.set_fx_override(bar_fx);
                    g.set_theme_tone(if menu_bar { bar_tone } else { dock_tone }, now);
                    g.set_plain(right_plain);
                } else {
                    let mut g = p.glass.borrow_mut();
                    g.set_fx_override(None);
                    g.set_theme_tone(dock_tone, now);
                    g.set_plain(dock_plain);
                }
                if own {
                    p.glass.borrow_mut().set_shape(lowered_on_edge(pl.glass_in_window(), drop, edge));
                }
                let parts = own.then(|| {
                    if p.kind == Kind::Right && menu_bar {
                        square_parts(&pl)
                    } else {
                        side_parts(&pl, geo.side_unit, drop, edge)
                    }
                });
                jobs.push(Job { hwnd: p.hwnd, window: pl.window, parts });
            }
            dock.region = None;
            dock.right_region = None;
        }
    }
    on_message_loop(cx, move || {
        for j in jobs {
            island::place(j.hwnd, j.window);
            if let Some(parts) = &j.parts {
                hit::set_region(j.hwnd, parts);
            }
        }
    });
    // the views' margins follow, and the middle islands send their region and their glass for the new window
    cx.refresh_windows();
    // a panel grown out of an island works its glass out again for the island's new rectangle (nothing when none is grown)
    super::panel::layout_applied(cx);
    // where the thin dock's "near" is follows the rectangles
    super::thin::layout_applied(cx);
    // the corners follow the monitors, and the taskbar's hide
    super::corners::refresh(cx);
    super::gaps::refresh(cx);
    super::band_backdrop::refresh(cx);
    super::widgets::refresh(cx);
    super::easy_island::poke_live_tick(cx);
}

/// A middle island's frame of the animation: where its glass is inside its window (device px) and which parts of the window take the
/// pointer. Called for every frame while the icons are magnified (and when the layout changes). Nothing is sent when neither differs
/// from what was sent last. What is sent goes in ONE task from the message loop, the region first and then the glass: the window's
/// region only ever lags the scene by the task, and never lets the system clip a glass or an icon that has just grown (the region is
/// only a pixel larger than they are).
pub fn set_middle_frame(mon: MonId, glass: &Rc<RefCell<IslandGlass>>, shape: [f32; 4], parts: Vec<hit::Part>, cx: &mut App) {
    let (hwnd, shape_moved) = {
        let g = glass.borrow();
        (g.hwnd(), g.shape() != shape)
    };
    if hwnd == 0 {
        return;
    }
    let Some(dock) = host_mut(cx).and_then(|h| h.dock_mut(mon)) else { return };
    let region_moved = region_differs(dock.region.as_deref(), &parts);
    if !region_moved && !shape_moved {
        return;
    }
    if region_moved {
        dock.region = Some(parts.clone());
        let glass = glass.clone();
        on_message_loop(cx, move || {
            hit::set_region(hwnd, &parts);
            glass.borrow_mut().set_shape(shape);
        });
    } else {
        glass.borrow_mut().set_shape(shape);
    }
}

/// Whether the region the window was last given (`None`: none, or forgotten because the window was placed again) is not the one these
/// `parts` make. A forgotten region always differs, even from the same pieces: it is the new window that has none.
fn region_differs(last: Option<&[hit::Part]>, parts: &[hit::Part]) -> bool {
    last != Some(parts)
}

/// Shows or hides the islands of one dock (a full-screen application is in front on its monitor, or left it).
fn apply_visibility(mon: MonId, cx: &mut App) {
    // a slide under way stops here, and its windows go back to their places
    let stopped = host_mut(cx).and_then(|h| h.dock_mut(mon)).map(|d| {
        d.slide_gen = d.slide_gen.wrapping_add(1);
        std::mem::replace(&mut d.sliding, false)
    });
    let Some(host) = cx.try_global::<Host>() else { return };
    let Some(dock) = host.dock(mon) else { return };
    let visible = !dock.fullscreen && !dock.tucked;
    let split = host.prefs.split_mode();
    let hwnds: Vec<(isize, bool)> = dock
        .placed
        .iter()
        .map(|p| {
            // In split mode, Kind::Right is the single unified Top-Center Pill and Kind::Left stays hidden.
            let show = visible && (!split || p.kind != Kind::Left);
            (p.hwnd, show)
        })
        .collect();
    let home: Vec<(isize, Rect)> = if stopped == Some(true) { island_windows(dock) } else { Vec::new() };
    let panel_here = host.active_dock().id == mon;
    on_message_loop(cx, move || {
        for (h, r) in home {
            island::place(h, r);
        }
        for (h, show) in hwnds {
            island::set_visible(h, show);
        }
    });
    // a panel above a hidden island would float on its own
    if !visible && panel_here {
        super::panel::close(rf_win::dock::panel::CloseCause::FullScreen, cx);
    }
    // (a full-screen program takes the screen's corners too)
    super::corners::refresh(cx);
    super::gaps::refresh(cx);
    super::band_backdrop::refresh(cx);
    super::widgets::refresh(cx);
    super::easy_island::poke_live_tick(cx);
}

/// Per-monitor inputs for the maximised-dock backdrop animator (`band_backdrop.rs`).
/// Returns `None` when the host is missing or the backdrop setting is `Off` so `refresh` can retract cleanly (issue 1065).
pub(super) fn backdrop_inputs(cx: &App) -> Option<Vec<super::band_backdrop::MonInput>> {
    let host = cx.try_global::<Host>()?;
    let style = match host.prefs.maximized_backdrop {
        crate::settings::DockMaximizedBackdrop::Off => return None,
        crate::settings::DockMaximizedBackdrop::MergeBar => rf_win::dock::band_backdrop::Style::MergeBar,
        crate::settings::DockMaximizedBackdrop::Blur => rf_win::dock::band_backdrop::Style::Blur,
        crate::settings::DockMaximizedBackdrop::Solid => rf_win::dock::band_backdrop::Style::Solid,
    };
    let always = host.prefs.backdrop_always;
    let read_pending = !always && super::thin::is_read_pending(cx);
    let dark = cx.try_global::<Env>().is_none_or(|e| e.dark);
    let edge = host.prefs.position;
    let glass_avail = crate::settings::glass_available();
    let use_glass = match style {
        rf_win::dock::band_backdrop::Style::MergeBar => !host.prefs.opaque && glass_avail,
        rf_win::dock::band_backdrop::Style::Blur => glass_avail,
        rf_win::dock::band_backdrop::Style::Solid => false,
    };
    let mons = host.docks
        .iter()
        .filter_map(|d| {
            let hwnds: Vec<isize> = d.placed.iter().map(|p| p.hwnd).collect();
            let behind_hwnd = rf_win::dock::band_backdrop::lowest_island(&hwnds);
            let middle_hwnd = d.placed_of(Kind::Middle).map_or(0, |p| p.hwnd);
            let (mon, area) = host.area_of(d).unwrap_or((d.monitor, d.monitor.rect));
            let (scale, size) = host.scale_size_of(d)?;
            let unit = rf_win::dock::size::unit(scale, size);
            let fallback = rf_win::dock::thin::reserved_thickness(unit, super::thin::band_is_thin_on(d.id, cx));
            let band = rf_win::dock::band_backdrop::band_rect(area, mon.work, edge, fallback);
            let maximized = !always && super::thin::is_maximized_on(d.id, cx);
            let wanted = rf_win::dock::band_backdrop::wanted(host.prefs.reserve, host.prefs.autohide, d.fullscreen, d.tucked, maximized, always);
            let rest_side = |kind: Kind| {
                let g = d.geo?.glass(kind);
                Some(layout::edge_axes(lowered_rect(layout::edge_axes(g, edge), d.side_drop), edge))
            };
            let left_glass = rest_side(Kind::Left);
            let sq = super::thin::squeeze(d.id, cx);
            let middle_glass = d.geo.map(|g| {
                let raw = layout::edge_axes(g.glass(Kind::Middle), edge);
                let cur_h = if sq.is_full() {
                    raw.height()
                } else {
                    rf_win::dock::thin::glass_height_px(&sq, unit, raw.height() as f32).round() as i32
                };
                let drop = (raw.height() - cur_h).max(0);
                layout::edge_axes(lowered_rect(raw, drop), edge)
            });
            let right_glass = rest_side(Kind::Right);
            let left_win = d.geo.map(|g| g.placement(Kind::Left).window);
            let middle_win = d.geo.map(|g| g.placement(Kind::Middle).window);
            let right_win = d.geo.map(|g| g.placement(Kind::Right).window);
            let radius_px = super::backdrop::radius_px(unit);
            let effective_dark = if use_glass && style == rf_win::dock::band_backdrop::Style::MergeBar {
                d.placed_of(Kind::Middle).map_or(dark, |p| p.glass.borrow().dark())
            } else {
                dark
            };
            Some(super::band_backdrop::MonInput {
                mon: d.id,
                wanted,
                fullscreen: d.fullscreen,
                monitor_rect: area,
                read_pending,
                style,
                dark: effective_dark,
                use_glass,
                edge,
                band,
                left_glass,
                middle_glass,
                right_glass,
                left_win,
                middle_win,
                right_win,
                radius_px,
                behind_hwnd,
                middle_hwnd,
            })
        })
        .collect();
    Some(mons)
}

/// Applies per-island HyperGlass shader effects (progressive pixel-by-pixel clip rects during `MergeBar`)
/// and per-island backdrop tone locks (`[Left, Middle, Right]`).
pub(super) fn sync_island_effects(
    states: &[(
        MonId,
        rf_win::glass::GlassEffects,
        rf_win::glass::GlassEffects,
        rf_win::glass::GlassEffects,
        [Option<bool>; 3],
    )],
    cx: &mut App,
) {
    let mut tone_changed = false;
    if let Some(host) = cx.try_global::<Host>() {
        let now = backdrop::now_ms();
        for d in &host.docks {
            let (l_fx, m_fx, r_fx, tone_locks) = states
                .iter()
                .find(|(id, ..)| *id == d.id)
                .map_or(
                    (Default::default(), Default::default(), Default::default(), [None; 3]),
                    |&(_, l, m, r, locks)| (l, m, r, locks),
                );
            for p in &d.placed {
                let (fx, lock) = match p.kind {
                    Kind::Left => (l_fx, tone_locks[0]),
                    Kind::Middle => (m_fx, tone_locks[1]),
                    Kind::Right => (r_fx, tone_locks[2]),
                };
                let mut g = p.glass.borrow_mut();
                g.set_effects(fx);
                tone_changed |= g.set_backdrop_dark(lock, now);
            }
        }
    }
    if tone_changed {
        crate::shell::cover::refresh_dock_windows(cx);
    }
}

/// Opens the Dock's own right-click menu (same as Shift+Right-Click on an island) when the user right-clicks anywhere on the
/// maximised backdrop strip (`Blur`, `Solid`, or `MergeBar`), or, with the setting for it, in the room between two islands (`gaps.rs`).
pub(super) fn open_backdrop_menu(mon: MonId, screen_x: i32, screen_y: i32, cx: &mut App) {
    let Some((kind, glass)) = cx.try_global::<Host>().and_then(|host| {
        let d = host.dock(mon)?;
        let p = d.placed_of(Kind::Middle).or_else(|| d.placed.first())?;
        Some((p.kind, p.glass.clone()))
    }) else {
        return;
    };
    let anchor = if vertical(cx) { screen_y } else { screen_x };
    super::island_menu::open(
        super::island_menu::MenuRequest {
            kind,
            spot: super::island_menu::Spot::Glass,
            mon,
            offered: Vec::new(),
            tray: false,
            anchor_x: anchor as f32,
            glass,
            ime: None,
        },
        cx,
    );
}

/// Applies per-island merged hand-off states (`(mon, left, middle, right)`) from `band_backdrop.rs` (used for solid-mode fallback).
/// Any monitor not listed is released.
pub(super) fn sync_merged_islands(states: &[(MonId, bool, bool, bool)], cx: &mut App) {
    let mut changed = false;
    if let Some(host) = cx.try_global::<Host>() {
        for d in &host.docks {
            let (hl, hm, hr) = states.iter().find(|(id, ..)| *id == d.id).map_or((false, false, false), |&(_, l, m, r)| (l, m, r));
            for p in &d.placed {
                let want = match p.kind {
                    Kind::Left => hl,
                    Kind::Middle => hm,
                    Kind::Right => hr,
                };
                changed |= p.glass.borrow_mut().set_merged(want);
            }
        }
    }
    if changed {
        cx.refresh_windows();
    }
}

/// Immediately polls every island's adaptive tone (called when a Solid backdrop finishes retracting so the tint updates right away
/// instead of waiting up to `TONE_EVERY`).
pub(super) fn poll_tones_now(cx: &mut App) {
    let Some(host) = cx.try_global::<Host>() else { return };
    let now = backdrop::now_ms();
    let mut changed = false;
    for p in host.docks.iter().flat_map(|d| &d.placed) {
        changed |= p.glass.borrow_mut().poll_tone(now);
    }
    if changed {
        crate::shell::cover::refresh_dock_windows(cx);
    }
}

/// The monitors whose bottom corners are ours now (see `rf_win::dock::corners`): each as `(dock id, monitor rect, DPI scale)`. An
/// auto-hidden dock counts: its corners work while it is away. The taskbar's state is read now, not from `hide_in_force`, which
/// follows the layout only.
pub(super) fn corner_monitors(cx: &App) -> Vec<(u32, Rect, f32)> {
    let Some(host) = cx.try_global::<Host>() else { return Vec::new() };
    let hidden = crate::shell::taskbar_hide::in_force(cx) || crate::shell::live::holds_edges();
    host.docks
        .iter()
        .filter(|d| rf_win::dock::corners::wanted(hidden, d.fullscreen))
        .map(|d| {
            let mon = host.area_of(d).map_or(d.monitor, |(m, _)| m);
            (d.id.0, mon.rect, mon.scale())
        })
        .collect()
}

/// The room between the islands of every dock that is on show, for the windows that take a right click there (see
/// `rf_win::dock::gaps`). None for a dock that is hidden by a full-screen program or by auto-hide, or whose islands are sliding. A
/// side island's glass is taken as it is DRAWN NOW ([`current_glass_rect_on`]): the gap beside a tall side island of a thin dock is as
/// low as that island, and does not lie on the maximized window above it. The strip between the dock and the edge it stands at comes
/// last (`gaps::under`): the edge of the area the islands were placed in, which is the taskbar's top while Windows' taskbar is there.
pub(super) fn gaps(cx: &App) -> Vec<rf_win::dock::gaps::Gap> {
    let Some(host) = cx.try_global::<Host>() else { return Vec::new() };
    let edge = host.prefs.position;
    let mut out = Vec::new();
    for d in host.docks.iter().filter(|d| !d.fullscreen && !d.tucked && !d.sliding) {
        let Some(geo) = d.geo else { continue };
        let glass: Vec<Rect> = d
            .placed
            .iter()
            .map(|p| {
                let rest = geo.glass(p.kind);
                if p.kind == Kind::Middle { rest } else { layout::edge_axes(lowered_rect(layout::edge_axes(rest, edge), d.side_drop), edge) }
            })
            .collect();
        let hwnds: Vec<isize> = d.placed.iter().map(|p| p.hwnd).collect();
        let behind = rf_win::dock::band_backdrop::lowest_island(&hwnds);
        let mut rects = rf_win::dock::gaps::between(&glass, edge);
        rects.extend(host.area_of(d).and_then(|(_, area)| rf_win::dock::gaps::under(&glass, area, edge)));
        out.extend(rects.into_iter().enumerate().map(|(slot, rect)| rf_win::dock::gaps::Gap { mon: d.id.0, slot, rect, behind }));
    }
    out
}

/// Auto-hide: brings `mon`'s dock up now, for a panel that is about to open above it.
pub(super) fn bring_up(mon: MonId, cx: &mut App) {
    let Some(dock) = host_mut(cx).and_then(|h| h.dock_mut(mon)) else { return };
    if !dock.tucked {
        return;
    }
    dock.tucked = false;
    dock.inside_at = Some(Instant::now());
    apply_visibility(mon, cx);
}

/// Puts the (re)read system facts where the views and the glass can see them. `scale` is the home monitor's.
fn publish_env(scale: f32, cx: &mut App) {
    let size = cx.try_global::<Host>().map_or(1.0, |h| h.area().map_or_else(|| h.prefs.size.factor(), |(m, _)| fitted_factor(h.prefs.size, &m, h.prefs.position)));
    let env = Env::read_sized(scale, size);
    let changed = cx.try_global::<Env>().is_none_or(|old| *old != env);
    cx.set_global(env);
    if let Some(host) = cx.try_global::<Host>() {
        for d in &host.docks {
            // (the glass's corner radius is in device px: it follows the monitor's scale AND the island's size)
            let unit = if d.id.is_home() { env.unit() } else { host.scale_size_of(d).map_or(env.unit(), |(s, z)| rf_win::dock::size::unit(s, z)) };
            let side_unit = host.scale_side_size_of(d).map_or(unit, |(s, z)| rf_win::dock::size::unit(s, z));
            for p in &d.placed {
                let u = if p.kind == Kind::Middle { unit } else { side_unit };
                p.glass.borrow_mut().sync(env.dark, u, backdrop::now_ms());
            }
        }
    }
    if changed {
        cx.refresh_windows();
        super::band_backdrop::refresh(cx);
    }
}

/// Reserved screen band thickness (device px): at least tall enough for the middle island's band, and also tall enough for independently
/// enlarged side islands so maximized windows never overlap them.
pub fn band_thickness_for(unit: f32, side_unit: f32, vertical: bool, thin: bool) -> i32 {
    super::size_pref::band_thickness_for(unit, side_unit, vertical, thin)
}

/// The band the home dock reserves is a desktop toolbar on the primary monitor (or, with Explorer's taskbar hidden by us, the primary
/// monitor's work area), and the bands of the docks on the other monitors follow it (`apply_secondary_bands`).
pub(super) fn apply_reserve(cx: &mut App) {
    apply_home_reserve(cx);
    apply_secondary_bands(cx);
}

/// Tells the host that holds Explorer's taskbar hidden the band each secondary dock needs: while the hide is in force the work area of
/// such a monitor is the monitor less its dock's band, restored like the primary's on every way out (`rf_shellguard::tbwork`). Without
/// the hide a secondary dock reserves nothing: the monitor's own taskbar, if it has one, reserves its strip, and the dock stands above it
/// inside the work area (it does not register a desktop toolbar on a second monitor; see docs/design/dock.md). With one monitor, or the
/// switch off, the list is empty and nothing is sent that was not sent before (a lock and a comparison).
pub(super) fn apply_secondary_bands(cx: &mut App) {
    refresh_hide_flag(cx);
    let list: Vec<(String, i32)> = {
        let Some(host) = cx.try_global::<Host>() else { return };
        if !host.prefs.reserves() {
            Vec::new()
        } else {
            host.docks
                .iter()
                .filter_map(|d| {
                    let name = d.name.clone()?;
                    let (scale, size) = host.scale_size_of(d)?;
                    if host.prefs.menu_bar_mode() {
                        let side_size = host.scale_side_size_of(d).map_or(size, |(_, z)| z);
                        let thickness = menu_bar_height_px(scale, side_size);
                        return Some((name, thickness));
                    }
                    let unit = rf_win::dock::size::unit(scale, size);
                    let side_unit = host.scale_side_size_of(d).map_or(unit, |(s, z)| rf_win::dock::size::unit(s, z));
                    Some((name, band_thickness_for(unit, side_unit, host.prefs.position == DockEdge::Right, super::thin::band_is_thin_on(d.id, cx))))
                })
                .collect()
        }
    };
    if let Some(host) = host_mut(cx) {
        // (remembered: the work area follows the word a moment later, and the islands are placed from it)
        for d in &mut host.docks {
            if let Some(name) = &d.name {
                match list.iter().find(|(n, _)| n == name) {
                    Some((_, band)) => monitors::remember_band(&mut d.told_bands, *band),
                    None => d.told_bands.clear(),
                }
            }
        }
    }
    crate::shell::taskbar_hide::other_bands_changed(list, cx);
    // (with no shell the host keeps these monitors' work areas itself)
    crate::shell::live::layout_changed(cx);
}

/// Looks at whether our hide of Explorer's taskbar is in force (the layout of a secondary dock depends on it).
fn refresh_hide_flag(cx: &mut App) {
    // (or the host holds the work areas itself, with no shell at all: the same bands, the same placement; see shell::live)
    let force = crate::shell::taskbar_hide::in_force(cx) || crate::shell::live::holds_edges();
    if let Some(host) = host_mut(cx) {
        host.hide_in_force = force;
    }
}

fn apply_home_reserve(cx: &mut App) {
    let Some(host) = cx.try_global::<Host>() else { return };
    let Some(system) = host.system.as_ref() else { return };
    let band = if host.prefs.menu_bar_mode() {
        let (scale, side_size) = host.area().map_or((1.0, 1.0), |(m, _)| (m.scale(), fitted_side_factor(&host.prefs, &m)));
        let thickness = menu_bar_height_px(scale, side_size);
        system.reserve_on(Some(thickness), DockEdge::Top);
        Some(thickness)
    } else if host.prefs.reserves() {
        // the band is the dock's own height and margins: it follows the size (and any enlarged side islands) too
        let (unit, side_unit) = host.area().map_or((1.0, 1.0), |(m, _)| {
            (
                rf_win::dock::size::unit(m.scale(), fitted_factor(host.prefs.size, &m, host.prefs.position)),
                rf_win::dock::size::unit(m.scale(), fitted_side_factor(&host.prefs, &m)),
            )
        });
        // (the thin band while the thin dock's setting is on, whatever the windows do: see thin.rs)
        let thickness = band_thickness_for(unit, side_unit, host.prefs.position == DockEdge::Right, super::thin::band_is_thin(cx));
        system.reserve_on(Some(thickness), host.prefs.position);
        Some(thickness)
    } else {
        system.reserve_on(None, host.prefs.position);
        None
    };
    // with Explorer's taskbar hidden by us the host sets the work area itself, from this band (see shell::taskbar_hide)
    crate::shell::taskbar_hide::band_changed(band, cx);
    // (and with no shell at all: see shell::live)
    crate::shell::live::layout_changed(cx);
}

fn on_system_event(ev: SystemEvent, cx: &mut App) {
    match ev {
        SystemEvent::LayoutChanged => {
            // (just after a wake, Windows reports its displays one by one: the wake's own pass, not far off, takes them together)
            if !WAKE_PASS_DUE.load(std::sync::atomic::Ordering::Acquire) {
                layout_pass(cx);
            }
        }
        SystemEvent::ThemeChanged => {
            let scale = cx.try_global::<Env>().map_or(1.0, |e| e.scale);
            publish_env(scale, cx);
            // Re-sync fixed/system-following theme tones (e.g. Translucent/Acrylic with adaptive tone off) when OS dark mode changes.
            apply_surface_changes(false, true, cx);
        }
        SystemEvent::Fullscreen(on) => {
            if let Some(host) = host_mut(cx)
                && let Some(d) = host.dock_mut(MonId::HOME)
            {
                d.fullscreen = hidden_for_fullscreen(on, d.peek_until, Instant::now());
            }
            apply_visibility(MonId::HOME, cx);
            look_for_fullscreen(cx);
            super::easy_island::layout_changed(cx);
        }
        SystemEvent::FullscreenHint => {
            look_for_fullscreen(cx);
        }
        SystemEvent::ShellChanged(mode) => crate::shell::live::on_shell_changed(mode, cx),
        SystemEvent::TimeChanged => {
            for right in right_islands(cx) {
                right.update(cx, |v, cx| v.refresh_clock(cx));
            }
        }
        SystemEvent::Suspending => {
            log::info!("dock: OS suspend received — pausing glass & animations");
            super::easy_island::dismiss(cx);
            super::band_backdrop::refresh(cx);
        }
        SystemEvent::Resumed => {
            static RESUME_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let resume_seq = RESUME_GEN.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
            let wake_start = Instant::now();
            cx.set_global(WakeTimings { id: resume_seq, ..Default::default() });
            log::info!("dock: OS wake received — scheduling staggered recovery");
            WAKE_PASS_DUE.store(true, std::sync::atomic::Ordering::Release);
            // Stage 1: the one layout pass, when the display driver has finished waking (`Wake`).
            cx.spawn(async move |cx| {
                use rf_win::power_lifecycle::Wake;
                cx.background_executor().timer(Duration::from_millis(Wake::Layout.ms())).await;
                if RESUME_GEN.load(std::sync::atomic::Ordering::Acquire) != resume_seq || rf_win::power_lifecycle::is_suspended() {
                    return;
                }
                let _ = cx.update(|cx| {
                    let start = Instant::now();
                    WAKE_PASS_DUE.store(false, std::sync::atomic::Ordering::Release);
                    layout_pass(cx);
                    for right in right_islands(cx) {
                        right.update(cx, |v, cx| v.refresh_clock(cx));
                    }
                    let runtime = start.elapsed();
                    let since_wake = wake_start.elapsed();
                    cx.global_mut::<WakeTimings>().layout = Some((since_wake, runtime));
                    log::info!("dock: wake {resume_seq} layout completed at {} ms ({} ms on UI thread)", since_wake.as_millis(), runtime.as_millis());
                });
                // Stage 2: the glass comes back after Explorer's and the compositor's own rush.
                cx.background_executor().timer(Duration::from_millis(Wake::Glass.ms()).saturating_sub(wake_start.elapsed())).await;
                if RESUME_GEN.load(std::sync::atomic::Ordering::Acquire) != resume_seq || rf_win::power_lifecycle::is_suspended() {
                    return;
                }
                let _ = cx.update(|cx| {
                    let start = Instant::now();
                    let saver = rf_win::power_lifecycle::is_energy_saver();
                    if !saver {
                        let now_ms = cx.try_global::<Host>().map_or(0, |h| h.now_ms());
                        if let Some(host) = cx.try_global::<Host>() {
                            for p in host.docks.iter().flat_map(|d| &d.placed) {
                                p.glass.borrow_mut().force_resume_now(now_ms);
                            }
                        }
                        super::band_backdrop::refresh(cx);
                    }
                    crate::shell::cover::refresh_dock_windows(cx);
                    let (lefts, middles, rights) = cx.try_global::<Host>().map_or_else(
                        || (Vec::new(), Vec::new(), Vec::new()),
                        |h| {
                            let mut l = Vec::new();
                            let mut m = Vec::new();
                            let mut r = Vec::new();
                            for d in &h.docks {
                                if let Some(x) = &d.left { l.push(x.clone()); }
                                if let Some(x) = &d.middle { m.push(x.clone()); }
                                if let Some(x) = &d.right { r.push(x.clone()); }
                            }
                            (l, m, r)
                        },
                    );
                    for l in lefts {
                        l.update(cx, |_, cx| cx.notify());
                    }
                    for m in middles {
                        m.update(cx, |_, cx| cx.notify());
                    }
                    for r in rights {
                        r.update(cx, |_, cx| cx.notify());
                    }
                    let runtime = start.elapsed();
                    let since_wake = wake_start.elapsed();
                    cx.global_mut::<WakeTimings>().glass = Some((since_wake, runtime));
                    log::info!(
                        "dock: wake {resume_seq} glass completed at {} ms ({} ms on UI thread, saver={saver})",
                        since_wake.as_millis(),
                        runtime.as_millis()
                    );
                });
            })
            .detach();
        }
    }
}

#[derive(Default)]
pub(super) struct WakeTimings {
    pub id: u64,
    pub layout: Option<(Duration, Duration)>,
    pub glass: Option<(Duration, Duration)>,
}

impl Global for WakeTimings {}

/// Set from a wake until its layout pass has run: display changes reported meanwhile are left to that pass. (A wake that is cut
/// short by another sleep leaves it set, and the next wake's pass clears it.)
static WAKE_PASS_DUE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The docks brought in line with the monitors as they are now.
fn layout_pass(cx: &mut App) {
    refresh_hide_flag(cx);
    let scale = cx.try_global::<Host>().and_then(|h| h.area()).map_or(1.0, |(m, _)| m.scale());
    let scale_changed = cx.try_global::<Env>().is_none_or(|e| (e.scale - scale).abs() > 0.001);
    publish_env(scale, cx);
    if scale_changed {
        // the reserved band is in device px
        apply_reserve(cx);
        // and so are the icons: they were asked for at the old scale's pixels (kept on show until the new arrive)
        if let Some(middle) = cx.try_global::<Host>().and_then(|h| h.home().middle.clone()) {
            middle.update(cx, |v, cx| v.size_changed(cx));
        }
    }
    // the other monitors' docks: opened for a monitor that came, closed for one that went, placed again for one that changed
    let moved = sync_docks(cx);
    // the islands move; a panel that is open would be left where they were - the panel of a dock that moved, that is: a change of
    // another monitor does not move the island a panel on this monitor grew from
    let home_moved = host_mut(cx).is_none_or(|h| {
        let now = rf_win::dock::primary_monitor();
        std::mem::replace(&mut h.last_primary, now) != now
    });
    if panel_is_hit(active(cx), home_moved, &moved) {
        super::panel::close(rf_win::dock::panel::CloseCause::LayoutChanged, cx);
    }
    // the tray strip's room is a quarter of the new work area
    super::tray_strip::layout_changed(cx);
    request_layout(cx);
    super::easy_island::layout_changed(cx);
    // the desktop's windows follow the monitors, once they have been quiet (see shell::cover)
    crate::shell::cover::layout_changed(cx);
    // the work areas the host sets itself with no shell follow the bands and the monitors (see shell::live)
    crate::shell::live::layout_changed(cx);
}

// ---------------------------------------------------------------- the other monitors' docks

/// Brings the list of secondary docks in line with the monitors and the switch (`rf_win::dock::monitors::reconcile` decides what to do;
/// this does it). Closes first, so a monitor that went does not keep a window while the next is built.
///
/// Costs, by case: the switch off and no secondary dock: nothing (no list is read). The switch on (the default) and one monitor: one read
/// of the list for each display-change message of the system, and no timer. A second monitor: the 2 s look of the system window too.
///
/// Returns the docks whose monitor changed under them (placed again), so that a panel open on one of them is put away.
fn sync_docks(cx: &mut App) -> Vec<MonId> {
    let Some(host) = cx.try_global::<Host>() else { return Vec::new() };
    let switch = host.prefs.all_monitors;
    let have_any = host.has_secondary();
    if !switch && !have_any {
        // today's single dock: no list of monitors is read at all
        rf_win::dock::system::watch_all_monitors(false);
        return Vec::new();
    }
    let displays = if switch { monitors::displays() } else { Vec::new() };
    // (the 2 s look at the other monitors runs only while there is one to look at; a monitor that is plugged in is the system's message)
    rf_win::dock::system::watch_all_monitors(monitors::watch_ticks(switch, have_any, &displays));
    let current: Vec<(String, MonitorInfo)> = host.docks.iter().filter_map(|d| d.name.clone().map(|n| (n, d.monitor))).collect();
    let changes = monitors::reconcile(&current, &displays, switch);
    if changes.is_empty() {
        return Vec::new();
    }
    let mut moved = Vec::new();
    for change in changes {
        match change {
            Change::Close(name) => close_dock(&name, cx),
            Change::Refresh(name) => {
                let Some(d) = displays.iter().find(|d| d.name == name) else { continue };
                let mut dpi_changed = false;
                let mut middle = None;
                let mut id = None;
                if let Some(dock) = host_mut(cx).and_then(|h| h.docks.iter_mut().find(|k| k.name.as_deref() == Some(&name))) {
                    dpi_changed = dock.monitor.dpi != d.info.dpi;
                    dock.monitor = d.info;
                    middle = dock.middle.clone();
                    id = Some(dock.id);
                }
                if let Some(id) = id {
                    moved.push(id);
                    // (the glass's corner radius is in device px: it follows the monitor's new scale at once, not at the next theme event)
                    resync_glass_of(id, cx);
                }
                if dpi_changed && let Some(middle) = middle {
                    middle.update(cx, |v, cx| v.size_changed(cx));
                }
            }
            Change::Open(name) => {
                if let Some(d) = displays.iter().find(|d| d.name == name) {
                    open_dock(d, cx);
                }
            }
        }
    }
    sync_secondary_watch(cx);
    sync_autohide(cx);
    super::thin::docks_changed(cx);
    // the bands of the docks on the other monitors: one more, one fewer, or another scale
    apply_secondary_bands(cx);
    // the middle islands show the apps their monitor's rule asks for: the set of docks changed
    refresh_apps(cx);
    super::corners::refresh(cx);
    super::gaps::refresh(cx);
    super::band_backdrop::refresh(cx);
    super::widgets::refresh(cx);
    moved
}

/// Tells the glass of each island of one dock the dock unit it has now (the monitor's scale times the dock's size) and the tone.
fn resync_glass_of(id: MonId, cx: &mut App) {
    let dark = cx.try_global::<Env>().is_some_and(|e| e.dark);
    let Some(host) = cx.try_global::<Host>() else { return };
    let Some(dock) = host.dock(id) else { return };
    let Some((scale, size)) = host.scale_size_of(dock) else { return };
    let unit = rf_win::dock::size::unit(scale, size);
    let side_unit = host.scale_side_size_of(dock).map_or(unit, |(s, z)| rf_win::dock::size::unit(s, z));
    for p in &dock.placed {
        let u = if p.kind == Kind::Middle { unit } else { side_unit };
        p.glass.borrow_mut().sync(dark, u, backdrop::now_ms());
    }
}

/// Whether a layout change puts away the panel that is open on `panel_on`: the home dock's panel when the primary monitor changed, any
/// other dock's when that dock's monitor did. (A change of one monitor does not move the islands of another.)
fn panel_is_hit(panel_on: MonId, home_moved: bool, moved: &[MonId]) -> bool {
    if panel_on.is_home() { home_moved } else { moved.contains(&panel_on) }
}

/// Opens the dock of a secondary monitor: its three windows, placed from the first layout, with the glass started.
fn open_dock(d: &monitors::Display, cx: &mut App) {
    let Some(host) = cx.try_global::<Host>() else { return };
    let id = MonId(host.next_id);
    let lines = rf_win::dock::clock::system_lines(super::right::clock_seconds_on(cx));
    let widths = Widths { left: plan::left_width_secondary(Search::Field), middle: plan::middle_width_at_rest(2, 0), right: plan::right_width_secondary(plan::clock_width(&lines), true) };
    let top_has_max = rf_win::dock::zoomwatch::maximized_on(d.info.handle);
    let top_compact = split_compact_target(host.prefs.top_pill.idle_style, top_has_max);
    let mut dock = Dock {
        id,
        name: Some(d.name.clone()),
        monitor: d.info,
        placed: Vec::new(),
        left: None,
        middle: None,
        right: None,
        widths,
        geo: None,
        content: Content { primary: false, search: Search::Field, bell: true },
        fullscreen: rf_win::dock::fullscreen::on_monitor(d.info.rect),
        peek_until: None,
        tucked: false,
        slide_gen: 0,
        sliding: false,
        slide_p: 0.0,
        inside_at: None,
        region: None,
        side_drop: 0,
        told_bands: Vec::new(),
        edge_open: false,
        edge_hover_since: None,
        edge_leave_since: None,
        edge_opened_at: None,
        edge_spring: super::split_motion::SpringTrack::settled(0.0),
        top_pill_open: false,
        top_hover_since: None,
        top_leave_since: None,
        top_spring: super::split_motion::SpringTrack::settled(0.0),
        top_has_max,
        right_region: None,
        compact_spring: super::split_motion::SpringTrack::settled(top_compact),
        top_last_max_check_ms: backdrop::now_ms(),
    };
    dock.content = host.content_of(&dock);
    // (the islands are as wide as their content says: the search as a button on a narrow monitor, no bell when it has gone)
    dock.widths.left = plan::left_width_secondary(dock.content.search);
    dock.widths.right = plan::right_width_secondary(plan::clock_width(&lines), dock.content.bell);
    let prefs = host.prefs.clone();
    let adaptive = cx.try_global::<Settings>().is_none_or(|s| s.dock_adaptive_tone);
    let Some(geo) = host.compute_geo(&dock) else { return };
    let scale = d.info.scale();
    dock.geo = Some(geo);
    // (all three or none: a dock that got only some of its islands would stay that way)
    if !make_islands(&mut dock, &geo, scale, &lines, "", false, cx) || dock.placed.len() < 3 {
        log::error!("dock: the islands could not be opened on {}", d.name);
        close_windows(&mut dock, cx);
        reopen_later(cx);
        return;
    }
    REOPEN_TRIES.store(0, std::sync::atomic::Ordering::Relaxed);
    log::info!("dock: a dock on {} ({}x{} at {} %)", d.name, d.info.rect.width(), d.info.rect.height(), d.info.dpi * 100 / 96);
    configure_dock_glass(&dock, &prefs, adaptive);
    let setup = setup_jobs(&dock, &geo);
    if let Some(h) = host_mut(cx) {
        h.next_id += 1;
        h.docks.push(dock);
    }
    let dark = cx.try_global::<Env>().is_some_and(|e| e.dark);
    on_message_loop(cx, move || start_windows(setup, dark));
    cx.refresh_windows();
}

/// The new tries made since a dock last opened (see `monitors::reopen_delay_ms`).
static REOPEN_TRIES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A dock could not be opened (the graphics device is away while a display driver is updated): the docks are brought in line with the
/// monitors again a little later, a few times.
fn reopen_later(cx: &mut App) {
    let attempt = REOPEN_TRIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let Some(ms) = monitors::reopen_delay_ms(attempt) else {
        log::error!("dock: giving up on the dock that could not be opened, until the monitors change");
        return;
    };
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(ms)).await;
        cx.update(|cx| {
            sync_docks(cx);
        });
    })
    .detach();
}

/// Closes the dock of a monitor that went (or that became the primary one, or whose switch went off): the dock leaves the list FIRST, then
/// its glass is taken off and its windows are closed, so nothing that runs in between finds a half-closed dock.
fn close_dock(name: &str, cx: &mut App) {
    let Some(host) = host_mut(cx) else { return };
    let Some(ix) = host.docks.iter().position(|d| d.name.as_deref() == Some(name)) else { return };
    if ix == 0 {
        return;
    }
    // a panel that stands above it goes with it - first, while the dock is still there for the panel to put its glass back on; a panel
    // on another monitor's dock is not this dock's business
    let id = host.docks[ix].id;
    if host.active == id {
        super::panel::close(rf_win::dock::panel::CloseCause::LayoutChanged, cx);
    }
    let Some(host) = host_mut(cx) else { return };
    let Some(ix) = host.docks.iter().position(|d| d.id == id) else { return };
    let mut dock = host.docks.remove(ix);
    if host.active == dock.id {
        host.active = MonId::HOME;
    }
    log::info!("dock: the dock on {name} is closed");
    close_windows(&mut dock, cx);
}

fn close_windows(dock: &mut Dock, cx: &mut App) {
    for p in dock.placed.drain(..) {
        p.glass.borrow_mut().release();
        let _ = p.handle.update(cx, |_, window, _| window.remove_window());
    }
}

/// The first styling, placing, region and glass of a dock's windows (the windows exist but are still being set up): one entry for each,
/// and the glass to start.
struct Setup {
    job: Job,
    glass: Rc<RefCell<IslandGlass>>,
    unit: f32,
}

fn configure_dock_glass(dock: &Dock, prefs: &Prefs, adaptive: bool) {
    let menu_bar = prefs.menu_bar_mode();
    let bar_fx = prefs.bar_glass_effects();
    let dock_tone = prefs.dock_theme_tone(adaptive);
    let bar_tone = if menu_bar { prefs.bar_theme_tone(adaptive) } else { dock_tone };
    let right_plain = prefs.right_is_plain();
    let dock_plain = prefs.dock_is_plain();
    let now = backdrop::now_ms();
    for p in &dock.placed {
        let mut g = p.glass.borrow_mut();
        if p.kind == Kind::Right {
            g.set_square(menu_bar);
            g.set_fx_override(bar_fx);
            g.set_theme_tone(bar_tone, now);
            g.set_plain(right_plain);
        } else {
            g.set_fx_override(None);
            g.set_theme_tone(dock_tone, now);
            g.set_plain(dock_plain);
        }
    }
}

fn setup_jobs(dock: &Dock, geo: &Geo) -> Vec<Setup> {
    let is_bar = geo.islands.right.width() >= geo.area_width - 2 && geo.islands.right.top == 0;
    dock.placed
        .iter()
        .map(|p| {
            let pl = geo.placement(p.kind);
            let unit = if p.kind == Kind::Middle { geo.unit } else { geo.side_unit };
            if p.kind == Kind::Right {
                p.glass.borrow_mut().set_square(is_bar);
            }
            p.glass.borrow_mut().set_shape(pl.glass_in_window());
            let parts = if p.kind == Kind::Right && is_bar {
                square_parts(&pl)
            } else {
                rest_parts(&pl, unit)
            };
            Setup { job: Job { hwnd: p.hwnd, window: pl.window, parts: Some(parts) }, glass: p.glass.clone(), unit }
        })
        .collect()
}

/// Styles, places and gives a region to the windows, then starts their glass. Called from the message loop.
fn start_windows(setup: Vec<Setup>, dark: bool) {
    for s in &setup {
        if let Err(e) = island::make_island(s.job.hwnd) {
            log::warn!("dock: island style: {e:#}");
        }
        island::place(s.job.hwnd, s.job.window);
        if let Some(parts) = &s.job.parts {
            hit::set_region(s.job.hwnd, parts);
        }
    }
    for s in &setup {
        s.glass.borrow_mut().start(s.job.hwnd, dark, s.unit, 0);
    }
}

/// Opens the three windows of a dock. The home dock gets the weather source; a secondary one has no weather. False when no island could
/// be opened.
fn make_islands(dock: &mut Dock, geo: &Geo, scale: f32, lines: &rf_win::dock::clock::ClockLines, city: &str, locate: bool, cx: &mut App) -> bool {
    let mon = dock.id;
    let content = dock.content;
    let display = cx.primary_display().map(|d| d.id());
    let (left_glass, middle_glass, right_glass) = (Rc::new(RefCell::new(IslandGlass::new())), Rc::new(RefCell::new(IslandGlass::new())), Rc::new(RefCell::new(IslandGlass::new())));
    let (city, lg) = (city.to_string(), left_glass.clone());
    let left = open_island(geo.placements.left.window, scale, display, mon, Kind::Left, true, move |_, cx| LeftIsland::new(lg, mon, &city, locate, content, cx), cx);
    let mg = middle_glass.clone();
    let middle = open_island(geo.placements.middle.window, scale, display, mon, Kind::Middle, false, move |_, cx| MiddleIsland::new(mg, mon, cx), cx);
    let (rg, right_lines) = (right_glass.clone(), lines.clone());
    let right = open_island(geo.placements.right.window, scale, display, mon, Kind::Right, true, move |_, cx| RightIsland::new(rg, mon, right_lines, content, cx), cx);
    if let Some((handle, hwnd, entity)) = left {
        dock.placed.push(Placed { kind: Kind::Left, handle, hwnd, glass: left_glass });
        dock.left = Some(entity);
    }
    if let Some((handle, hwnd, entity)) = middle {
        dock.placed.push(Placed { kind: Kind::Middle, handle, hwnd, glass: middle_glass });
        dock.middle = Some(entity);
    }
    if let Some((handle, hwnd, entity)) = right {
        dock.placed.push(Placed { kind: Kind::Right, handle, hwnd, glass: right_glass });
        dock.right = Some(entity);
    }
    !dock.placed.is_empty()
}

/// The middle islands show the apps their monitor's rule asks for: look at the windows again (after the rule, or the set of docks,
/// changed).
fn refresh_apps(cx: &mut App) {
    for (_, middle) in middle_islands(cx) {
        middle.update(cx, |v, cx| v.refresh(cx));
    }
}

/// A full-screen program on a secondary monitor hides that monitor's dock only. The home dock's is the system watcher's; this looks at the
/// others, twice a second, only while there is a secondary dock.
fn sync_secondary_watch(cx: &mut App) {
    let Some(host) = cx.try_global::<Host>() else { return };
    let want = host.has_secondary();
    if want == host.secondary_watch.is_some() {
        return;
    }
    if !want {
        if let Some(h) = host_mut(cx) {
            h.secondary_watch = None;
        }
        return;
    }
    let task = cx.spawn(async move |cx| {
        loop {
            let wait = rf_win::power_lifecycle::tier_duration(
                SECONDARY_FULLSCREEN_EVERY,
                Duration::from_millis(1_200),
                Duration::from_millis(2_000),
            );
            cx.background_executor().timer(wait).await;
            if rf_win::power_lifecycle::is_suspended() {
                rf_win::power_lifecycle::resumed().await;
                continue;
            }
            let alive = cx.update(look_for_fullscreen);
            if !alive {
                break;
            }
        }
    });
    if let Some(h) = host_mut(cx) {
        h.secondary_watch = Some(task);
    }
}

/// How long a dock that was brought up over a full-screen program stays up whatever is in front: within this time the Start panel
/// has taken the keyboard, and from then on the window in front is ours and no full-screen program's.
const PEEK_FOR: Duration = Duration::from_millis(1500);

/// Whether a dock is hidden for a full-screen program: when one is in front (`told`), unless the dock was just brought up over it
/// for the Start panel (`peek_until` still ahead of `now`).
/// Auto-hide: how long the pointer may be away from the dock before it goes down, unless the setting says otherwise
/// (`Settings::dock_autohide_delay`).
const AUTOHIDE_AFTER: Duration = Duration::from_millis(900);
/// Auto-hide / split-mode hover polling cadence:
/// - `14 ms` (~70 Hz) only when the cursor is near an edge trigger or an island is open.
/// - `60 ms` (~16 Hz) when idle on desktop, cutting idle UI-thread wakeups by ~80%.
const AUTOHIDE_EVERY: Duration = Duration::from_millis(80);
const SPLIT_HOVER_EVERY: Duration = Duration::from_millis(14);
const SPLIT_HOVER_IDLE: Duration = Duration::from_millis(120);

/// Auto-hide (Settings > Dock, issue 112): the watch runs only while the setting is on. Turned on, the docks stay up until the pointer
/// has been away from them for [`AUTOHIDE_AFTER`]; turned off, every dock comes back up.
fn sync_autohide(cx: &mut App) {
    let Some(host) = cx.try_global::<Host>() else { return };
    let split = host.prefs.split_mode();
    let want = host.prefs.autohide || split;
    if want == host.autohide_watch.is_some() {
        return;
    }
    if !want {
        let tucked: Vec<MonId> = host.docks.iter().filter(|d| d.tucked).map(|d| d.id).collect();
        if let Some(h) = host_mut(cx) {
            h.autohide_watch = None;
            for d in &mut h.docks {
                d.tucked = false;
                d.inside_at = None;
            }
        }
        for id in tucked {
            apply_visibility(id, cx);
        }
        return;
    }
    let now = Instant::now();
    if let Some(h) = host_mut(cx) {
        for d in &mut h.docks {
            d.inside_at = Some(now);
        }
    }
    let task = cx.spawn(async move |cx| {
        let mut wait = if split { SPLIT_HOVER_IDLE } else { AUTOHIDE_EVERY };
        loop {
            cx.background_executor().timer(wait).await;
            if rf_win::power_lifecycle::is_suspended() {
                rf_win::power_lifecycle::resumed().await;
                wait = Duration::from_millis(1_000);
                continue;
            }
            let Some(next) = cx.update(autohide_step) else {
                break;
            };
            wait = next;
        }
    });
    if let Some(h) = host_mut(cx) {
        h.autohide_watch = Some(task);
    }
}

/// What auto-hide does with one dock: `Some(true)` puts it away, `Some(false)` brings it up, `None` leaves it as it is. `at_edge`: the
/// pointer touches its monitor's bottom edge; `near`: the pointer is over the dock's band; `kept`: a panel, the app menu or a preview of
/// this dock is open; `covered`: a window lies where the dock stands (always true unless the dock hides only for windows,
/// `Settings::dock_autohide_windows`: then it stays up while nothing covers it and comes back when the last window there goes);
/// `away_since`: since when the pointer has been away from it.
fn autohide_decision(tucked: bool, at_edge: bool, near: bool, kept: bool, covered: bool, away_since: Instant, now: Instant, after: Duration) -> Option<bool> {
    if tucked {
        return (at_edge || kept || !covered).then_some(false);
    }
    if near || kept || !covered {
        return None;
    }
    (now.duration_since(away_since) >= after).then_some(true)
}

/// How long auto-hide's slide takes (`Settings::dock_autohide_slide`), and how often its windows move.
const SLIDE_FOR: Duration = Duration::from_millis(180);
const SLIDE_FRAME: Duration = Duration::from_millis(15);

/// Each island window of `dock` with the rectangle it stands at when it is up (device px, from the last layout).
fn island_windows(dock: &Dock) -> Vec<(isize, Rect)> {
    let Some(geo) = dock.geo else { return Vec::new() };
    dock.placed.iter().map(|p| (p.hwnd, geo.placement(p.kind).window)).collect()
}

/// How far a slide has moved the islands at `p` (0 up, 1 away), device px: at 1 all of them are past the screen's edge. Along y for
/// a dock at the bottom, along x for one at the right.
fn slide_offset(edge: DockEdge, screen: Rect, wins: &[(isize, Rect)], p: f32) -> (i32, i32) {
    let far = wins
        .iter()
        .map(|(_, r)| if edge == DockEdge::Right { screen.right - r.left } else { screen.bottom - r.top })
        .max()
        .unwrap_or(0)
        .max(0);
    let d = (far as f32 * p.clamp(0.0, 1.0)).round() as i32;
    if edge == DockEdge::Right { (d, 0) } else { (0, d) }
}

/// Where a slide is after `t` of its time (0..=1), 0 being up: going down it starts slowly and leaves fast; coming up it arrives
/// slowly.
fn slide_progress(down: bool, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if down {
        t * t
    } else {
        let u = 1.0 - t;
        u * u
    }
}

/// The time (0..=1) at which a slide is at `p` ([`slide_progress`] turned round).
fn slide_time_at(down: bool, p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    if down { p.sqrt() } else { 1.0 - p.sqrt() }
}

/// Auto-hide puts `mon`'s dock away or brings it up by sliding its islands over the screen's edge (Pa.One1 on Discord, 2026-12-05:
/// a fast slide instead of the islands vanishing). Only with `Settings::dock_autohide_slide`, and only while no full-screen program
/// hides the dock anyway; otherwise, and when there is no layout yet, the islands go at once as before. `tucked` is already set.
/// The windows are moved from the message loop, frame by frame; a later slide, or any show or hide at once ([`apply_visibility`]),
/// stops this one.
fn slide_tuck(mon: MonId, cx: &mut App) {
    let on = cx.try_global::<Settings>().is_some_and(|s| s.dock_autohide_slide);
    let active = cx.try_global::<Host>().map(|h| h.active_dock().id);
    let Some(host) = host_mut(cx) else { return };
    let edge = host.prefs.position;
    let screen = host.dock(mon).map(|d| host.area_of(d).map_or(d.monitor.rect, |(m, _)| m.rect));
    let Some(dock) = host.dock_mut(mon) else { return };
    let wins = island_windows(dock);
    let (Some(screen), true, false, false) = (screen, on, wins.is_empty(), dock.fullscreen) else {
        apply_visibility(mon, cx);
        return;
    };
    let down = dock.tucked;
    // (a slide the other way under way: this one takes over where it is, at the time that gives that place)
    let from = if dock.sliding { dock.slide_p } else if down { 0.0 } else { 1.0 };
    let began = Instant::now() - SLIDE_FOR.mul_f32(slide_time_at(down, from));
    dock.slide_gen = dock.slide_gen.wrapping_add(1);
    dock.sliding = true;
    let this_slide = dock.slide_gen;
    if !down {
        // (up: the windows wait past the edge, or where the slide down left them, and are shown there, then come in)
        let (dx, dy) = slide_offset(edge, screen, &wins, from);
        on_message_loop(cx, move || {
            for (h, r) in wins {
                island::place(h, Rect::new(r.left + dx, r.top + dy, r.right + dx, r.bottom + dy));
                island::set_visible(h, true);
            }
        });
    } else if active == Some(mon) {
        // a panel above a sliding island would float on its own
        super::panel::close(rf_win::dock::panel::CloseCause::FullScreen, cx);
    }
    // (the islands leave their places: the gaps between them go until the slide is over)
    super::gaps::refresh(cx);
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(SLIDE_FRAME).await;
            let t = began.elapsed().as_secs_f32() / SLIDE_FOR.as_secs_f32();
            let going = cx.update(|cx| {
                let Some(dock) = host_mut(cx).and_then(|h| h.dock_mut(mon)) else { return false };
                if dock.slide_gen != this_slide {
                    return false;
                }
                // (the places are read again each frame: a new layout during the slide is followed)
                let wins = island_windows(dock);
                let done = t >= 1.0;
                if done {
                    dock.sliding = false;
                }
                dock.slide_p = slide_progress(down, t);
                let (dx, dy) = slide_offset(edge, screen, &wins, dock.slide_p);
                on_message_loop(cx, move || {
                    for (h, r) in wins {
                        if done && down {
                            // away: hidden, and put back at its place for whatever shows it next
                            island::set_visible(h, false);
                            island::place(h, r);
                        } else {
                            island::place(h, Rect::new(r.left + dx, r.top + dy, r.right + dx, r.bottom + dy));
                        }
                    }
                });
                if done {
                    super::corners::refresh(cx);
                    super::gaps::refresh(cx);
                }
                !done
            });
            if !going {
                break;
            }
        }
    })
    .detach();
}

/// The pointer's place on the screen in device px.
fn cursor_px() -> Option<(i32, i32)> {
    let mut p = windows::Win32::Foundation::POINT::default();
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) }.ok()?;
    Some((p.x, p.y))
}

/// One look at the pointer for auto-hide (see [`autohide_decision`]). `None` when the watch is to stop; otherwise the next poll wait.
fn autohide_step(cx: &mut App) -> Option<Duration> {
    let host = cx.try_global::<Host>()?;
    if host.prefs.split_mode() {
        return split_hover_step(cx);
    }
    if !host.prefs.autohide {
        return None;
    }
    let Some((x, y)) = cursor_px() else { return Some(AUTOHIDE_EVERY) };
    let active = host.active_dock().id;
    let busy = super::panel::is_open(cx) || super::app_menu::is_open(cx) || super::island_menu::is_open(cx);
    let for_windows = cx.try_global::<Settings>().is_some_and(|s| s.dock_autohide_windows);
    let after = cx.try_global::<Settings>().map_or(AUTOHIDE_AFTER, |s| Duration::from_millis(u64::from(s.dock_autohide_delay) * 100));
    let looks: Vec<(MonId, rf_win::dock::layout::Rect, i32, bool)> = host
        .docks
        .iter()
        .map(|d| {
            let unit = host.scale_size_of(d).map_or(1.0, |(s, z)| rf_win::dock::size::unit(s, z));
            let side_unit = host.scale_side_size_of(d).map_or(unit, |(s, z)| rf_win::dock::size::unit(s, z));
            let rect = host.area_of(d).map_or(d.monitor.rect, |(m, _)| m.rect);
            // (where the islands stand when they are up: a window there covers the dock)
            let covered = !for_windows || d.geo.as_ref().is_none_or(|g| rf_win::dock::covered::window_over(&[g.islands.left, g.islands.middle, g.islands.right]));
            (d.id, rect, band_thickness_for(unit, side_unit, host.prefs.position == DockEdge::Right, false), covered)
        })
        .collect();
    let now = Instant::now();
    let mut changed = Vec::new();
    let Some(h) = host_mut(cx) else { return None };
    for (id, r, band, covered) in looks {
        let Some(d) = h.docks.iter_mut().find(|d| d.id == id) else { continue };
        let edge = h.prefs.position;
        let r = layout::edge_axes(r, edge);
        let (x, y) = if edge == DockEdge::Right { (y, x) } else { (x, y) };
        let in_x = x >= r.left && x < r.right;
        let (at_edge, near, kept) = (in_x && y >= r.bottom - 2, in_x && y >= r.bottom - band - 16, busy && id == active);
        if !d.tucked && (near || kept) {
            d.inside_at = Some(now);
        }
        match autohide_decision(d.tucked, at_edge, near, kept, covered, *d.inside_at.get_or_insert(now), now, after) {
            Some(down) => {
                d.tucked = down;
                d.inside_at = Some(now);
                changed.push(id);
            }
            None => {}
        }
    }
    for id in changed {
        slide_tuck(id, cx);
    }
    Some(rf_win::power_lifecycle::tier_duration(
        AUTOHIDE_EVERY,
        Duration::from_millis(140),
        Duration::from_millis(220),
    ))
}

/// Pure hit-zone check for the Apps Edge Panel.
/// When `edge_open` is true, unions the stable target panel rect (extended flush to the physical monitor edge)
/// with the trigger handle rect so resting the cursor on the handle never triggers expand/collapse shivering.
fn edge_panel_hot(
    cx_px: i32,
    cy_px: i32,
    mon_rect: Rect,
    handle_g: Rect,
    panel_g: Rect,
    side_left: bool,
    edge_open: bool,
    extreme_edge_px: Option<f32>,
) -> bool {
    let on_handle = if let Some(px_val) = extreme_edge_px.filter(|_| !edge_open) {
        let thick = if px_val.clamp(0.1, 2.0) > 1.0 { 1 } else { 0 };
        let on_x = if side_left {
            cx_px <= mon_rect.left + thick
        } else {
            cx_px >= mon_rect.right - 1 - thick
        };
        on_x && cy_px >= mon_rect.top + 48 && cy_px <= mon_rect.bottom - 48
    } else {
        let h_pad = 6;
        let on_handle_x = if side_left {
            cx_px >= mon_rect.left && cx_px <= handle_g.right + h_pad
        } else {
            cx_px >= handle_g.left - h_pad && cx_px <= mon_rect.right
        };
        on_handle_x && cy_px >= handle_g.top - h_pad && cy_px < handle_g.bottom + h_pad
    };
    if !edge_open {
        return on_handle;
    }
    let p_pad = 16;
    let on_panel_x = if side_left {
        cx_px >= mon_rect.left && cx_px < panel_g.right + p_pad
    } else {
        cx_px >= panel_g.left - p_pad && cx_px <= mon_rect.right
    };
    let on_panel = on_panel_x && cy_px >= panel_g.top - p_pad && cy_px < panel_g.bottom + p_pad;
    on_handle || on_panel
}

/// Hover-to-open / auto-collapse step for `DockLayoutMode::EdgeAndTopPill` (Edge Panel handle + Top-Center Pill).
fn split_hover_step(cx: &mut App) -> Option<Duration> {
    let host = cx.try_global::<Host>()?;
    if !host.prefs.split_mode() {
        return None;
    }
    let idle_split_wait = rf_win::power_lifecycle::tier_duration(
        SPLIT_HOVER_IDLE,
        Duration::from_millis(240),
        Duration::from_millis(360),
    );
    let Some((cx_px, cy_px)) = cursor_px() else { return Some(idle_split_wait) };
    let active = host.active_dock().id;
    let edge_busy = super::app_menu::is_open(cx) || super::hover_preview::is_shown(cx) || super::island_menu::is_open_on(Kind::Middle, cx);
    let top_busy = super::panel::is_open(cx)
        || super::sysmon_panel::is_shown(cx)
        || super::island_menu::is_open_on(Kind::Right, cx)
        || super::island_menu::is_open_on(Kind::Left, cx);
    let ep = host.prefs.edge_panel;
    let tp = host.prefs.top_pill;
    let open_delay = Duration::from_millis(u64::from(ep.hover_open_ms));
    let close_delay = Duration::from_millis(u64::from(ep.hover_close_ms));
    let top_open_delay = Duration::from_millis(55);
    let top_close_delay = Duration::from_millis(320);
    let side_left = ep.side == crate::settings::EdgePanelSide::Left;
    let now_ms = backdrop::now_ms();

    let snapshots: Vec<(MonId, isize, Rect, Option<Geo>)> = host.docks.iter().map(|d| (d.id, d.monitor.handle, d.monitor.rect, d.geo)).collect();
    let now = Instant::now();
    let mut edge_vis: Vec<(MonId, bool)> = Vec::new();
    let mut top_vis: Vec<(MonId, bool)> = Vec::new();
    let mut compact_vis: Vec<(MonId, f32)> = Vec::new();

    let Some(h) = host_mut(cx) else { return None };
    let menu_bar = h.prefs.menu_bar_mode();
    let edge_hold_min = Duration::from_millis(u64::from(h.prefs.motion.expand_ms).saturating_add(150));
    let mut needs_fast_poll = false;
    for (id, mon_handle, mon_rect, geo) in snapshots {
        let Some(d) = h.docks.iter_mut().find(|d| d.id == id) else { continue };
        let Some(geo) = geo else { continue };
        let is_active = id == active;
        if d.edge_open || d.edge_spring.value > 0.0 || (!menu_bar && (d.top_pill_open || d.top_spring.value > 0.0)) {
            needs_fast_poll = true;
        }

        if !menu_bar && !d.top_pill_open && d.top_spring.value <= 0.001 {
            let max_every = if rf_win::power_lifecycle::system_on_ac() { 500 } else { 1_200 };
            if tp.idle_style == crate::settings::TopPillIdleStyle::Adaptive
                && now_ms.saturating_sub(d.top_last_max_check_ms) >= max_every
            {
                d.top_last_max_check_ms = now_ms;
                let has_max = rf_win::dock::zoomwatch::maximized_on(mon_handle);
                if has_max != d.top_has_max {
                    d.top_has_max = has_max;
                    let wanted = split_compact_target(tp.idle_style, has_max);
                    if (d.compact_spring.to - wanted).abs() > 0.01 {
                        compact_vis.push((id, wanted));
                    }
                }
            } else if tp.idle_style != crate::settings::TopPillIdleStyle::Adaptive {
                let wanted = split_compact_target(tp.idle_style, d.top_has_max);
                if (d.compact_spring.to - wanted).abs() > 0.01 {
                    compact_vis.push((id, wanted));
                }
            }
        }

        // 1. Edge Panel (Kind::Middle): when open, union the stable expanded panel (extended to the physical monitor edge)
        // with the Edge Handle so keeping the cursor on the handle NEVER causes expand/collapse shivering.
        let handle_g = layout::edge_handle_rect(mon_rect, side_left, ep.handle_width, ep.handle_height, ep.handle_offset_y, geo.scale);
        let full_panel_g = layout::edge_panel_rect(mon_rect, side_left, d.widths.middle, ep.handle_offset_y, geo.unit);
        let edge_hot = edge_panel_hot(cx_px, cy_px, mon_rect, handle_g, full_panel_g, side_left, d.edge_open, (!ep.handle_visible).then_some(ep.extreme_edge_px));
        let near_edge_zone = if side_left {
            cx_px >= mon_rect.left && cx_px <= handle_g.right + 72
        } else {
            cx_px >= handle_g.left - 72 && cx_px <= mon_rect.right
        } && cy_px >= handle_g.top - 72
            && cy_px <= handle_g.bottom + 72;
        if near_edge_zone {
            needs_fast_poll = true;
        }
        let edge_kept = edge_busy && is_active;
        let in_open_grace = d.edge_opened_at.is_some_and(|t| now.duration_since(t) < edge_hold_min);
        if !d.edge_open {
            if edge_hot || edge_kept {
                let since = *d.edge_hover_since.get_or_insert(now);
                if edge_kept || now.duration_since(since) >= open_delay {
                    d.edge_open = true;
                    d.edge_opened_at = Some(now);
                    d.edge_hover_since = None;
                    d.edge_leave_since = None;
                    edge_vis.push((id, true));
                }
            } else {
                d.edge_hover_since = None;
            }
        } else if edge_hot || edge_kept || in_open_grace {
            d.edge_leave_since = None;
        } else {
            let since = *d.edge_leave_since.get_or_insert(now);
            if now.duration_since(since) >= close_delay {
                d.edge_open = false;
                d.edge_opened_at = None;
                d.edge_leave_since = None;
                edge_vis.push((id, false));
            }
        }

        // 2. Unified Top-Center Pill (Kind::Right): skip completely in EasyBar mode (EasyBar is permanently open and never collapses).
        if !menu_bar {
            let (idle_w, idle_h) = split_top_idle_dims(tp, d.compact_spring.value);
            let rg = if d.top_pill_open {
                geo.glass(Kind::Right)
            } else {
                layout::top_pill_idle_rect(mon_rect, idle_w, idle_h, geo.side_unit)
            };
            let top_min_x = rg.left - if d.top_pill_open { 14 } else { 10 };
            let top_max_x = rg.right + if d.top_pill_open { 14 } else { 10 };
            let top_min_y = mon_rect.top;
            let top_max_y = if d.top_pill_open { rg.bottom + 16 } else { (rg.bottom + 9).max(mon_rect.top + 15) };
            let top_hot = cx_px >= top_min_x && cx_px <= top_max_x && cy_px >= top_min_y && cy_px <= top_max_y;
            if cx_px >= top_min_x - 72 && cx_px <= top_max_x + 72 && cy_px >= top_min_y && cy_px <= top_max_y + 72 {
                needs_fast_poll = true;
            }
            let top_kept = top_busy && is_active;
            if !d.top_pill_open {
                if top_hot || top_kept {
                    let since = *d.top_hover_since.get_or_insert(now);
                    if top_kept || now.duration_since(since) >= top_open_delay {
                        d.top_pill_open = true;
                        d.top_hover_since = None;
                        d.top_leave_since = None;
                        top_vis.push((id, true));
                    }
                } else {
                    d.top_hover_since = None;
                }
            } else if top_hot || top_kept {
                d.top_leave_since = None;
            } else {
                let since = *d.top_leave_since.get_or_insert(now);
                if now.duration_since(since) >= top_close_delay {
                    d.top_pill_open = false;
                    d.top_leave_since = None;
                    top_vis.push((id, false));
                }
            }
        }
    }

    for (id, open) in edge_vis {
        animate_edge_panel(id, open, cx);
    }
    for (id, open) in top_vis {
        animate_top_pill(id, open, cx);
    }
    for (id, target) in compact_vis {
        animate_top_compact(id, target, cx);
    }
    Some(if needs_fast_poll { SPLIT_HOVER_EVERY } else { idle_split_wait })
}

fn wake_glass_poll(cx: &mut App) {
    cx.spawn(async move |cx| {
        for _ in 0..40 {
            cx.background_executor().timer(Duration::from_millis(30)).await;
            let keep_going = cx.update(|cx| {
                let Some(host) = cx.try_global::<Host>() else { return false };
                let now = host.now_ms();
                let mut changed = false;
                let mut all_settled = true;
                for p in host.docks.iter().flat_map(|d| &d.placed) {
                    let mut g = p.glass.borrow_mut();
                    changed |= g.tick(now);
                    all_settled &= g.settled();
                }
                if changed {
                    crate::shell::cover::refresh_dock_windows(cx);
                }
                !all_settled
            });
            if !keep_going {
                break;
            }
        }
    })
    .detach();
}

/// The "solid background" switch changed (issue 113): every island's glass goes away or comes back, and the islands paint again.
/// The glass changes first and the windows are asked to paint after it, so `frame_palette` never paints the stale opposite state
/// (PR 1423); both from a task of the message loop, as every glass call here is made (see the module docs: letting go of the glass
/// engine and attaching it again restyle the window, and inside an update of the app GPUI could not take the messages that brings).
fn apply_glass_refraction(s: &Settings) {
    let flat_frosted = matches!(s.dock_theme, crate::settings::ThemePref::Translucent | crate::settings::ThemePref::Acrylic);
    let look = rf_win::glass::LookParams {
        frost: f32::from(s.hg_frost),
        tint: f32::from(s.hg_tint),
        refraction: if flat_frosted { 0.0 } else { f32::from(s.hg_refraction) },
        saturation: if flat_frosted { 45.0 } else { f32::from(s.hg_saturation) },
    };
    rf_win::glass::set_look(look);
}

fn apply_surface_changes(apply_plain: bool, apply_fx: bool, cx: &mut App) {
    let Some(host) = cx.try_global::<Host>() else { return };
    let on = host.prefs.dock_is_plain();
    let right_plain = host.prefs.right_is_plain();
    let acrylic = host.prefs.theme == crate::settings::ThemePref::Acrylic;
    let translucent = host.prefs.theme == crate::settings::ThemePref::Translucent;
    let emperor = host.prefs.is_emperor();
    let emperor_dark = host.prefs.is_emperor_dark();
    let opacity = f32::from(host.prefs.opacity_pct.clamp(15, 85)) / 100.0;
    let bar_fx = host.prefs.bar_glass_effects();
    let adaptive = cx.try_global::<Settings>().is_none_or(|s| s.dock_adaptive_tone);
    let menu_bar = host.prefs.menu_bar_mode();
    let dock_tone = host.prefs.dock_theme_tone(adaptive);
    let bar_tone = if menu_bar { host.prefs.bar_theme_tone(adaptive) } else { dock_tone };

    super::look::set_emperor(emperor);
    super::look::set_emperor_dark(emperor_dark);
    if apply_plain {
        super::look::set_plain(on);
    }
    if apply_fx {
        super::look::set_acrylic(acrylic);
        super::look::set_translucent(translucent);
        super::look::set_translucent_opacity(opacity);
        if let Some(s) = cx.try_global::<Settings>() {
            apply_glass_refraction(s);
        }
    }

    let glasses: Vec<(Kind, Rc<RefCell<IslandGlass>>)> = host.docks.iter().flat_map(|d| d.placed.iter().map(|p| (p.kind, p.glass.clone()))).collect();
    cx.spawn(async move |cx| {
        let now = backdrop::now_ms();
        for (kind, g) in glasses {
            let mut gb = g.borrow_mut();
            if kind == Kind::Right {
                gb.set_fx_override(bar_fx);
                gb.set_theme_tone(bar_tone, now);
                if apply_plain {
                    gb.set_plain(right_plain);
                }
            } else {
                gb.set_fx_override(None);
                gb.set_theme_tone(dock_tone, now);
                if apply_plain {
                    gb.set_plain(on);
                }
            }
            gb.refresh_theme_effects();
        }
        let _ = cx.update(|cx| {
            crate::shell::cover::refresh_dock_windows(cx);
            super::band_backdrop::refresh(cx);
            if apply_plain && (!on || !right_plain) {
                wake_glass_poll(cx);
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

fn hidden_for_fullscreen(told: bool, peek_until: Option<Instant>, now: Instant) -> bool {
    told && !peek_until.is_some_and(|until| now < until)
}

/// The Windows key over a full-screen program (a game): the active monitor's dock comes back up, so that the Start panel has its
/// island to sit above and grow from. 
///
/// Until now our panels never opened over a full-screen program, and the keyboard layer left the Windows key to Windows there. Now
/// the tap is ours there too, and this is the other half: the dock counts as not hidden for a moment ([`PEEK_FOR`]). In that time the
/// Start panel takes the keyboard, the window in front is then ours, and Windows itself says that no full-screen program is in front
/// any more. When the panel closes and the program has the keyboard again, the dock hides as always. Should the panel never get the
/// keyboard, the look at the end of the moment hides the dock again.
pub fn peek_over_fullscreen(cx: &mut App) {
    let Some(host) = host_mut(cx) else { return };
    let id = host.active;
    let Some(d) = host.dock_mut(id) else { return };
    d.fullscreen = false;
    d.peek_until = Some(Instant::now() + PEEK_FOR);
    apply_visibility(id, cx);
    look_at_peek_end(id, cx);
}

fn look_at_peek_end(id: MonId, cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(PEEK_FOR + Duration::from_millis(60)).await;
        cx.update(|cx| end_peek(id, cx));
    })
    .detach();
}

/// The moment of [`peek_over_fullscreen`] is over: when a full-screen program is in front on that monitor after all (the panel was
/// closed again at once, or never took the keyboard), the dock goes down again.
fn end_peek(id: MonId, cx: &mut App) {
    let now = Instant::now();
    let Some(host) = host_mut(cx) else { return };
    let Some(d) = host.dock_mut(id) else { return };
    // (a later tap began a moment of its own: its own look ends it)
    if d.peek_until.is_none_or(|until| now < until) {
        return;
    }
    // A window of ours in front (the Start panel the tap opened, a menu of it): the moment goes on, and the look comes again later.
    // The look itself does not see our panel (it skips our windows) and found the game behind it at the screen's middle: the dock
    // went down 1.5 s after the tap and took the open Start panel with it ("in a game I press Start, it opens, then closes by itself").
    // (not a window of ours that covers the screen itself: a full-screen DirectLook hides the dock as any program does)
    let rect = d.monitor.rect;
    if rf_win::dock::fullscreen::foreground().is_some_and(|f| f.own && !f.rect.covers(&rect)) {
        d.peek_until = Some(now + PEEK_FOR);
        look_at_peek_end(id, cx);
        return;
    }
    d.peek_until = None;
    let on = rf_win::dock::fullscreen::on_monitor(d.monitor.rect);
    if on != d.fullscreen {
        d.fullscreen = on;
        apply_visibility(id, cx);
    }
}

/// One look at the window in front, for every secondary monitor. False: the dock is gone.
fn look_for_fullscreen(cx: &mut App) -> bool {
    let Some(host) = cx.try_global::<Host>() else { return false };
    if !host.has_secondary() {
        return true;
    }
    let now = Instant::now();
    let verdicts: Vec<(MonId, bool)> =
        host.docks.iter().filter(|d| !d.id.is_home()).map(|d| (d.id, hidden_for_fullscreen(rf_win::dock::fullscreen::on_monitor(d.monitor.rect), d.peek_until, now))).collect();
    let mut changed = Vec::new();
    if let Some(h) = host_mut(cx) {
        for (id, on) in verdicts {
            if let Some(d) = h.dock_mut(id)
                && d.fullscreen != on
            {
                d.fullscreen = on;
                changed.push(id);
            }
        }
    }
    for id in changed {
        apply_visibility(id, cx);
    }
    true
}

// ---------------------------------------------------------------- the settings

/// The settings changed (a `reload` message, or the file's time changed): read them and apply what the dock acts on. The file is
/// read on a worker thread (a locked file is retried for a moment) and is never touched: this process only follows it.
fn reload(cx: &mut App) {
    cx.spawn(async move |cx| {
        // the stamp first: a write that lands while the file is being read shows up as a change at the next look
        let (stamp, fresh) = cx.background_executor().spawn(async { (file_stamp(), Settings::load_followed()) }).await;
        cx.update(|cx| {
            // this process replaces its settings with what it read: its baseline for saves moves to the same table (a slider's save must
            // not write back what another process set since)
            let fresh = fresh.map(|(settings, file)| {
                Settings::follow_file(file);
                settings
            });
            apply_reloaded(fresh, stamp, cx)
        });
    })
    .detach();
}

/// Whether a host that last read the Dock's switch as `was_on` stops now that it reads `now_on`: only when the switch went from on
/// to off under it.
///
/// WHY THE HOST LOOKS ITSELF (issue 18). The main app tells the host to stop over its pipe, and that word can fail to arrive: it
/// was lost nearly every time until the pipe's send learned to wait for a busy pipe, the main app may be gone, an older main app
/// may be the one that writes the file. A host that only obeys the message then stays for good, with the switch off and Windows'
/// taskbar hidden, and nothing short of Task Manager ends it. The settings file is what the switch IS, and the host reads it anyway
/// (told to, and every 5 s by itself): when it says off, the host goes.
/// A host that was STARTED with the switch off (by hand, `rustyfiles.exe --dock`, as the dock was tried before it had a switch) is
/// not stopped by a file that still says off: it stops once the switch has been on and goes off.
pub fn switch_stops(was_on: bool, now_on: bool) -> bool {
    was_on && !now_on
}

/// What a reload read: `None` is a file that could not be read or understood right now - the dock keeps what it has and looks again
/// when the file changes next.
fn apply_reloaded(fresh: Option<Settings>, stamp: Option<SystemTime>, cx: &mut App) {
    let fresh = fresh.map(|mut s| {
        super::parts::hold_on_as_shell(&mut s);
        s
    });
    let Some(fresh) = fresh else {
        if let Some(host) = host_mut(cx) {
            host.settings_stamp = stamp;
        }
        return;
    };
    // the switch first: a host that is switched off has nothing else to apply
    let was_on = host_mut(cx).map(|h| std::mem::replace(&mut h.switch_on, fresh.dock_enabled));
    if was_on.is_some_and(|was_on| switch_stops(was_on, fresh.dock_enabled)) {
        log::info!("dock: the switch is off in the settings file; stopping");
        crate::shell::exits::log_exit(crate::shell::exits::Exit::SwitchOff, "");
        shutdown(cx);
        crate::shell::taskbar_hide::release_autohide_now();
        return;
    }
    crate::shell::safe_wake::configure(fresh.shell_safe_wake);
    let mut fresh = fresh;
    // (the compact tray: the strip is laid out again when the switch changed)
    super::tray_strip::apply_compact(fresh.dock_tray_compact, fresh.dock_tray_two_rows, cx);
    // A size slider that is being dragged (or just was) is ahead of the file: the file may hold an earlier step of the same drag.
    let size_verdict = host_mut(cx).map(|h| h.live.file(Instant::now(), fresh.dock_size.permille()));
    if let Some(SizeFile::Keep { recheck }) = size_verdict
        && let Some(host) = cx.try_global::<Host>()
    {
        fresh.dock_size = host.prefs.size;
        if let Some(after) = recheck {
            // The file may hold the final value although the message that carried it was lost: look at it again once the hold is over.
            cx.spawn(async move |cx| {
                cx.background_executor().timer(after).await;
                cx.update(|cx| {
                    if let Some(host) = host_mut(cx) {
                        host.live.recheck_fired();
                    }
                    reload(cx);
                });
            })
            .detach();
        }
    }
    fresh.apply_side_effects();
    let prev_widgets = cx.try_global::<Settings>().map(|s| s.dock_widgets);
    let prev_parts = cx.try_global::<Settings>().map(super::parts::run_flags);
    let prev_temp = cx.try_global::<Settings>().map(|s| s.temp_unit_fahrenheit);
    let prev_city = cx.try_global::<Settings>().map(|s| (s.dock_weather_city.clone(), s.dock_weather_location));
    let prev_tray = cx.try_global::<Settings>().map(|s| (s.dock_tray_compact, s.dock_tray_two_rows));
    let prev_github = cx.try_global::<Settings>().and_then(|s| s.island_github_username.clone());
    let new = Prefs::of(&fresh);
    let github_changed = prev_github != fresh.island_github_username;
    let same_core = size_verdict.is_none()
        && prev_parts == Some(super::parts::run_flags(&fresh))
        && prev_temp == Some(fresh.temp_unit_fahrenheit)
        && prev_tray == Some((fresh.dock_tray_compact, fresh.dock_tray_two_rows))
        && prev_city.as_ref().is_some_and(|(c, l)| *c == fresh.dock_weather_city && *l == fresh.dock_weather_location)
        && !github_changed
        && cx.try_global::<Settings>().is_some_and(|s| same_but_widgets(s, &fresh))
        && cx.try_global::<Host>().is_some_and(|h| changes(&h.prefs, &new) == Changes::NONE);
    if same_core && prev_widgets == Some(fresh.dock_widgets) {
        cx.set_global(fresh);
        if let Some(host) = host_mut(cx) {
            host.settings_stamp = stamp;
        }
        return;
    }
    let widgets_only = same_core && prev_widgets.is_some_and(|w| w != fresh.dock_widgets);
    if widgets_only {
        cx.set_global(fresh);
        if let Some(host) = host_mut(cx) {
            host.settings_stamp = stamp;
            host.prefs = new;
        }
        super::weather_state::sync(cx);
        super::widgets::on_settings(cx);
        super::clipboard::sync(cx);
        return;
    }
    crate::settings::apply_component_theme(cx);
    let new = Prefs::of(&fresh);
    cx.set_global(fresh);
    // the accent the user chose for rustyfiles is the dock's too: its colours are read again when it changed
    if let Some(env) = cx.try_global::<Env>()
        && env.accent != rf_win::accent::color()
    {
        let scale = env.scale;
        publish_env(scale, cx);
    }
    // the bell's badge follows its setting
    super::notif_state::sync(cx);
    super::easy_island::sync_bluetooth(cx);
    super::island_shortcut::sync(cx);
    // (read by every island's next look at its backdrop)
    super::backdrop::set_adaptive(cx.global::<Settings>().dock_adaptive_tone);
    // the published calendar's events follow its address (fetched again only when it changed)
    super::cal_feed::sync(&cx.global::<Settings>().dock_calendar_url);
    // (the previews' size is read when one opens)
    rf_win::dock::preview::set_size(cx.global::<Settings>().dock_preview_size.max(1) as f32 / 100.0);
    let Some(host) = host_mut(cx) else { return };
    host.settings_stamp = stamp;
    let ch = changes(&host.prefs, &new);
    rf_win::dock::layout::set_radius(new.radius as f32);
    host.prefs = new.clone();
    let left = host.home().left.clone();
    if ch.size {
        // A size from the file: everything at once (what a drag does step by step and at its end).
        perform(size_live::FROM_FILE, cx);
    } else if size_verdict == Some(SizeFile::Take { settle: true }) {
        // the sizes agree but the end-of-drag work was never done (its timers were lost)
        perform(size_live::AT_REST, cx);
    }
    if (ch.reserve || ch.autohide) && !ch.size {
        apply_reserve(cx);
    }
    if ch.autohide {
        sync_autohide(cx);
    }
    if ch.opaque || ch.theme_fx {
        apply_surface_changes(ch.opaque, ch.theme_fx, cx);
    }
    let compact_updates: Vec<(MonId, f32)> = cx
        .try_global::<Host>()
        .map(|h| {
            h.docks
                .iter()
                .filter_map(|d| {
                    let wanted = split_compact_target(new.top_pill.idle_style, d.top_has_max);
                    ((d.compact_spring.to - wanted).abs() > 0.01).then_some((d.id, wanted))
                })
                .collect()
        })
        .unwrap_or_default();
    for (id, wanted) in compact_updates {
        animate_top_compact(id, wanted, cx);
    }
    if ch.city
        && let Some(left) = left
    {
        left.update(cx, |v, cx| v.set_weather_source(&new.city, new.location, cx));
    }
    if ch.search {
        // every monitor's left island is drawn again and tells its new width
        super::plan::set_search_mode(new.search);
        super::plan::set_start_main_only(new.start_main_only);
        for island in left_islands(cx) {
            island.update(cx, |v, cx| v.search_setting_changed(cx));
        }
    }
    if ch.monitors {
        // the switch for a dock on every monitor: docks open or close now
        sync_docks(cx);
        request_layout(cx);
    } else if ch.apps {
        refresh_apps(cx);
    }
    if ch.side_size && !ch.size {
        super::panel::close(rf_win::dock::panel::CloseCause::LayoutChanged, cx);
        super::tray_strip::layout_changed(cx);
        for island in left_islands(cx) {
            island.update(cx, |v, cx| v.search_setting_changed(cx));
        }
        for right in right_islands(cx) {
            right.update(cx, |v, cx| v.drives_changed(cx));
        }
        request_layout(cx);
        apply_reserve(cx);
        super::thin::task_changed();
        let ids: Vec<MonId> = cx.try_global::<Host>().map(|h| h.docks.iter().map(|d| d.id).collect()).unwrap_or_default();
        for id in ids {
            resync_glass_of(id, cx);
        }
    }
    if ch.side && !ch.side_size {
        // the side islands are as tall as the dock now, or as low as they were: the islands are placed again, and the windows are
        // looked at again (a window beside the middle island lies under a tall side island: `full_glass_span_on`)
        request_layout(cx);
        super::thin::task_changed();
        // (a new corner radius: every island's glass is given it)
        let ids: Vec<MonId> = cx.try_global::<Host>().map(|h| h.docks.iter().map(|d| d.id).collect()).unwrap_or_default();
        for id in ids {
            resync_glass_of(id, cx);
        }
    }
    // the right island's own buttons have another order, one was hidden or shown, or the desktop strip was switched: its width and
    // its picture follow (nothing is resized when the width is as before)
    for right in right_islands(cx) {
        right.update(cx, |v, cx| v.drives_changed(cx));
    }
    // the clock's seconds (each island looks at the setting itself and does nothing when it is as before)
    for right in right_islands(cx) {
        right.update(cx, |v, cx| v.clock_setting_changed(cx));
    }
    // The parts follow the one dock switch and their own values (`parts.rs`). The same order as at start-up, and its mirror on the way
    // out: Explorer's taskbar is hidden LAST (after the tray window and the keyboard hook that make up for it exist) and given back
    // FIRST (before they are taken down). The switch itself going off ends the dock process (`shutdown`); this is for a part whose own
    // value changed while the dock runs, or several parts at once ("Hepsini aç").
    let taskbar_first = crate::shell::taskbar_hide::goes_first(cx);
    if taskbar_first {
        crate::shell::taskbar_hide::on_settings(cx);
    }
    crate::shell::cover::on_settings(cx);
    crate::shell::keylayer::on_settings(cx);
    crate::shell::trayhost::on_settings(cx);
    if !taskbar_first {
        crate::shell::taskbar_hide::on_settings(cx);
    }
    // the thin dock follows its switch (see thin.rs)
    super::thin::on_settings(cx);
    crate::shell::cover::refresh_dock_windows(cx);
    // (the taskbar's hide may just have been switched: the slow watch would see it too)
    super::corners::refresh(cx);
    super::gaps::on_settings(cx);
    super::bin_feed::on_settings(cx);
    super::band_backdrop::on_settings(cx);
    super::weather_state::sync(cx);
    if github_changed {
        super::easy_island::refresh_github(true, cx);
    }
    super::clipboard::sync(cx);
    super::widgets::on_settings(cx);
    super::osd::start(cx);
    if ch.size || ch.side || ch.autohide {
        let ids: Vec<MonId> = cx.try_global::<Host>().map(|h| h.docks.iter().map(|d| d.id).collect()).unwrap_or_default();
        for id in ids {
            apply_visibility(id, cx);
        }
    }
    cx.refresh_windows();
}

/// Does the pieces of work a [`Redo`] lists, in the order `Redo::steps` gives them (so what the dock does while a slider is dragged,
/// when it rests and for a size from the file is the table in `size_live`, not a copy of it). Reads the size from `Host::prefs`.
///
/// * `Environment`: the environment the views read (the unit) and the glass's corner radius.
/// * `ClosePanels`: a panel that is open would stay where the islands were.
/// * `TrayStrip`: the strip's room.
/// * `Windows`: the windows' places and regions (every dock's).
/// * `ReservedBand`: the band the dock reserves (changing it resizes other programs' windows).
/// * `Icons`: asked for again at the new pixel size; the old pictures stay on show until the new ones come (a size change must not
///   leave the dock soft, nor flash letters).
fn perform(redo: Redo, cx: &mut App) {
    for step in redo.steps() {
        match step {
            Step::Environment => {
                let scale = cx.try_global::<Env>().map_or(1.0, |e| e.scale);
                publish_env(scale, cx);
            }
            Step::ClosePanels => super::panel::close(rf_win::dock::panel::CloseCause::LayoutChanged, cx),
            Step::TrayStrip => super::tray_strip::layout_changed(cx),
            Step::Windows => request_layout(cx),
            Step::ReservedBand => apply_reserve(cx),
            Step::Icons => {
                for (_, middle) in middle_islands(cx) {
                    middle.update(cx, |v, cx| v.size_changed(cx));
                }
            }
        }
    }
}

/// A size message of the Dock page's slider.
fn on_size_message(m: SizeMsg, cx: &mut App) {
    let out = match host_mut(cx) {
        Some(host) => host.live.message(Instant::now(), m),
        None => return,
    };
    run_size_out(out, cx);
}

/// Does what the pacing says and asks for the timer it wants.
fn run_size_out(out: size_live::Out, cx: &mut App) {
    for act in out.acts {
        if let Act::Layout(permille) = act
            && let Some(host) = host_mut(cx)
        {
            host.prefs.size = super::size_pref::DockSizePref::from_permille(permille);
        }
        perform(act.redo(), cx);
    }
    if let Some(wait) = out.wake {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(wait).await;
            cx.update(|cx| {
                let next = match host_mut(cx) {
                    Some(host) => host.live.tick(Instant::now()),
                    None => return,
                };
                run_size_out(next, cx);
            });
        })
        .detach();
    }
}

fn file_stamp() -> Option<SystemTime> {
    crate::settings::path().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok())
}

/// Undoes everything the dock did and ends the process: the glass is taken off every island (the capture exclusion goes with it), the
/// windows are closed, the toolbar band is given back, then the app quits. Safe to call twice. Never saves the settings: this process
/// only ever reads them.
/// A `restart` message ended the host: `lib.rs` starts it again once the application loop has returned ([`restart_requested`]).
static RESTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The host's least age before it ends for a restart: the guard's `FAST_CRASH_MS` (3 s) and a second to spare.
const RESTART_NOT_BEFORE_MS: u64 = 4_000;

/// Whether this host ended for a `restart` message.
pub fn restart_requested() -> bool {
    RESTART.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn shutdown(cx: &mut App) {
    if !cx.has_global::<Host>() {
        return;
    }
    super::corners::stop(cx);
    super::hot_corners::stop(cx);
    super::gaps::stop(cx);
    super::bin_feed::stop(cx);
    super::band_backdrop::stop(cx);
    super::widgets::stop(cx);
    super::clipboard::stop(cx);
    super::drop_pocket::stop(cx);
    super::snip::close(cx);
    super::osd::stop(cx);
    super::sysmon_panel::release_heat_pause(cx);
    let mut host = cx.remove_global::<Host>();
    // the news the Settings page read about the parts goes with the dock
    super::parts_status::stop();
    // the keyboard hook goes first of all: from here on Windows' own Start and Alt+Tab are back
    crate::shell::keylayer::stop(cx);
    // Explorer's taskbar comes back before anything else is torn down
    crate::shell::taskbar_hide::stop(cx);
    // the media-key window goes, and a work area the host set itself is put back
    crate::shell::live::stop(cx);
    // the tray host's window goes next: Explorer's tray window is the first again and programs are asked to add their icons again
    crate::shell::trayhost::stop(cx);
    // the desktop cover goes next: its windows close and Explorer's desktop is simply visible again
    crate::shell::cover::stop(cx);
    super::thin::shutdown(cx);
    super::panel::shutdown(cx);
    rf_win::dock::system::watch_all_monitors(false);
    host.secondary_watch = None;
    for dock in &mut host.docks {
        close_windows(dock, cx);
    }
    // (dropping the system object unregisters the toolbar and ends its window; it must not be dropped from its own callback, and
    // this is not)
    drop(host);
    log::info!("dock: stopped");
    cx.quit();
}

/// Opens one island window at the rectangle (device px). The window is a transparent pop-up that is not activated when shown; its
/// style, its exact place and its glass follow from the message loop (see the module docs).
#[allow(clippy::too_many_arguments)]
fn open_island<V: Render + 'static>(
    rect: Rect,
    scale: f32,
    display: Option<DisplayId>,
    mon: MonId,
    kind: Kind,
    framed: bool,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
    cx: &mut App,
) -> Option<(AnyWindowHandle, isize, Entity<V>)> {
    let (x, y, w, h) = plan::logical(rect, scale);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(x), px(y)), size(px(w), px(h))))),
        // Allow compact/scaled islands (e.g. 50% side islands) to shrink below Windows' default SM_CXMINTRACK / SM_CYMINTRACK.
        window_min_size: Some(size(px(1.0), px(1.0))),
        display_id: display,
        titlebar: None,
        focus: false,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    // the view the caller asked for; for a framed island it is the frame's child, not the window's root
    let inner: Rc<RefCell<Option<Entity<V>>>> = Rc::new(RefCell::new(None));
    let slot = inner.clone();
    let handle = match cx.open_window(opts, move |window, cx| {
        let view = cx.new(|cx| build(window, cx));
        *slot.borrow_mut() = Some(view.clone());
        cx.new(|_| Frame { inner: view, mon, kind, inset: framed })
    }) {
        Ok(h) => h,
        Err(e) => {
            log::error!("dock: cannot open an island: {e:#}");
            return None;
        }
    };
    let hwnd = handle.update(cx, |_, window, _| crate::look::window::hwnd_of(window)).ok()?;
    let entity = inner.borrow_mut().take()?;
    Some((handle.into(), hwnd, entity))
}

/// The dock process's start (called once, with the settings loaded, after the application is running).
pub fn run(messages: Option<UnboundedReceiver<String>>, cx: &mut App) {
    let prefs = Prefs::of(cx.global::<Settings>());
    // (before the islands are made: each glass takes the switch when it is made)
    super::look::set_emperor(prefs.is_emperor());
    super::look::set_emperor_dark(prefs.is_emperor_dark());
    super::look::set_plain(prefs.dock_is_plain());
    super::look::set_acrylic(prefs.theme == crate::settings::ThemePref::Acrylic);
    super::look::set_translucent(prefs.theme == crate::settings::ThemePref::Translucent);
    super::look::set_translucent_opacity(f32::from(prefs.opacity_pct.clamp(15, 85)) / 100.0);
    apply_glass_refraction(cx.global::<Settings>());
    super::backdrop::set_adaptive(cx.global::<Settings>().dock_adaptive_tone);
    // the published calendar's events (`cal_feed.rs`): the cached copy at once, the network in the background
    super::cal_feed::sync(&cx.global::<Settings>().dock_calendar_url);
    // (before the islands are made: their widths depend on it)
    super::plan::set_search_mode(prefs.search);
    super::plan::set_start_main_only(prefs.start_main_only);
    let (tx, mut events) = futures::channel::mpsc::unbounded::<SystemEvent>();
    let system = match DockSystem::start(move |e| {
        let _ = tx.unbounded_send(e);
    }) {
        Ok(s) => Some(s),
        Err(e) => {
            // the islands still float; they just do not hear about display changes and cannot keep windows out from under them
            log::error!("dock: the system watcher did not start: {e:#}");
            None
        }
    };
    let area = system.as_ref().and_then(|s| s.placement_area()).or_else(|| rf_win::dock::primary_monitor().map(|m| (m, m.work)));
    let Some((monitor, area)) = area else {
        log::error!("dock: this session has no monitor to put the dock on");
        crate::shell::exits::log_exit(crate::shell::exits::Exit::NoMonitor, "");
        cx.quit();
        return;
    };
    let scale = monitor.scale();
    let size = fitted_factor(prefs.size, &monitor, prefs.position);
    let side_size = fitted_side_factor(&prefs, &monitor);
    let env = Env::read_sized(scale, size);
    cx.set_global(env);

    let lines = rf_win::dock::clock::system_lines(super::right::clock_seconds_on(cx));
    let widths = Widths { left: plan::left_width(None), middle: plan::middle_width_at_rest(2, 0), right: plan::right_width(&lines) };
    let initial_has_max = rf_win::dock::zoomwatch::maximized_on(monitor.handle);
    let initial_compact = split_compact_target(prefs.top_pill.idle_style, initial_has_max);
    let geo = if prefs.split_mode() {
        geo_for_split(&monitor, widths, size, side_size, &prefs, 0.0, 0.0, initial_compact)
    } else {
        geo_for(&monitor, area, widths, size, side_size, prefs.side_tall, prefs.apps_left, prefs.position)
    };

    let mut home = Dock {
        id: MonId::HOME,
        name: None,
        monitor,
        placed: Vec::new(),
        left: None,
        middle: None,
        right: None,
        widths,
        geo: Some(geo),
        content: Content::HOME,
        fullscreen: false,
        peek_until: None,
        tucked: false,
        slide_gen: 0,
        sliding: false,
        slide_p: 0.0,
        inside_at: None,
        region: None,
        side_drop: 0,
        told_bands: Vec::new(),
        edge_open: false,
        edge_hover_since: None,
        edge_leave_since: None,
        edge_opened_at: None,
        edge_spring: super::split_motion::SpringTrack::settled(0.0),
        top_pill_open: false,
        top_hover_since: None,
        top_leave_since: None,
        top_spring: super::split_motion::SpringTrack::settled(0.0),
        top_has_max: initial_has_max,
        right_region: None,
        compact_spring: super::split_motion::SpringTrack::settled(initial_compact),
        top_last_max_check_ms: backdrop::now_ms(),
    };
    let (city, locate) = (prefs.city.clone(), prefs.location);
    if !make_islands(&mut home, &geo, scale, &lines, &city, locate, cx) {
        log::error!("dock: no island could be opened");
        crate::shell::exits::log_exit(crate::shell::exits::Exit::NoIsland, "");
        drop(system);
        cx.quit();
        return;
    }
    // (one line per start, for reading a slow sign-in from the log: see `dock::control::start_early`)
    log::info!(
        target: "rustyfiles::start",
        "dock: its islands were opened {} ms after its process was created{}",
        rf_win::process_age_ms(),
        rf_win::explorer_age_ms().map_or(String::new(), |ms| format!(", {ms} ms after Explorer's"))
    );
    let panel_left = home.left.clone();
    let sys_right = home.right.clone();
    let tray_right = home.right.clone();
    let panel_glass = home.placed_of(Kind::Left).map(|p| p.glass.clone());
    let panel_right_glass = home.placed_of(Kind::Right).map(|p| p.glass.clone());
    let fullscreen = system.as_ref().is_some_and(|s| s.fullscreen());
    home.fullscreen = fullscreen;
    let host = Host {
        system,
        docks: vec![home],
        next_id: 1,
        active: MonId::HOME,
        clock_width: plan::clock_width(&lines),
        prefs: prefs.clone(),
        settings_stamp: file_stamp(),
        switch_on: cx.try_global::<Settings>().is_some_and(|s| s.dock_enabled),
        started: Instant::now(),
        live: SizeLive::new(prefs.size.permille()),
        secondary_watch: None,
        autohide_watch: None,
        last_primary: rf_win::dock::primary_monitor(),
        hide_in_force: false,
    };
    configure_dock_glass(host.home(), &prefs, cx.global::<Settings>().dock_adaptive_tone);
    let setup = setup_jobs(host.home(), &geo);
    cx.set_global(host);
    // the views were drawn once with the margins assumed before the layout was known
    cx.refresh_windows();
    // The panels (Start and search, the control centre, the calendar, the notifications): only the islands' glass is handed over now (for
    // the tone); each panel's window is made when it is first opened (`panel_more::toggle_made`), so a panel nobody opens costs nothing.
    // A panel is not an island, it is never in a dock's `placed` and gets no shape and no region. The island's glass that is passed is only
    // read, for the tone.
    let display = cx.primary_display().map(|d| d.id());
    if let (Some(left), Some(glass)) = (panel_left, panel_glass) {
        super::panel::init(glass, left, display, scale, geo.placements.left.glass, cx);
    }
    if let Some(glass) = panel_right_glass {
        super::panel::init_control_centre(glass, display, scale, geo.placements.right.glass, cx);
    }
    // the clock's panel and the bell's panel (each only when its setting is on)
    super::panel::init_extra(cx);
    // what the right island's symbols follow all the time (sound, network)
    if let Some(right) = sys_right {
        // (the bell's badge: a count of the notifications, followed only with the setting on)
        super::notif_state::init(right.clone(), cx);
        super::sysstate::start(right, cx);
    }
    let dark = env.dark;
    on_message_loop(cx, move || start_windows(setup, dark));
    apply_visibility(MonId::HOME, cx);
    apply_reserve(cx);
    // auto-hide's watch (nothing runs while the setting is off)
    sync_autohide(cx);
    // the screen's bottom corners: Start and Show desktop
    super::corners::start(cx);
    super::hot_corners::start(cx);
    // the room between the islands as a right-click target (nothing runs while the setting is off)
    super::gaps::on_settings(cx);
    // the Recycle Bin's icon follows the bin (nothing runs while the bin is hidden)
    super::bin_feed::on_settings(cx);
    // the thin dock first so `ThinHost` is ready before `band_backdrop::start` reads its state (issue 1065)
    super::thin::start(cx);
    // the full-edge backdrop strip behind the Dock (nothing runs while the setting is off)
    super::band_backdrop::start(cx);
    super::weather_state::sync(cx);
    super::clipboard::sync(cx);
    super::widgets::on_settings(cx);
    super::osd::start(cx);
    // The other programs' tray icons (nothing at all without a tray source: see tray_source.rs). After the setup job above has been queued:
    // the strip asks for a wider right island at once, and that placement must come after the first one, which was worked out for the
    // island without a strip and would otherwise be the last word.
    if let Some(right) = tray_right {
        super::tray_strip::start(right, cx);
    }
    // the parts the one switch brings (`parts.rs`): the desktop cover, the keyboard layer, the tray host, Explorer's taskbar. The tray
    // host and the keyboard layer come before the taskbar is hidden, so that no icon and no key is lost in between.
    crate::shell::cover::on_settings(cx);
    crate::shell::keylayer::on_settings(cx);
    // (the default-file-manager registration is written by the Settings switch in another process: looked at again every few seconds)
    crate::shell::keylayer::watch(cx, crate::shell::keylayer::Role::Dock);
    crate::shell::trayhost::on_settings(cx);
    crate::shell::taskbar_hide::on_settings(cx);
    // what a part that could not start tells the Settings page
    super::parts_status::start(cx);
    // the parts that depend on who owns the shell window (see shell::live)
    crate::shell::live::start(cx);
    // The guard that started this host as the Windows shell waits for word that the desktop is usable (issue 757: the word never
    // came, so every sign-in ended in the guard's fall-back to Explorer). Queued after the windows' setup job above, so it comes once
    // they exist. Nothing happens in a dock the file manager started (the guard's variable is not there).
    // Started by the guard as the Windows shell: the mapped network drives Explorer would have connected at sign-in are connected
    // here (issue 751), on a thread of their own (a server that is away takes seconds).
    if std::env::var_os(rf_win::shellhost::ready::VAR).is_some() {
        // and the programs set to start with Windows, once per sign-in (issues 812 and 1285: nobody started them)
        crate::shell::startup::run_once_per_sign_in();
        // and a theme chosen in Settings gets its wallpaper (issue 905: the theme engine asks Explorer for it)
        crate::shell::theme::watch();
        let _ = std::thread::Builder::new().name("restore network drives".into()).spawn(|| {
            for (letter, answer) in rf_win::network::restore_remembered_drives() {
                if answer == 0 {
                    log::info!("shell: network drive {letter}: connected again");
                } else {
                    log::warn!("shell: network drive {letter}: not connected again (error {answer})");
                }
            }
        });
    }
    on_message_loop(cx, || match rf_win::shellhost::ready::signal_if_asked() {
        Ok(true) => {
            crate::shell::timing::mark("the guard was told the desktop is ready");
            log::info!("shell: the guard was told the desktop is ready")
        }
        Ok(false) => {}
        Err(e) => log::warn!("shell: the guard could not be told the desktop is ready: {e}"),
    });
    // the other monitors' docks (nothing at all with the switch off and no secondary dock: no list of monitors is even read)
    sync_docks(cx);

    // system events -> the app
    cx.spawn(async move |cx| {
        while let Some(ev) = events.next().await {
            cx.update(|cx| on_system_event(ev, cx));
        }
    })
    .detach();

    // IPC messages from other EasyDock instances or EasyDockHub (stop, reload, restart).
    if let Some(mut messages) = messages {
        cx.spawn(async move |cx| {
            while let Some(line) = messages.next().await {
                match control::parse_command(&line) {
                    Command::Restart => {
                        // The guard counts a host that ends within its first 3 s as a crash, even for a restart (`FAST_CRASH_MS`):
                        // a restart asked for that early waits until the host is older than that.
                        let age = rf_win::process_age_ms();
                        if age < RESTART_NOT_BEFORE_MS {
                            cx.background_executor().timer(Duration::from_millis(RESTART_NOT_BEFORE_MS - age)).await;
                        }
                        crate::shell::exits::log_exit(crate::shell::exits::Exit::RestartMessage, "");
                        RESTART.store(true, std::sync::atomic::Ordering::Relaxed);
                        cx.update(shutdown);
                        crate::shell::taskbar_hide::release_autohide_now();
                        break;
                    }
                    Command::Stop => {
                        crate::shell::exits::log_exit(crate::shell::exits::Exit::StopMessage, "");
                        cx.update(shutdown);
                        crate::shell::taskbar_hide::release_autohide_now();
                        break;
                    }
                    Command::Reload => cx.update(reload),
                    Command::OpenSettings => cx.update(crate::settings_app::open_window),
                    Command::Awake(on) => cx.update(|cx| {
                        rf_win::sysstatus::toggles::set_awake(on);
                        cx.refresh_windows();
                    }),
                    Command::ToggleNotifications => cx.update(|cx| super::panel::toggle_notifications_on(MonId::HOME, cx)),
                    Command::ToggleCalendar => cx.update(|cx| super::panel::toggle_calendar_on(MonId::HOME, cx)),
                    Command::Size(m) => cx.update(|cx| on_size_message(m, cx)),
                    Command::Nothing => {}
                }
            }
        })
        .detach();
    }

    // the glass of each island: looked at often until it runs, then now and then (a glass lost later is noticed)
    cx.spawn(async move |cx| {
        loop {
            if rf_win::power_lifecycle::is_suspended() || rf_win::power_lifecycle::in_wake_window(rf_win::power_lifecycle::Wake::Glass.ms()) {
                rf_win::power_lifecycle::resumed().await;
                cx.background_executor().timer(Duration::from_millis(500)).await;
                continue;
            }
            let wait = cx.update(|cx| {
                let host = cx.try_global::<Host>()?;
                let now = host.now_ms();
                let mut changed = false;
                let mut all_settled = true;
                for p in host.docks.iter().flat_map(|d| &d.placed) {
                    let mut g = p.glass.borrow_mut();
                    changed |= g.tick(now);
                    all_settled &= g.settled();
                }
                if changed {
                    crate::shell::cover::refresh_dock_windows(cx);
                }
                Some(Duration::from_millis(if all_settled {
                    if rf_win::power_lifecycle::system_on_ac() { 1_000 } else { 2_000 }
                } else {
                    100
                }))
            });
            let Some(wait) = wait else { break };
            cx.background_executor().timer(wait).await;
        }
    })
    .detach();

    // The brightness behind each glass: skips work when opaque or adaptive tone is off, and polls slower when split islands are collapsed.
    cx.spawn(async move |cx| {
        let mut wait = TONE_EVERY;
        loop {
            cx.background_executor().timer(wait).await;
            if rf_win::power_lifecycle::is_suspended() || rf_win::power_lifecycle::in_wake_window(rf_win::power_lifecycle::Wake::Tone.ms()) {
                rf_win::power_lifecycle::resumed().await;
                wait = Duration::from_millis(500);
                continue;
            }
            let next = cx.update(|cx| {
                let host = cx.try_global::<Host>()?;
                let adaptive = cx.try_global::<Settings>().is_none_or(|s| s.dock_adaptive_tone);
                let dock_plain = host.prefs.dock_is_plain();
                let right_plain = host.prefs.right_is_plain();
                let bar_adapt = host.prefs.top_pill.bar_adaptive_tone.unwrap_or(adaptive);
                if (dock_plain || !adaptive) && (right_plain || !bar_adapt) {
                    return Some(Duration::from_secs(3));
                }
                let now = backdrop::now_ms();
                let mut changed = false;
                for p in host.docks.iter().flat_map(|d| &d.placed) {
                    if host.prefs.split_mode() && p.kind == Kind::Left {
                        continue;
                    }
                    if p.kind == Kind::Right && host.prefs.right_is_plain() {
                        continue;
                    }
                    changed |= p.glass.borrow_mut().poll_tone(now);
                }
                let menu_bar = host.prefs.menu_bar_mode();
                let idle_split = host.prefs.split_mode()
                    && host.docks.iter().all(|d| !d.edge_open && (menu_bar || !d.top_pill_open));
                if changed {
                    crate::shell::cover::refresh_dock_windows(cx);
                }
                Some(if menu_bar {
                    rf_win::power_lifecycle::tier_duration(
                        Duration::from_millis(1_000),
                        Duration::from_millis(2_000),
                        Duration::from_millis(3_000),
                    )
                } else if idle_split {
                    rf_win::power_lifecycle::tier_duration(
                        Duration::from_millis(600),
                        Duration::from_millis(1_200),
                        Duration::from_millis(2_000),
                    )
                } else {
                    rf_win::power_lifecycle::tier_duration(
                        TONE_EVERY,
                        Duration::from_millis(500),
                        Duration::from_millis(800),
                    )
                })
            });
            let Some(next) = next else { break };
            wait = next;
        }
    })
    .detach();

    // the settings file, for edits made by hand or by a rustyfiles that could not reach us (event-driven via ReadDirectoryChangesW)
    cx.spawn(async move |cx| {
        use futures::StreamExt as _;
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        let _watch = crate::settings::path()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .and_then(|dir| {
                rf_win::watch::watch_dir(&dir, Duration::from_millis(200), move || {
                    let _ = tx.unbounded_send(());
                })
                .ok()
            });
        if _watch.is_some() {
            while rx.next().await.is_some() {
                cx.background_executor().timer(Duration::from_millis(150)).await;
                while rx.try_recv().is_ok() {}
                // (a change made while the PC was locked is taken in after the unlock)
                rf_win::power_lifecycle::resumed().await;
                let alive = cx.update(|cx| {
                    let Some(host) = cx.try_global::<Host>() else { return false };
                    if file_changed(host.settings_stamp, file_stamp()) {
                        reload(cx);
                    }
                    true
                });
                if !alive {
                    break;
                }
            }
        } else {
            loop {
                cx.background_executor().timer(Duration::from_secs(15)).await;
                if rf_win::power_lifecycle::is_suspended() {
                    rf_win::power_lifecycle::resumed().await;
                    continue;
                }
                let alive = cx.update(|cx| {
                    let Some(host) = cx.try_global::<Host>() else { return false };
                    if file_changed(host.settings_stamp, file_stamp()) {
                        reload(cx);
                    }
                    true
                });
                if !alive {
                    break;
                }
            }
        }
    })
    .detach();

    super::sysmon_panel::watch_heat(cx);

    // all islands gone for some other reason: nothing left to run
    cx.on_window_closed(|cx, _| {
        if super::panel::only_panels_left(cx) {
            crate::shell::exits::log_exit(crate::shell::exits::Exit::IslandsClosed, "");
            shutdown(cx);
            crate::shell::taskbar_hide::release_autohide_now();
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{Changes, Geo, Kind, MonId, Prefs, Settings, changes, file_changed, lowered, lowered_rect, panel_is_hit, region_differs, side_drop, slide_offset, slide_progress, slide_time_at, switch_stops};
    use super::DockEdge;

    /// A dock hides for a full-screen program, except in the moment after it was brought up over one for the Start panel.
    #[test]
    fn a_dock_brought_up_for_start_stays_up_for_its_moment() {
        use std::time::{Duration, Instant};
        let now = Instant::now();
        assert!(super::hidden_for_fullscreen(true, None, now), "a full-screen program in front hides the dock");
        assert!(!super::hidden_for_fullscreen(false, None, now));
        let until = now + Duration::from_millis(1500);
        assert!(!super::hidden_for_fullscreen(true, Some(until), now), "the Windows key was just tapped over the program: the dock stays up");
        assert!(!super::hidden_for_fullscreen(true, Some(until), now + Duration::from_millis(1499)));
        assert!(super::hidden_for_fullscreen(true, Some(until), until), "the moment is over");
        assert!(!super::hidden_for_fullscreen(false, Some(until), now), "nothing full-screen in front: shown either way");
    }
    use rf_win::dock::hit::{self, Part};
    use rf_win::dock::layout::{self, Rect, Widths};
    use rf_win::dock::panel::{self as panel_geo, Side};
    use std::time::{Duration, UNIX_EPOCH};


    #[test]
    fn a_host_stops_when_the_switch_it_has_seen_on_is_off_in_the_file_and_only_then() {
        assert!(switch_stops(true, false), "switched off under a running dock: it stops by itself (issue 18)");
        assert!(!switch_stops(true, true), "still on");
        assert!(!switch_stops(false, true), "switched on under a dock that was started by hand: it stays");
        assert!(!switch_stops(false, false), "started by hand with the switch off: a file that still says off does not stop it");
        // the settings a new profile starts with have the switch off, and one line turns it on: what the host reads at each reload
        assert!(!Settings::default().dock_enabled);
        assert!(Settings::parse_lenient_pub("dock_enabled = true
").unwrap().dock_enabled);
    }
    #[test]
    fn a_region_given_again_after_a_layout_is_sent_even_when_its_pieces_are_the_same() {
        let grown = hit::parts([44.0, 12.0, 600.0, 72.0], 24.0, &[[200.0, 4.0, 68.0, 68.0]], 700, 100);
        let rest = hit::parts([44.0, 12.0, 600.0, 72.0], 24.0, &[], 700, 100);
        assert!(matches!(grown.last(), Some(Part::Rect(r)) if *r == Rect::new(199, 3, 269, 73)));
        // nothing sent yet, or forgotten by a layout (the window was placed again): always send
        assert!(region_differs(None, &grown));
        // the same pieces as last time: nothing to send
        assert!(!region_differs(Some(&grown), &grown));
        // other pieces: send
        assert!(region_differs(Some(&grown), &rest));
        assert!(region_differs(Some(&rest), &grown));
        // an empty region is a region too: it is sent the first time
        assert!(region_differs(None, &[]));
        assert!(!region_differs(Some(&[]), &[]));
    }

    fn prefs(reserve: bool, city: &str) -> Prefs {
        Prefs { reserve, maximized_backdrop: Default::default(), backdrop_always: false, position: rf_win::dock::layout::DockEdge::Bottom, city: city.into(), location: false, size: Default::default(), all_monitors: true, apps_where: crate::settings::DockAppsWhere::All, pins_left: false, apps_left: false, side_tall: false, side_same: true, side_size: 100, status: Default::default(), search: Default::default(), start_main_only: false, autohide: false, theme: Default::default(), opaque: false, opacity_pct: 38, adaptive_tone: true, radius: 24, layout_mode: Default::default(), edge_panel: Default::default(), top_pill: Default::default(), motion: Default::default() }
    }

    #[test]
    fn auto_hides_slide_moves_past_the_edge_and_turns_round_where_it_is() {
        let screen = Rect::new(0, 0, 2560, 1440);
        let wins = [(1, Rect::new(10, 1347, 300, 1430)), (2, Rect::new(900, 1393, 1600, 1436))];
        // all the way: the highest window's top reaches the screen's bottom edge
        assert_eq!(slide_offset(DockEdge::Bottom, screen, &wins, 1.0), (0, 93));
        assert_eq!(slide_offset(DockEdge::Bottom, screen, &wins, 0.0), (0, 0));
        assert_eq!(slide_offset(DockEdge::Right, screen, &wins, 1.0), (2550, 0));
        // down starts slowly, up arrives slowly; each ends where the other begins
        for down in [true, false] {
            assert_eq!(slide_progress(down, 0.0), if down { 0.0 } else { 1.0 });
            assert_eq!(slide_progress(down, 1.0), if down { 1.0 } else { 0.0 });
            for p in [0.0f32, 0.3, 0.7, 1.0] {
                assert!((slide_progress(down, slide_time_at(down, p)) - p).abs() < 1e-5, "{down} {p}");
            }
        }
        assert!(slide_progress(true, 0.5) < 0.5 && slide_progress(false, 0.5) < 0.5);
    }

    #[test]
    fn auto_hide_comes_up_at_the_edge_and_goes_down_after_the_pointer_left() {
        use super::{AUTOHIDE_AFTER, autohide_decision};
        use std::time::Instant;
        let t0 = Instant::now();
        // away below the edge: the bottom edge or an open panel brings it up, anything else leaves it away
        assert_eq!(autohide_decision(true, true, true, false, true, t0, t0, AUTOHIDE_AFTER), Some(false));
        assert_eq!(autohide_decision(true, false, false, true, true, t0, t0, AUTOHIDE_AFTER), Some(false), "the Start panel opened by the Windows key");
        assert_eq!(autohide_decision(true, false, true, false, true, t0, t0 + AUTOHIDE_AFTER * 3, AUTOHIDE_AFTER), None, "over the band, not at the edge");
        // up: stays while the pointer is over it or a panel is open, goes down once the pointer has been away long enough
        assert_eq!(autohide_decision(false, false, true, false, true, t0, t0 + AUTOHIDE_AFTER * 3, AUTOHIDE_AFTER), None);
        assert_eq!(autohide_decision(false, false, false, true, true, t0, t0 + AUTOHIDE_AFTER * 3, AUTOHIDE_AFTER), None);
        assert_eq!(autohide_decision(false, false, false, false, true, t0, t0 + AUTOHIDE_AFTER / 2, AUTOHIDE_AFTER), None);
        assert_eq!(autohide_decision(false, false, false, false, true, t0, t0 + AUTOHIDE_AFTER, AUTOHIDE_AFTER), Some(true));
        // the wait set to "at once" (Settings › Dock): down as soon as the pointer is away
        assert_eq!(autohide_decision(false, false, false, false, true, t0, t0, Duration::ZERO), Some(true));
        // hiding only for windows: nothing over the dock keeps it up, and the last window there going brings it back
        assert_eq!(autohide_decision(false, false, false, false, false, t0, t0 + AUTOHIDE_AFTER * 3, AUTOHIDE_AFTER), None, "nothing covers it");
        assert_eq!(autohide_decision(true, false, false, false, false, t0, t0, AUTOHIDE_AFTER), Some(false), "the window was closed or minimised");
        // and with the setting on it reserves no band
        let mut p = prefs(true, "");
        assert!(p.reserves());
        p.autohide = true;
        assert!(!p.reserves());
    }

    #[test]
    fn preferences_come_from_the_settings_trimmed() {
        let s = Settings { dock_reserve: false, dock_weather_city: "  Erzincan ".into(), ..Default::default() };
        assert_eq!(Prefs::of(&s), prefs(false, "Erzincan"));
        let d = Prefs::of(&Settings::default());
        assert!(d.reserve);
        assert!(d.city.is_empty());
    }

    #[test]
    fn the_switch_for_the_position_changes_the_weather_source_like_the_city_does() {
        let base = prefs(true, "Ankara");
        let located = Prefs { location: true, ..base.clone() };
        assert_eq!(changes(&base, &located), Changes { reserve: false, city: true, size: false, monitors: false, apps: false, side: false, side_size: false, status: false, search: false, autohide: false, opaque: false, theme_fx: false });
        assert_eq!(changes(&located, &located), Changes { reserve: false, city: false, size: false, monitors: false, apps: false, side: false, side_size: false, status: false, search: false, autohide: false, opaque: false, theme_fx: false });
        // off by default, and the settings carry it through
        assert!(!Prefs::of(&Settings::default()).location);
        assert!(Prefs::of(&Settings { dock_weather_location: true, ..Default::default() }).location);
    }

    #[test]
    fn only_what_changed_is_applied() {
        let base = prefs(true, "Ankara");
        assert_eq!(changes(&base, &base), Changes { reserve: false, city: false, size: false, monitors: false, apps: false, side: false, side_size: false, status: false, search: false, autohide: false, opaque: false, theme_fx: false });
        assert_eq!(changes(&base, &prefs(false, "Ankara")), Changes { reserve: true, city: false, size: false, monitors: false, apps: false, side: false, side_size: false, status: false, search: false, autohide: false, opaque: false, theme_fx: false });
        assert_eq!(changes(&base, &prefs(true, "İzmir")), Changes { reserve: false, city: true, size: false, monitors: false, apps: false, side: false, side_size: false, status: false, search: false, autohide: false, opaque: false, theme_fx: false });
        assert_eq!(changes(&base, &prefs(false, "")), Changes { reserve: true, city: true, size: false, monitors: false, apps: false, side: false, side_size: false, status: false, search: false, autohide: false, opaque: false, theme_fx: false });
        let bigger = Prefs { size: crate::dock::size_pref::DockSizePref::from_permille(1200), ..base.clone() };
        assert_eq!(changes(&base, &bigger), Changes { reserve: false, city: false, size: true, monitors: false, apps: false, side: false, side_size: false, status: false, search: false, autohide: false, opaque: false, theme_fx: false });
    }

    /// What a window has before the first layout is the layout's own margins, times the dock's size factor.
    #[test]
    fn the_assumed_margins_follow_the_size() {
        use super::Insets;
        let m = Insets::assumed(Kind::Middle, 1.0);
        assert_eq!((m.margins, m.growth), ([44.0, 34.0, 44.0, 4.0], 40.0), "the default size is the dock as it was (34 above: `layout::WINDOW_HEADROOM`)");
        assert_eq!(Insets::assumed(Kind::Left, 1.0).margins, [4.0; 4]);
        let big = Insets::assumed(Kind::Middle, 1.4);
        assert!((big.margins[0] - 61.6).abs() < 1e-4 && (big.margins[1] - 47.6).abs() < 1e-4 && (big.growth - 56.0).abs() < 1e-4, "{big:?}");
    }

    #[test]
    fn a_dock_on_every_monitor_is_on_by_default_and_the_apps_are_on_every_dock() {
        let d = Prefs::of(&Settings::default());
        assert!(d.all_monitors, "on by default");
        assert_eq!(d.apps_where, crate::settings::DockAppsWhere::All);
        assert_eq!(d.apps_where.rule(), rf_win::dock::monitors::AppsWhere::Everywhere);
        assert_eq!(crate::settings::DockAppsWhere::Window.rule(), rf_win::dock::monitors::AppsWhere::WindowMonitor);
        // issue 907: everything on the main screen's dock, the windows' own screen elsewhere
        assert_eq!(crate::settings::DockAppsWhere::Main.rule_on(true), rf_win::dock::monitors::AppsWhere::Everywhere);
        assert_eq!(crate::settings::DockAppsWhere::Main.rule_on(false), rf_win::dock::monitors::AppsWhere::WindowMonitor);
        assert_eq!(crate::settings::DockAppsWhere::Window.rule_on(true), rf_win::dock::monitors::AppsWhere::WindowMonitor);
    }

    #[test]
    fn the_switch_and_the_apps_rule_are_changes_the_running_dock_acts_on() {
        let base = prefs(true, "Ankara");
        let off = Prefs { all_monitors: false, ..base.clone() };
        assert_eq!(changes(&base, &off), Changes { reserve: false, city: false, size: false, monitors: true, apps: false, side: false, side_size: false, status: false, search: false, autohide: false, opaque: false, theme_fx: false });
        let by_window = Prefs { apps_where: crate::settings::DockAppsWhere::Window, ..base.clone() };
        assert_eq!(changes(&base, &by_window), Changes { reserve: false, city: false, size: false, monitors: false, apps: true, side: false, side_size: false, status: false, search: false, autohide: false, opaque: false, theme_fx: false });
        assert_eq!(changes(&base, &base), Changes { reserve: false, city: false, size: false, monitors: false, apps: false, side: false, side_size: false, status: false, search: false, autohide: false, opaque: false, theme_fx: false });
    }

    #[test]
    fn the_side_islands_height_and_the_right_islands_buttons_are_changes_the_running_dock_acts_on() {
        let base = prefs(true, "Ankara");
        let tall = Prefs { side_tall: true, ..base.clone() };
        assert_eq!(changes(&base, &tall), Changes { reserve: false, city: false, size: false, monitors: false, apps: false, side: true, side_size: false, status: false, search: false, autohide: false, opaque: false, theme_fx: false });
        let bigger_sides = Prefs { side_size: 125, ..base.clone() };
        assert_eq!(changes(&base, &bigger_sides), Changes { reserve: false, city: false, size: false, monitors: false, apps: false, side: false, side_size: true, status: false, search: false, autohide: false, opaque: false, theme_fx: false });
        let reordered = Prefs { status: [vec!["volume".into()], Vec::new()], ..base.clone() };
        assert_eq!(changes(&base, &reordered), Changes { reserve: false, city: false, size: false, monitors: false, apps: false, side: false, side_size: false, status: true, search: false, autohide: false, opaque: false, theme_fx: false });
        let hidden = Prefs { status: [Vec::new(), vec!["security".into()]], ..base.clone() };
        assert!(changes(&base, &hidden).status);
        // off and untouched by default, and the settings carry them through
        let d = Prefs::of(&Settings::default());
        assert!(!d.side_tall && d.status == [Vec::<String>::new(), Vec::new()]);
        let s = Settings { dock_side_tall: true, dock_status_order: vec!["volume".into()], dock_status_hidden: vec!["eject".into()], ..Default::default() };
        assert_eq!((Prefs::of(&s).side_tall, Prefs::of(&s).status), (true, [vec!["volume".to_string()], vec!["eject".to_string()]]));
    }

    /// Tall side islands are the middle island's height at every moment: full, thin, and at every step between, to the pixel. The usual
    /// ones never move.
    #[test]
    fn tall_side_islands_are_as_low_as_the_middle_one_while_the_dock_is_thin() {
        use rf_win::dock::thin::{self, Squeeze};
        for unit in [1.0f32, 1.25, 1.5, 1.75, 2.0, 0.9, 1.4] {
            let full = layout::px(layout::MIDDLE_HEIGHT, unit);
            let thin_px = layout::px(layout::SIDE_HEIGHT, unit);
            assert_eq!(side_drop(true, full, unit, &Squeeze::FULL), 0, "unit {unit}");
            assert_eq!(side_drop(true, full, unit, &Squeeze::at(0.0)), full - thin_px, "the thin dock: the side islands' usual pixels, unit {unit}");
            let mut last = side_drop(true, full, unit, &Squeeze::at(0.0));
            for step in 1..=20 {
                let sq = Squeeze::at(step as f32 / 20.0);
                let drop = side_drop(true, full, unit, &sq);
                assert!(drop <= last && drop >= 0, "growing never lowers the glass: {drop} after {last}");
                // the same pixels the middle island's glass has (it rounds its height where it sets its region)
                assert_eq!(full - drop, thin::glass_height_px(&sq, unit, full as f32).round() as i32);
                last = drop;
            }
            assert_eq!(last, 0);
            for g in [0.0, 0.3, 1.0] {
                assert_eq!(side_drop(false, thin_px, unit, &Squeeze::at(g)), 0, "the usual side islands stay where they are");
            }
        }
    }

    #[test]
    fn band_thickness_and_side_drop_protect_enlarged_side_islands() {
        use rf_win::dock::thin::Squeeze;
        // default equal scales: matches the standard dock band (80 px at 100%, 56 px thin)
        assert_eq!(super::band_thickness_for(1.0, 1.0, false, false), 80);
        assert_eq!(super::band_thickness_for(1.0, 1.0, false, true), 56);
        assert_eq!(super::band_thickness_for(1.0, 1.0, true, false), 80);
        // smaller middle (75%: 60 px band) with larger side islands on bottom (150%: 72 px glass + 6 px margins = 78 px)
        assert_eq!(super::band_thickness_for(0.75, 1.5, false, false), 78);
        assert_eq!(super::band_thickness_for(0.75, 1.5, false, true), 78);
        // vertical right-edge dock at 75% middle with 125% side islands (90 px column + 6 px margins = 96 px; 66 px when thin)
        assert_eq!(super::band_thickness_for(0.75, 1.25, true, false), 96);
        assert_eq!(super::band_thickness_for(0.75, 1.25, true, true), 66);
        // tall side islands at 125% (60 px own height) inside a 100% middle dock (72 px full, 48 px thin):
        // going thin stops at 60 px so the enlarged side contents are never clipped
        let drop = super::side_drop_for(true, 72, 1.0, 1.25, &Squeeze::at(0.0));
        assert_eq!(72 - drop, 60);
    }

    /// A window snapped to a third of the screen beside the middle island does not lie under the usual dock; it does lie under a tall
    /// side island, so with tall side islands it makes the dock thin like any window under the full glass.
    #[test]
    fn with_tall_side_islands_a_window_beside_the_middle_island_is_under_the_full_glass_too() {
        use rf_win::dock::thin::docked_under;
        let work = Rect::new(0, 0, 2560, 1392);
        let widths = Widths { left: 330.0, middle: 600.0, right: 280.0 };
        let usual = layout::islands(work, 1.0, widths);
        let tall = layout::islands_with(work, 1.0, widths, layout::side_height(true));
        let left_third = Rect::new(0, 0, 853, 1392);
        assert!(!docked_under(left_third, work.bottom, super::full_glass_span(&usual, false), 12), "beside the usual dock: nothing lies on it");
        assert!(docked_under(left_third, work.bottom, super::full_glass_span(&tall, true), 12), "the tall left island would lie on its lowest rows");
        let span = super::full_glass_span(&tall, true);
        assert_eq!((span.left, span.right, span.top, span.bottom), (tall.left.left, tall.right.right, tall.middle.top, tall.middle.bottom));
        assert_eq!(super::full_glass_span(&tall, false), tall.middle);
    }

    #[test]
    fn a_lowered_glass_keeps_its_bottom_edge_and_never_turns_inside_out() {
        assert_eq!(lowered([4.0, 4.0, 300.0, 72.0], 0), [4.0, 4.0, 300.0, 72.0]);
        assert_eq!(lowered([4.0, 4.0, 300.0, 72.0], 24), [4.0, 28.0, 300.0, 48.0]);
        assert_eq!(lowered([4.0, 4.0, 300.0, 72.0], 500), [4.0, 76.0, 300.0, 0.0]);
        assert_eq!(lowered([4.0, 4.0, 300.0, 72.0], -3), [4.0, 4.0, 300.0, 72.0]);
        let r = Rect::new(10, 900, 310, 972);
        assert_eq!(lowered_rect(r, 24), Rect::new(10, 924, 310, 972));
        assert_eq!(lowered_rect(r, 0), r);
        assert_eq!(lowered_rect(r, 999).top, r.bottom);
    }

    #[test]
    fn a_layout_change_puts_away_the_panel_of_the_dock_that_moved_and_no_other() {
        let second = MonId(1);
        let third = MonId(2);
        // a panel on the home dock: only a change of the primary monitor moves it
        assert!(panel_is_hit(MonId::HOME, true, &[]));
        assert!(!panel_is_hit(MonId::HOME, false, &[second]), "another monitor's change leaves the home dock's panel where it is");
        // a panel on a secondary dock: only a change of its own monitor
        assert!(panel_is_hit(second, false, &[second]));
        assert!(!panel_is_hit(second, true, &[third]), "the primary monitor's change leaves a panel on the second monitor");
        assert!(!panel_is_hit(second, false, &[]));
    }

    #[test]
    fn the_home_dock_is_number_zero_and_is_the_only_one_that_is() {
        use super::MonId;
        assert!(MonId::HOME.is_home());
        assert!(!MonId(1).is_home());
        assert_eq!(MonId::HOME, MonId(0));
    }

    /// A secondary dock's islands are laid out by the same pure functions from its monitor's rectangle: on the user's portrait monitor
    /// (1440 x 2560 at 100 %, to the right of the primary one and 618 px above its top edge) the three islands stand on its bottom and
    /// inside it, and no window reaches into the neighbour.
    #[test]
    fn a_secondary_monitors_islands_stand_on_its_own_bottom_inside_it() {
        use rf_win::dock::monitors::Search;
        let monitor = Rect::new(2560, -618, 4000, 1942);
        let work = monitor;
        let widths = Widths { left: crate::dock::plan::left_width_secondary(Search::Field), middle: 600.0, right: crate::dock::plan::right_width_secondary(80.0, true) };
        let g = geo(monitor, work, 1.0);
        let islands = layout::islands(work, 1.0, widths);
        assert_eq!(islands.left.bottom, 1942 - 4, "4 px above the monitor's bottom edge");
        assert_eq!(islands.left.left, 2560 + 12);
        assert_eq!(islands.right.right, 4000 - 12);
        let placements = layout::placements(&islands, monitor, 1.0, false);
        for p in [placements.left, placements.middle, placements.right] {
            assert!(monitor.covers(&p.window), "a window reaches into the next monitor: {p:?}");
            assert!(p.window.covers(&p.glass));
        }
        // and the primary monitor's layout is not the secondary's: they are worked out apart, each from its own rectangle
        let primary = Rect::new(0, 0, 2560, 1440);
        let home = geo(primary, primary, 1.0);
        assert_eq!(home.glass(Kind::Left).left, 12);
        assert_eq!(g.glass(Kind::Left).left, 2560 + 12);
    }

    #[test]
    fn a_new_modification_time_means_read_again() {
        let t = UNIX_EPOCH + Duration::from_secs(100);
        assert!(!file_changed(Some(t), Some(t)));
        assert!(file_changed(Some(t), Some(t + Duration::from_secs(1))));
        assert!(file_changed(None, Some(t)), "the file appeared");
        assert!(file_changed(Some(t), None), "the file went");
        assert!(!file_changed(None, None));
    }

    /// The layout of a monitor of `monitor` px whose work area ends `taskbar` px above its bottom, as the host works it out.
    fn geo(monitor: Rect, work: Rect, scale: f32) -> Geo {
        let widths = Widths { left: 330.0, middle: 600.0, right: 280.0 };
        let islands = layout::islands(work, scale, widths);
        Geo { scale, unit: scale, side_unit: scale, islands, placements: layout::placements(&islands, monitor, scale, false), growth_px: layout::growth_room(&islands, scale), area_width: work.width() }
    }

    /// The Start panel (its real size, `START_SIZE`: 642 x 720) over the left island and the control centre (360 x 400) over the right one, placed from the glass.
    fn panels(g: &Geo, work: Rect) -> (Rect, Rect) {
        (
            panel_geo::place(g.glass(Kind::Left), crate::dock::panel::START_SIZE, g.scale, Side::Left, work),
            panel_geo::place(g.glass(Kind::Right), (360.0, 400.0), g.scale, Side::Right, work),
        )
    }

    /// The islands' windows are larger than their glass. A panel opens 8 px above the GLASS and lines up with its edge; placed from
    /// the window's rectangle it would sit 4 px too low and 4 px out to the side, over the invisible margin.
    #[test]
    fn a_panel_is_placed_from_the_glass_and_not_from_the_larger_window_at_100_percent() {
        let (monitor, work) = (Rect::new(0, 0, 1920, 1080), Rect::new(0, 0, 1920, 1032));
        let g = geo(monitor, work, 1.0);
        assert_eq!(g.glass(Kind::Left), Rect::new(12, 980, 342, 1028));
        assert_eq!(g.placement(Kind::Left).window, Rect::new(8, 976, 346, 1032), "the window is 4 px larger on every side");
        let (start, cc) = panels(&g, work);
        // 8 px above the glass's top edge (980), lined up with its left edge (12)
        assert_eq!(start, Rect::new(12, 412, 772, 972));
        assert_eq!(start.bottom, g.glass(Kind::Left).top - 8);
        // 8 px above the right glass (top 980), its right edge (1908)
        assert_eq!(g.glass(Kind::Right), Rect::new(1628, 980, 1908, 1028));
        assert_eq!(cc, Rect::new(1548, 572, 1908, 972));
        // from the windows' rectangles the numbers would be wrong
        let wrong = panel_geo::place(g.placement(Kind::Left).window, crate::dock::panel::START_SIZE, 1.0, Side::Left, work);
        assert_ne!(wrong, start);
        assert_eq!((wrong.left, wrong.bottom), (8, 968));
    }

    #[test]
    fn a_panel_is_placed_from_the_glass_and_not_from_the_larger_window_at_150_percent() {
        let (monitor, work) = (Rect::new(0, 0, 2880, 1620), Rect::new(0, 0, 2880, 1548));
        let g = geo(monitor, work, 1.5);
        assert_eq!(g.glass(Kind::Left), Rect::new(18, 1470, 513, 1542));
        assert_eq!(g.placement(Kind::Left).window, Rect::new(12, 1464, 519, 1548), "the window is 6 px (4 logical) larger on every side");
        let (start, cc) = panels(&g, work);
        // 12 px (8 logical) above the glass, 1140 x 840 (760 x 560 logical)
        assert_eq!(start, Rect::new(18, 618, 1158, 1458));
        assert_eq!(start.bottom, g.glass(Kind::Left).top - 12);
        assert_eq!(g.glass(Kind::Right), Rect::new(2442, 1470, 2862, 1542));
        assert_eq!(cc, Rect::new(2322, 858, 2862, 1458));
        assert_eq!(cc.right, g.glass(Kind::Right).right, "lined up with the glass's right edge");
        let wrong = panel_geo::place(g.placement(Kind::Right).window, (360.0, 400.0), 1.5, Side::Right, work);
        assert_ne!(wrong, cc);
    }

    /// A 2560 x 1440 monitor at 100 %: with the 48 px taskbar (work area 1392 high) and with an auto-hiding one (the work area is the
    /// whole monitor, so the glass floats 4 px above the screen's edge and the window's lower margin is 4 px, not more).
    #[test]
    fn a_panel_is_placed_from_the_glass_on_a_2560_by_1440_monitor() {
        let monitor = Rect::new(0, 0, 2560, 1440);
        let work = Rect::new(0, 0, 2560, 1392);
        let g = geo(monitor, work, 1.0);
        assert_eq!(g.glass(Kind::Left), Rect::new(12, 1340, 342, 1388));
        assert_eq!(g.placement(Kind::Left).window, Rect::new(8, 1336, 346, 1392));
        let (start, cc) = panels(&g, work);
        // 8 px above the glass's top (1340), lined up with its left edge (12)
        assert_eq!(start, Rect::new(12, 772, 772, 1332));
        assert_eq!(g.glass(Kind::Right), Rect::new(2268, 1340, 2548, 1388));
        assert_eq!(cc, Rect::new(2188, 932, 2548, 1332), "lined up with the right glass's right edge");

        let g = geo(monitor, monitor, 1.0);
        assert_eq!(g.glass(Kind::Left), Rect::new(12, 1388, 342, 1436));
        assert_eq!(g.placement(Kind::Left).window, Rect::new(8, 1384, 346, 1440));
        let (start, cc) = panels(&g, monitor);
        assert_eq!(start, Rect::new(12, 820, 772, 1380));
        assert_eq!(cc, Rect::new(2188, 980, 2548, 1380));
    }

    /// The click on an island's own button is not "outside" the panel: the glass is what is kept, and the rest of the window (a margin that
    /// the window region lets the pointer through) is another program's.
    #[test]
    fn a_click_on_the_glass_is_the_islands_own_and_one_on_its_margin_is_outside() {
        let (monitor, work) = (Rect::new(0, 0, 1920, 1080), Rect::new(0, 0, 1920, 1032));
        let g = geo(monitor, work, 1.0);
        let (start, _) = panels(&g, work);
        let keep = g.glass(Kind::Left);
        let outside = |x, y| panel_geo::outside_click(false, true, (x, y), start, keep);
        assert!(!outside(100, 1000), "on the logo or the field: the island's button toggles the panel itself");
        assert!(outside(9, 1000), "on the margin, outside the glass (the window is there, the glass is not)");
        assert!(outside(1500, 100), "elsewhere");
        assert!(!outside(300, 510), "on the panel");
    }

    #[test]
    fn edge_panel_stays_hot_while_cursor_rests_on_handle_or_screen_edge() {
        let mon = Rect::new(0, 0, 1920, 1080);
        let handle = Rect::new(1916, 200, 1920, 880);
        let panel = Rect::new(1820, 340, 1892, 740);
        // Resting at top of handle (above expanded panel) must stay hot when open -> no shivering!
        assert!(super::edge_panel_hot(1919, 210, mon, handle, panel, false, true, None));
        // Resting at physical right screen edge (behind floating panel gap) must stay hot when open.
        assert!(super::edge_panel_hot(1919, 500, mon, handle, panel, false, true, None));
        // Moving well away from both handle and panel closes it.
        assert!(!super::edge_panel_hot(1500, 500, mon, handle, panel, false, true, None));
    }

    #[test]
    fn easybar_inherits_and_overrides_every_dock_theme_and_surface() {
        use crate::settings::{DockLayoutMode, Settings, ThemePref};
        let mut s = Settings::default();
        s.dock_layout_mode = DockLayoutMode::EdgeAndTopPill;
        s.dock_top_pill.menu_bar_mode = true;
        s.dock_theme = ThemePref::Translucent;
        s.dock_opaque = false;
        s.translucent_opacity = 0.55;

        // Follow Shell inherits Translucent live glass & 0.55 opacity
        let p = super::Prefs::of(&s);
        assert_eq!(p.bar_theme(), ThemePref::Translucent);
        assert!(p.menu_bar_uses_glass());
        assert!(!p.right_is_plain());
        assert!((p.bar_opacity() - 0.55).abs() < 0.02);

        // Explicit Solid System/Dark override keeps EasyBar independent of Translucent Dock
        s.dock_top_pill.menu_bar_theme = Some(ThemePref::Dark);
        s.dock_top_pill.bar_opaque = Some(true);
        let p2 = super::Prefs::of(&s);
        assert_eq!(p2.bar_theme(), ThemePref::Dark);
        assert!(!p2.menu_bar_uses_glass());
        assert!(p2.right_is_plain());
        assert!(!p2.is_emperor());

        // Independent Emperor override on EasyBar does not contaminate Dock's look
        s.dock_top_pill.menu_bar_theme = Some(ThemePref::EmperorDark);
        let p3 = super::Prefs::of(&s);
        assert!(p3.bar_is_emperor());
        assert!(p3.bar_is_emperor_dark());
        assert!(!p3.is_emperor());
        assert!(p3.right_is_plain());
    }
}

#[cfg(test)]
mod reload_tests {
    use super::same_but_widgets;
    use crate::settings::Settings;

    #[test]
    fn a_setting_without_a_change_flag_is_still_a_change() {
        let base = Settings::default();
        assert!(same_but_widgets(&base, &base.clone()));
        for changed in [
            Settings { dock_clock_seconds: true, ..base.clone() },
            Settings { dock_hide_recycle_bin: true, ..base.clone() },
            Settings { dock_show_desktop: !base.dock_show_desktop, ..base.clone() },
            Settings { dock_compact_when_thin: !base.dock_compact_when_thin, ..base.clone() },
        ] {
            assert!(!same_but_widgets(&base, &changed));
        }
    }
}
