//! The later widgets (plan 7.10 to 7.17): Now Playing, Up next, System, To do, Quick controls, Focus timer, Network, Storage and
//! Photo. A widget reads its data only while it is shown, so an unused one costs nothing.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use chrono::{Datelike as _, Timelike as _};
use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::calendar;
use rf_win::sysstatus::media::Transport;
use rf_win::sysstatus::radio;
use rf_win::sysstatus::toggles::{self, PowerMode};

use super::mac_widgets::{MacWidgetFeed, WidgetSurface, caption, name, widget_surface};
use crate::settings::{MacWidgetId, WidgetSize};
use crate::t;

/// A picture ready to be drawn; two are the same when their numbers are.
#[derive(Clone)]
pub struct Picture {
    id: u64,
    image: Arc<RenderImage>,
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Picture {
    fn new(width: u32, height: u32, bgra: Vec<u8>) -> Option<Picture> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let buf = image::RgbaImage::from_raw(width, height, bgra)?;
        Some(Picture { id: NEXT.fetch_add(1, Ordering::Relaxed), image: Arc::new(RenderImage::new(vec![image::Frame::new(buf)])) })
    }
}

/// An event of the Up next card, written out.
#[derive(Clone, PartialEq)]
pub struct Upcoming {
    pub when: String,
    pub title: String,
    pub detail: String,
    /// The first one: it takes the accent colour.
    pub next: bool,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum CalendarState {
    #[default]
    NotSet,
    Broken,
    Read,
}

#[derive(Clone, Copy, PartialEq)]
pub struct SystemNow {
    pub cpu: u8,
    pub ram: u8,
    pub gpu: u8,
    pub uptime_mins: u64,
}

#[derive(Clone, Default, PartialEq)]
pub struct NetNow {
    pub down: u64,
    pub up: u64,
    /// Download rates of the latest readings, oldest first.
    pub history: Vec<u64>,
}

/// What the later widgets show that is read in the background.
#[derive(Clone, Default)]
pub struct MoreBg {
    pub calendar: CalendarState,
    pub upcoming: Vec<Upcoming>,
    /// `(line of the note, ticked, text)`
    pub tasks: Vec<(usize, bool, String)>,
    pub system: Option<SystemNow>,
    pub net: NetNow,
    /// `(letter, total bytes, free bytes)`
    pub drives: Vec<(char, u64, u64)>,
    pub wifi: Option<radio::Power>,
    pub bluetooth: Option<radio::Power>,
    pub power_mode: Option<PowerMode>,
    pub photo: Option<Picture>,
}

/// The track of the Now Playing card.
#[derive(Clone, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_toggle: bool,
    pub can_previous: bool,
    pub can_next: bool,
    pub position_s: u64,
    pub length_s: u64,
    pub cover: Option<Picture>,
}

/// The later widgets' part of a [`MacWidgetFeed`]: the background reading, and what the dock already holds (taken at every draw).
#[derive(Clone, Default)]
pub struct MoreFeed {
    pub bg: MoreBg,
    pub track: Option<Track>,
    /// `(seconds left, seconds of a whole run, running)`
    pub timer: (u64, u64, bool),
    pub dnd: bool,
    pub wifi_name: String,
}

/// Whether the widget `id` draws something else from `new` than from `old`.
pub fn differs(new: &MoreFeed, old: &MoreFeed, id: MacWidgetId) -> bool {
    let (a, b) = (&new.bg, &old.bg);
    match id {
        MacWidgetId::NowPlaying => new.track != old.track,
        MacWidgetId::UpNext => a.calendar != b.calendar || a.upcoming != b.upcoming,
        MacWidgetId::System => a.system != b.system,
        MacWidgetId::ToDo => a.tasks != b.tasks,
        MacWidgetId::QuickControls => (a.wifi, a.bluetooth, a.power_mode, new.dnd, &new.wifi_name) != (b.wifi, b.bluetooth, b.power_mode, old.dnd, &old.wifi_name),
        MacWidgetId::FocusTimer => new.timer != old.timer,
        MacWidgetId::Network => a.net != b.net || new.wifi_name != old.wifi_name,
        MacWidgetId::Storage => a.drives != b.drives,
        MacWidgetId::Photo => a.photo != b.photo,
        _ => false,
    }
}

/// Which readings the shown widgets ask for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MoreNeed {
    pub events: bool,
    pub tasks: bool,
    pub system: bool,
    pub net: bool,
    pub drives: bool,
    pub radios: bool,
    /// The photo's path and the size it is shown at, device px.
    pub photo: Option<(String, u32, u32)>,
}

impl MoreNeed {
    pub fn of(shown: impl Fn(MacWidgetId) -> bool, photo_path: &str, photo_size: WidgetSize) -> Self {
        let (w, h) = photo_size.px();
        Self {
            events: shown(MacWidgetId::UpNext),
            tasks: shown(MacWidgetId::ToDo),
            system: shown(MacWidgetId::System),
            net: shown(MacWidgetId::Network),
            drives: shown(MacWidgetId::Storage),
            radios: shown(MacWidgetId::QuickControls),
            // (twice the logical size: sharp up to 200 % scaling, and still a small picture)
            photo: (shown(MacWidgetId::Photo) && !photo_path.is_empty()).then(|| (photo_path.to_string(), (w * 2.0) as u32, (h * 2.0) as u32)),
        }
    }
}

/// Reads what is asked for. Off the UI thread: files, drives and radios can take a while.
pub fn read_bg(need: &MoreNeed) -> MoreBg {
    let mut bg = MoreBg::default();
    if need.events {
        (bg.calendar, bg.upcoming) = read_events();
    }
    if need.tasks {
        bg.tasks = super::quick_note::tasks();
    }
    if need.system || need.net {
        (bg.system, bg.net) = read_system();
    }
    if need.drives {
        bg.drives = read_drives();
    }
    if need.radios {
        (bg.wifi, bg.bluetooth, bg.power_mode) = read_radios();
    }
    if let Some((path, w, h)) = &need.photo {
        bg.photo = photo(path, *w, *h);
    }
    bg
}

fn read_events() -> (CalendarState, Vec<Upcoming>) {
    if !super::cal_feed::has_feed() {
        return (CalendarState::NotSet, Vec::new());
    }
    let now = chrono::Local::now().naive_local();
    let date = |d: chrono::NaiveDate| calendar::Date::new(d.year(), d.month() as u8, d.day() as u8);
    let (Some(from), Some(to)) = (date(now.date()), date(now.date() + chrono::Days::new(7))) else { return (CalendarState::Read, Vec::new()) };
    let h24 = rf_win::dock::clock::system_formats().time.contains('H');
    let events = upcoming(super::cal_feed::events(from, to), now, h24);
    let state = if events.is_empty() && super::cal_feed::broken() { CalendarState::Broken } else { CalendarState::Read };
    (state, events)
}

/// The events still to come (one that began less than a quarter of an hour ago counts as now), soonest first.
fn upcoming(mut all: Vec<rf_core::ical::Occurrence>, now: chrono::NaiveDateTime, h24: bool) -> Vec<Upcoming> {
    let today = now.date();
    let began = |o: &rf_core::ical::Occurrence| o.time.map(|t| (now - o.day.and_time(t)).num_minutes());
    all.retain(|o| o.day > today || (o.day == today && began(o).is_none_or(|ago| ago < 15)));
    all.sort_by_key(|o| (o.day, o.time));
    let clock = |t: chrono::NaiveTime| {
        if h24 {
            format!("{}:{:02}", t.hour(), t.minute())
        } else {
            format!("{}:{:02} {}", (t.hour() + 11) % 12 + 1, t.minute(), if t.hour() < 12 { "AM" } else { "PM" })
        }
    };
    all.into_iter()
        .take(8)
        .enumerate()
        .map(|(i, o)| {
            let when = if o.day == today {
                match o.time {
                    None => t!("Bugün").to_string(),
                    Some(t) => match (o.day.and_time(t) - now).num_seconds() {
                        ..=0 => t!("Şimdi").to_string(),
                        s if s <= 3600 => t!("{n} dk sonra").replace("{n}", &(s as u64).div_ceil(60).to_string()),
                        _ => clock(t),
                    },
                }
            } else if today.succ_opt() == Some(o.day) {
                t!("Yarın").to_string()
            } else {
                let wd = o.day.weekday().num_days_from_monday() as u8;
                calendar::day_short(wd, super::cal_view::lang()).to_string()
            };
            let time = match o.time {
                None => Some(t!("Tüm gün").to_string()),
                // (today's time is already in the left column, except where that says how soon it is)
                Some(t) if o.day != today || when != clock(t) => Some(clock(t)),
                Some(_) => None,
            };
            let place = (!o.location.trim().is_empty()).then(|| o.location.trim().to_string());
            let detail = [time, place].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            Upcoming { when, title: o.summary, detail, next: i == 0 }
        })
        .collect()
}

/// How many network readings the graph holds.
const HISTORY: usize = 40;

fn read_system() -> (Option<SystemNow>, NetNow) {
    static STATE: Mutex<Option<(rf_win::dock::sysmon::Sampler, Vec<u64>)>> = Mutex::new(None);
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let (sampler, history) = g.get_or_insert_with(|| (rf_win::dock::sysmon::Sampler::new(), Vec::new()));
    // (no discrete GPU wake, no processes, no temperatures: a widget must stay cheap)
    let s = sampler.sample_masked(rf_win::dock::sysmon::SampleMask {
        want_dgpu: false,
        procs: false,
        net_disk_pdh: true,
        gpu_vram: false,
        disk_space: false,
        thermals: false,
        battery_detail: false,
        nvme_temp: false,
        ext_sensors: false,
        fps: false,
    });
    history.push(s.net_down_bps);
    if history.len() > HISTORY {
        history.remove(0);
    }
    let system = SystemNow { cpu: s.cpu_pct, ram: s.ram_pct, gpu: s.gpu_util_pct.unwrap_or(s.gpu_pct), uptime_mins: s.uptime_secs / 60 };
    (Some(system), NetNow { down: s.net_down_bps, up: s.net_up_bps, history: history.clone() })
}

fn read_drives() -> Vec<(char, u64, u64)> {
    static CACHE: Mutex<Option<(Instant, Vec<(char, u64, u64)>)>> = Mutex::new(None);
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, drives)) = g.as_ref()
        && at.elapsed() < Duration::from_secs(60)
    {
        return drives.clone();
    }
    let drives: Vec<_> = rf_win::drives::visible_drives()
        .into_iter()
        .filter(|d| d.kind == rf_win::drives::DriveKind::Fixed && d.total > 0)
        .map(|d| (d.letter, d.total, d.free))
        .collect();
    *g = Some((Instant::now(), drives.clone()));
    drives
}

type Radios = (Option<radio::Power>, Option<radio::Power>, Option<PowerMode>);
static RADIOS: Mutex<Option<(Instant, Radios)>> = Mutex::new(None);

fn read_radios() -> Radios {
    let mut g = RADIOS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, radios)) = *g
        && at.elapsed() < Duration::from_secs(8)
    {
        return radios;
    }
    let radios = (radio::read_once(radio::Kind::WiFi), radio::read_once(radio::Kind::Bluetooth), toggles::power_status().mode);
    *g = Some((Instant::now(), radios));
    radios
}

fn forget_radios() {
    *RADIOS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The photo cut to fill `w` x `h`, read again only when the file or the size changes.
fn photo(path: &str, w: u32, h: u32) -> Option<Picture> {
    static CACHE: Mutex<Option<(String, u32, u32, SystemTime, Picture)>> = Mutex::new(None);
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((p, pw, ph, at, picture)) = g.as_ref()
        && (p.as_str(), *pw, *ph, *at) == (path, w, h, modified)
    {
        return Some(picture.clone());
    }
    let mut pixels = read_upright(path)?.resize_to_fill(w, h, image::imageops::FilterType::Triangle).into_rgba8();
    // (GPUI draws BGRA)
    pixels.pixels_mut().for_each(|p| p.0.swap(0, 2));
    let (pw, ph) = pixels.dimensions();
    let picture = Picture::new(pw, ph, pixels.into_raw())?;
    *g = Some((path.to_string(), w, h, modified, picture.clone()));
    Some(picture)
}

/// The picture of a file, turned the way the camera held it.
fn read_upright(path: &str) -> Option<image::DynamicImage> {
    use image::ImageDecoder as _;
    let mut decoder = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(o) = orientation {
        picture.apply_orientation(o);
    }
    Some(picture)
}

/// The pictures last drawn: GPUI keeps an uploaded picture until it is told to drop it.
#[derive(Default)]
struct Drawn {
    cover: Option<(u64, Picture)>,
    photo: Option<Picture>,
}
impl Global for Drawn {}

/// Takes what the dock already holds into the feed: the track, the focus timer, Do Not Disturb and the network's name. Called at
/// every draw, so a widget follows them without waiting for the next background reading.
pub fn live(feed: &mut MoreFeed, cx: &mut App) {
    feed.timer = super::cal_view::focus_state();
    feed.dnd = super::right::is_dnd();
    let sys = cx.try_global::<super::sysstate::SysState>();
    feed.wifi_name = sys
        .and_then(|s| s.network.as_ref())
        .map(|n| match &n.link {
            rf_win::sysstatus::network::Link::WiFi { name, .. } => name.clone(),
            rf_win::sysstatus::network::Link::Ethernet => "Ethernet".to_string(),
            rf_win::sysstatus::network::Link::Cellular => "Cellular".to_string(),
            _ => String::new(),
        })
        .unwrap_or_default();
    let session = sys.and_then(|s| s.media.as_ref()).and_then(|m| Some((m.session.clone()?, m.timeline))).filter(|(s, _)| !s.title.trim().is_empty());

    if !cx.has_global::<Drawn>() {
        cx.set_global(Drawn::default());
    }
    let photo = feed.bg.photo.clone();
    if let Some(photo) = photo
        && cx.global::<Drawn>().photo.as_ref() != Some(&photo)
    {
        let old = cx.global_mut::<Drawn>().photo.replace(photo);
        super::now_playing::release_art(old.map(|p| (p.id, p.image)), cx);
    }

    feed.track = session.map(|(s, timeline)| {
        let cover = s.artwork.as_ref().and_then(|a| {
            if let Some((art, picture)) = cx.global::<Drawn>().cover.as_ref()
                && *art == a.id
            {
                return Some(picture.clone());
            }
            let picture = Picture::new(a.size, a.size, a.bgra.clone())?;
            let old = cx.global_mut::<Drawn>().cover.replace((a.id, picture.clone()));
            super::now_playing::release_art(old.map(|(_, p)| (p.id, p.image)), cx);
            Some(picture)
        });
        let (position_s, length_s) = timeline.map_or((0, 0), |t| (t.position_at(Instant::now(), s.playing) / 1000, t.duration_ms / 1000));
        Track {
            title: s.title,
            artist: s.artist,
            playing: s.playing,
            can_toggle: s.can_toggle,
            can_previous: s.can_previous,
            can_next: s.can_next,
            position_s,
            length_s,
            cover,
        }
    });
}

// ------------------------------------------------------------------ actions

/// A press on a part of a card: it does its own thing, and the card neither moves nor opens its panel.
fn press(act: impl Fn(&mut App) + 'static) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    move |_, _, cx| {
        cx.stop_propagation();
        act(cx);
    }
}

/// Runs `work` off the UI thread, says so if it failed, and reads the cards again.
fn switch(failure: &'static str, work: impl FnOnce() -> Result<(), String> + Send + 'static, cx: &mut App) {
    cx.spawn(async move |cx| {
        let result = cx.background_executor().spawn(async move { work() }).await;
        cx.update(|cx| {
            forget_radios();
            if let Err(e) = result {
                super::osd::failed(failure, e);
            }
            super::widgets::poke(cx);
        });
    })
    .detach();
}

fn switch_radio(kind: radio::Kind, now: radio::Power, cx: &mut App) {
    let Some(on) = radio::toggled(now) else { return };
    let failure = match kind {
        radio::Kind::WiFi => t!("Wi-Fi değiştirilemedi"),
        radio::Kind::Bluetooth => t!("Bluetooth değiştirilemedi"),
    };
    switch(failure, move || radio::set_blocking(kind, on), cx);
}

fn switch_power_mode(now: PowerMode, cx: &mut App) {
    let next = toggles::next_mode(now);
    switch(t!("Güç modu değiştirilemedi"), move || if toggles::set_power_mode(next) { Ok(()) } else { Err("powrprof".to_string()) }, cx);
}

fn switch_dnd(cx: &mut App) {
    let next = !super::right::is_dnd();
    super::right::set_dnd(next);
    crate::settings::update(cx, |st| st.dock_dnd = next);
    super::osd::show(super::osd::OsdKind::Toggle(L::BellOff, "Do Not Disturb", next));
    cx.refresh_windows();
    super::widgets::poke(cx);
}

/// Asks for a picture (on a thread of its own, the dock keeps running) and keeps its path.
pub fn choose_photo(cx: &mut App) {
    let (tx, rx) = futures::channel::oneshot::channel();
    let title = t!("Fotoğraf seç");
    rf_win::sta::run(move |owner| {
        let filters = [("Images", "*.jpg;*.jpeg;*.png;*.webp;*.bmp;*.gif;*.tif;*.tiff")];
        let _ = tx.send(rf_win::dialogs::pick(owner, title, rf_win::dialogs::Pick::File { filters: &filters }));
    });
    cx.spawn(async move |cx| {
        let Ok(Some(path)) = rx.await else { return };
        cx.update(|cx| {
            let path = path.to_string_lossy().into_owned();
            crate::settings::update(cx, |st| st.dock_widget_photo = path);
            super::widgets::poke(cx);
        });
    })
    .detach();
}

/// Opens a file or an address as Explorer would.
fn open(what: String) {
    std::thread::spawn(move || {
        let path = std::path::PathBuf::from(&what);
        super::actions::report_open(rf_win::sta::call(Duration::from_secs(15), move || rf_win::shell::open(&path)), &what);
    });
}

/// A click on one of these cards, away from its own buttons.
pub fn clicked(id: MacWidgetId, cx: &mut App) {
    let home = super::host::MonId::HOME;
    match id {
        MacWidgetId::NowPlaying => super::now_playing::toggle(home, cx),
        MacWidgetId::UpNext => super::panel::toggle_calendar_on(home, cx),
        MacWidgetId::System | MacWidgetId::Network => super::sysmon_panel::open_tab(home, super::sysmon_panel::Tab::Combined, cx),
        MacWidgetId::ToDo => super::quick_note::toggle(home, cx),
        MacWidgetId::QuickControls => super::panel::toggle_control_centre_on(home, cx),
        MacWidgetId::FocusTimer => {
            super::cal_view::focus_toggle(cx);
            super::widgets::poke(cx);
        }
        MacWidgetId::Storage => open("ms-settings:storagesense".to_string()),
        MacWidgetId::Photo => {
            let path = cx.try_global::<crate::settings::Settings>().map(|s| s.dock_widget_photo.clone()).unwrap_or_default();
            if path.is_empty() || !std::path::Path::new(&path).exists() { choose_photo(cx) } else { open(path) }
        }
        _ => {}
    }
}

// ------------------------------------------------------------------ drawing

pub fn render(id: MacWidgetId, size: WidgetSize, feed: &MacWidgetFeed) -> AnyElement {
    let s = widget_surface(feed);
    let more = &feed.more;
    match id {
        MacWidgetId::NowPlaying => now_playing_card(&s, size, more.track.as_ref()),
        MacWidgetId::UpNext => up_next_card(&s, size, &more.bg),
        MacWidgetId::System => system_card(&s, size, more.bg.system),
        MacWidgetId::ToDo => to_do_card(&s, size, &more.bg.tasks),
        MacWidgetId::QuickControls => quick_card(&s, more),
        MacWidgetId::FocusTimer => focus_card(&s, more.timer),
        MacWidgetId::Network => network_card(&s, size, &more.bg.net, &more.wifi_name),
        MacWidgetId::Storage => storage_card(&s, size, &more.bg.drives),
        MacWidgetId::Photo => photo_card(&s, more.bg.photo.as_ref()),
        _ => div().into_any_element(),
    }
}

fn empty(s: &WidgetSurface, icon: L, text: impl Into<SharedString>) -> AnyElement {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .px(px(14.0))
        .child(Icon::new(icon).size(px(28.0)).text_color(s.muted))
        .child(div().w_full().text_center().text_size(px(11.0)).line_height(px(14.0)).text_color(s.muted).child(text.into()))
        .into_any_element()
}

fn card() -> Div {
    v_flex().size_full().p(px(16.0))
}

fn mmss(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// A button of a card: `on` false draws it pale and it does nothing.
fn button(s: &WidgetSurface, icon: L, on: bool, act: impl Fn(&mut App) + 'static) -> Div {
    div()
        .size(px(34.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(icon).size(px(18.0)).text_color(if on { s.fg } else { s.faint }))
        .map(|d| {
            if on {
                d.cursor_pointer().bg(s.faint).on_mouse_down(MouseButton::Left, press(act))
            } else {
                // (a press on it must not open the card's panel either)
                d.on_mouse_down(MouseButton::Left, press(|_| {}))
            }
        })
}

fn cover(s: &WidgetSurface, track: &Track, radius: f32) -> AnyElement {
    match &track.cover {
        Some(c) => img(c.image.clone()).size_full().object_fit(ObjectFit::Cover).rounded(px(radius)).into_any_element(),
        None => div()
            .size_full()
            .rounded(px(radius))
            .bg(s.faint)
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(L::Music).size(px(36.0)).text_color(s.muted))
            .into_any_element(),
    }
}

fn now_playing_card(s: &WidgetSurface, size: WidgetSize, track: Option<&Track>) -> AnyElement {
    let Some(track) = track else { return empty(s, L::Music, t!("Hiçbir şey çalmıyor")) };
    if size == WidgetSize::Small {
        return div()
            .relative()
            .size_full()
            .child(cover(s, track, 19.0))
            .child(
                v_flex()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .rounded_b(px(19.0))
                    .bg(s.bg)
                    .px(px(12.0))
                    .pt(px(8.0))
                    .pb(px(9.0))
                    .child(name(track.title.clone()))
                    .child(caption(s, track.artist.clone())),
            )
            .into_any_element();
    }
    let done = if track.length_s == 0 { 0.0 } else { (track.position_s as f32 / track.length_s as f32).clamp(0.0, 1.0) };
    h_flex()
        .size_full()
        .p(px(16.0))
        .gap(px(16.0))
        .child(div().flex_none().size(px(130.0)).child(cover(s, track, 12.0)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .h(px(130.0))
                .child(div().max_w_full().truncate().text_size(px(17.0)).line_height(px(24.0)).font_weight(FontWeight::SEMIBOLD).child(track.title.clone()))
                .child(caption(s, track.artist.clone()))
                .child(div().mt(px(14.0)).w_full().h(px(4.0)).rounded(px(2.0)).bg(s.faint).child(div().h_full().w(relative(done)).rounded(px(2.0)).bg(s.accent)))
                .when(track.length_s > 0, |d| {
                    d.child(h_flex().w_full().mt(px(4.0)).justify_between().child(caption(s, mmss(track.position_s))).child(caption(s, mmss(track.length_s))))
                })
                .child(
                    h_flex()
                        .mt_auto()
                        .gap(px(8.0))
                        .child(button(s, L::SkipBack, track.can_previous, |cx| super::sysstate::media_transport(Transport::Previous, cx)))
                        .child(button(s, if track.playing { L::Pause } else { L::Play }, track.can_toggle, |cx| super::sysstate::media_transport(Transport::PlayPause, cx)))
                        .child(button(s, L::SkipForward, track.can_next, |cx| super::sysstate::media_transport(Transport::Next, cx))),
                ),
        )
        .into_any_element()
}

fn up_next_card(s: &WidgetSurface, size: WidgetSize, bg: &MoreBg) -> AnyElement {
    match bg.calendar {
        CalendarState::NotSet => return empty(s, L::Calendar, t!("Takvim bağlantısı ayarlardan eklenir")),
        CalendarState::Broken => return empty(s, L::Calendar, t!("Takvim okunamadı")),
        CalendarState::Read if bg.upcoming.is_empty() => return empty(s, L::Calendar, t!("7 gün içinde etkinlik yok")),
        CalendarState::Read => {}
    }
    let rows = if size == WidgetSize::Large { 7 } else { 2 };
    card()
        .child(name(t!("Sıradaki")))
        .children(bg.upcoming.iter().take(rows).map(|e| {
            h_flex()
                .w_full()
                .mt(px(9.0))
                .gap(px(10.0))
                .items_start()
                .child(
                    div()
                        .flex_none()
                        .w(px(64.0))
                        .truncate()
                        .text_size(px(11.0))
                        .line_height(px(18.0))
                        .text_color(if e.next { s.accent } else { s.muted })
                        .when(e.next, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .child(e.when.clone()),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .border_l_2()
                        .border_color(if e.next { s.accent } else { s.faint })
                        .pl(px(10.0))
                        .child(name(e.title.clone()))
                        .child(caption(s, e.detail.clone())),
                )
        }))
        .into_any_element()
}

/// A named value with a bar under it; a bar nearly full turns red.
fn meter(s: &WidgetSurface, label: impl Into<SharedString>, value: String, fraction: f32, hot: bool) -> Div {
    let color: Hsla = if hot { rgb(0xE5484D).into() } else { s.accent };
    v_flex()
        .w_full()
        .mt(px(8.0))
        .child(h_flex().w_full().justify_between().gap(px(6.0)).child(div().flex_1().min_w_0().truncate().text_size(px(13.0)).line_height(px(18.0)).child(label.into())).child(name(value).flex_none()))
        .child(div().mt(px(4.0)).w_full().h(px(4.0)).rounded(px(2.0)).bg(s.faint).child(div().h_full().w(relative(fraction.clamp(0.0, 1.0))).rounded(px(2.0)).bg(color)))
}

fn uptime_words(mins: u64) -> String {
    let (d, h, m) = (mins / 1440, mins / 60 % 24, mins % 60);
    let text = if d > 0 { format!("{d}d {h}h") } else if h > 0 { format!("{h}h {m}m") } else { format!("{m}m") };
    t!("Açık süre: {s}").replace("{s}", &text)
}

fn system_card(s: &WidgetSurface, size: WidgetSize, now: Option<SystemNow>) -> AnyElement {
    let pct = |v: Option<u8>| v.map_or("–".to_string(), |v| format!("{v}%"));
    let part = |v: Option<u8>| v.map_or(0.0, |v| f32::from(v) / 100.0);
    let row = |label: &'static str, v: Option<u8>| meter(s, label, pct(v), part(v), v.is_some_and(|v| v >= 90));
    let meters = v_flex()
        .flex_1()
        .min_w_0()
        .child(row("CPU", now.map(|n| n.cpu)))
        .child(row(t!("Bellek"), now.map(|n| n.ram)))
        .child(row("GPU", now.map(|n| n.gpu)));
    if size == WidgetSize::Small {
        return card().child(name(t!("Sistem"))).child(meters).into_any_element();
    }
    h_flex()
        .size_full()
        .p(px(16.0))
        .gap(px(20.0))
        .items_start()
        .child(
            v_flex()
                .flex_none()
                .w(px(112.0))
                .child(name(t!("Sistem")))
                .child(div().mt(px(14.0)).text_size(px(42.0)).line_height(px(48.0)).child(pct(now.map(|n| n.cpu))))
                .child(caption(s, "CPU"))
                .when_some(now, |d, n| d.child(caption(s, uptime_words(n.uptime_mins)).mt(px(8.0)))),
        )
        .child(meters)
        .into_any_element()
}

fn to_do_card(s: &WidgetSurface, size: WidgetSize, tasks: &[(usize, bool, String)]) -> AnyElement {
    if tasks.is_empty() {
        return empty(s, L::ListTodo, t!("Görev eklemek için tıklayın"));
    }
    let rows = if size == WidgetSize::Large { 11 } else { 4 };
    let done = tasks.iter().filter(|t| t.1).count();
    // (the open ones first: a card full of ticked tasks would hide what is left to do)
    let mut shown: Vec<&(usize, bool, String)> = tasks.iter().collect();
    if shown.len() > rows {
        shown.sort_by_key(|t| t.1);
    }
    let count = t!("{n}/{t} tamam").replace("{n}", &done.to_string()).replace("{t}", &tasks.len().to_string());
    card()
        .child(h_flex().w_full().justify_between().child(name(t!("Yapılacaklar"))).child(caption(s, count)))
        .children(shown.into_iter().take(rows).map(|(line, ticked, text)| {
            let (line, ticked, text) = (*line, *ticked, text.clone());
            let expected = text.clone();
            h_flex()
                .w_full()
                .mt(px(8.0))
                .gap(px(9.0))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, press(move |cx| {
                    super::quick_note::toggle_task(line, &expected, cx);
                    super::widgets::poke(cx);
                }))
                .child(
                    div()
                        .flex_none()
                        .size(px(16.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(if ticked { s.muted } else { s.fg })
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(ticked, |d| d.child(Icon::new(L::Check).size(px(11.0)).text_color(s.muted))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.0))
                        .line_height(px(18.0))
                        .when(ticked, |d| d.text_color(s.muted).line_through())
                        .child(text),
                )
        }))
        .into_any_element()
}

/// A tile of the quick controls: filled with the accent when on.
fn tile(s: &WidgetSurface, icon: L, label: &'static str, value: String, on: bool, act: Option<Box<dyn Fn(&mut App)>>) -> Div {
    let (bg, fg) = if on { (s.accent, s.accent_fg) } else { (s.faint, s.fg) };
    h_flex()
        .flex_1()
        .min_w_0()
        .h(px(62.0))
        .rounded(px(10.0))
        .bg(bg)
        .text_color(fg)
        .px(px(10.0))
        .gap(px(9.0))
        .child(Icon::new(icon).size(px(18.0)).text_color(fg))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().max_w_full().truncate().text_size(px(13.0)).line_height(px(16.0)).font_weight(FontWeight::SEMIBOLD).child(label))
                .child(div().max_w_full().truncate().text_size(px(11.0)).line_height(px(14.0)).child(value)),
        )
        .map(|d| match act {
            Some(act) => d.cursor_pointer().on_mouse_down(MouseButton::Left, press(move |cx| act(cx))),
            None => d.on_mouse_down(MouseButton::Left, press(|_| {})),
        })
}

fn quick_card(s: &WidgetSurface, more: &MoreFeed) -> AnyElement {
    let bg = &more.bg;
    let radio_tile = |kind: radio::Kind, icon: L, label: &'static str, power: Option<radio::Power>, on_text: &str| {
        let on = power == Some(radio::Power::On);
        let value = match power {
            Some(radio::Power::On) if !on_text.is_empty() => on_text.to_string(),
            Some(radio::Power::On) => t!("Açık").to_string(),
            Some(radio::Power::Off) => t!("Kapalı").to_string(),
            Some(radio::Power::Disabled) | None => t!("Kullanılamıyor").to_string(),
        };
        let act = power.filter(|p| radio::toggled(*p).is_some()).map(|p| Box::new(move |cx: &mut App| switch_radio(kind, p, cx)) as Box<dyn Fn(&mut App)>);
        tile(s, icon, label, value, on, act)
    };
    let mode = bg.power_mode;
    let mode_text = match mode {
        Some(PowerMode::Efficiency) => t!("Verimlilik"),
        Some(PowerMode::Balanced) => t!("Dengeli"),
        Some(PowerMode::Performance) => t!("Performans"),
        None => t!("Kullanılamıyor"),
    };
    let dnd = more.dnd;
    v_flex()
        .size_full()
        .justify_center()
        .gap(px(8.0))
        .px(px(16.0))
        .child(
            h_flex()
                .w_full()
                .gap(px(8.0))
                .child(radio_tile(radio::Kind::WiFi, L::Wifi, "Wi-Fi", bg.wifi, &more.wifi_name))
                .child(radio_tile(radio::Kind::Bluetooth, L::Bluetooth, "Bluetooth", bg.bluetooth, "")),
        )
        .child(
            h_flex()
                .w_full()
                .gap(px(8.0))
                .child(tile(s, L::Moon, t!("Rahatsız etmeyin"), if dnd { t!("Açık") } else { t!("Kapalı") }.to_string(), dnd, Some(Box::new(switch_dnd))))
                .child(tile(s, L::Zap, t!("Güç modu"), mode_text.to_string(), false, mode.map(|m| Box::new(move |cx: &mut App| switch_power_mode(m, cx)) as Box<dyn Fn(&mut App)>))),
        )
        .into_any_element()
}

fn focus_card(s: &WidgetSurface, (left, whole, running): (u64, u64, bool)) -> AnyElement {
    let fraction = if whole == 0 { 0.0 } else { left as f32 / whole as f32 };
    let (accent, faint) = (s.accent, s.faint);
    let word = if !running && left > 0 && left < whole { t!("Duraklatıldı") } else { t!("Odak") };
    div()
        .relative()
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let (mx, my) = super::mac_widgets::center(bounds);
                    ring(window, (mx, my), 1.0, faint);
                    ring(window, (mx, my), fraction, accent);
                },
            )
            .size_full(),
        )
        .child(
            v_flex()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .child(div().text_size(px(26.0)).line_height(px(32.0)).child(mmss(left)))
                .child(caption(s, word)),
        )
        .into_any_element()
}

/// A part of a circle of radius 51, clockwise from the top.
fn ring(window: &mut Window, (mx, my): (f32, f32), fraction: f32, color: Hsla) {
    let span = fraction.clamp(0.0, 1.0);
    if span <= 0.001 {
        return;
    }
    let steps = ((span * 90.0).ceil() as usize).max(2);
    let mut path = PathBuilder::stroke(px(5.0));
    for i in 0..=steps {
        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * span * (i as f32 / steps as f32);
        let at = point(px(mx + 51.0 * a.cos()), px(my + 51.0 * a.sin()));
        if i == 0 { path.move_to(at) } else { path.line_to(at) }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn network_card(s: &WidgetSurface, size: WidgetSize, net: &NetNow, wifi: &str) -> AnyElement {
    let width = if size == WidgetSize::Small { 132.0 } else { 308.0 };
    let history = net.history.clone();
    // (spread over the whole width from the second reading on)
    let accent = s.accent;
    let up = t!("{r} yükleme").replace("{r}", &super::sysmon_panel::format_rate(net.up));
    let under = if wifi.is_empty() { up } else { format!("{up} · {wifi}") };
    card()
        .child(name(t!("Ağ")))
        .child(
            h_flex()
                .mt(px(4.0))
                .items_baseline()
                .gap(px(5.0))
                .child(div().text_size(px(22.0)).line_height(px(28.0)).child(super::sysmon_panel::format_rate(net.down)))
                .child(caption(s, t!("indirme"))),
        )
        .child(
            div().mt(px(6.0)).w(px(width)).h(px(40.0)).child(
                canvas(|_, _, _| {}, move |bounds, _, window, _| graph(window, bounds, &history, accent)).size_full(),
            ),
        )
        .child(caption(s, under).mt(px(7.0)))
        .into_any_element()
}

/// The download rates as a line, scaled to the highest of them.
fn graph(window: &mut Window, bounds: Bounds<Pixels>, values: &[u64], color: Hsla) {
    let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    // (an idle line stays low: under 128 KB/s the scale does not zoom in on the noise)
    let top = values.iter().copied().max().unwrap_or(0).max(128 * 1024) as f32;
    let step = w / values.len().saturating_sub(1).max(1) as f32;
    let at = |i: usize, v: u64| point(px(x0 + step * i as f32), px(y0 + h - 2.0 - (v as f32 / top) * (h - 4.0)));
    let mut path = PathBuilder::stroke(px(1.75));
    for (i, &v) in values.iter().enumerate() {
        if i == 0 { path.move_to(at(i, v)) } else { path.line_to(at(i, v)) }
    }
    if values.len() > 1
        && let Ok(path) = path.build()
    {
        window.paint_path(path, color);
    }
}

/// "41 GB", "1.8 TB": whole gigabytes are enough for a glance at a drive.
fn disk_size(bytes: u64) -> String {
    const GB: f64 = (1u64 << 30) as f64;
    let gb = bytes as f64 / GB;
    if gb >= 1000.0 { format!("{:.1} TB", gb / 1024.0) } else { format!("{gb:.0} GB") }
}

fn storage_card(s: &WidgetSurface, size: WidgetSize, drives: &[(char, u64, u64)]) -> AnyElement {
    if drives.is_empty() {
        return empty(s, L::HardDrive, t!("Depolama"));
    }
    let free: u64 = drives.iter().map(|d| d.2).sum();
    let row = |&(letter, total, free): &(char, u64, u64)| {
        let used = 1.0 - free as f32 / total.max(1) as f32;
        meter(s, format!("{letter}:"), t!("{s} boş").replace("{s}", &disk_size(free)), used, used >= 0.9)
    };
    let head = card()
        .child(name(t!("Depolama")))
        .child(
            h_flex()
                .mt(px(2.0))
                .items_baseline()
                .gap(px(5.0))
                .child(div().text_size(px(22.0)).line_height(px(28.0)).child(t!("{s} boş").replace("{s}", &disk_size(free)))),
        );
    if size == WidgetSize::Small {
        return head.children(drives.iter().take(2).map(row)).into_any_element();
    }
    head.child(
        h_flex()
            .w_full()
            .gap(px(20.0))
            .items_start()
            .children([0usize, 1].map(|column| v_flex().flex_1().min_w_0().children(drives.iter().take(4).skip(column).step_by(2).map(row)))),
    )
    .into_any_element()
}

fn photo_card(s: &WidgetSurface, picture: Option<&Picture>) -> AnyElement {
    match picture {
        Some(p) => img(p.image.clone()).size_full().object_fit(ObjectFit::Cover).rounded(px(19.0)).into_any_element(),
        None => empty(s, L::ImagePlus, t!("Fotoğraf seçmek için tıklayın")),
    }
}

#[cfg(test)]
mod tests {
    // (not `super::*`: that brings in gpui's own `test` attribute, which expands into itself and stops the build)
    use super::{disk_size, mmss, upcoming};
    use chrono::{NaiveDate, NaiveTime};
    use rf_core::ical::Occurrence;

    fn event(day: u32, time: Option<(u32, u32)>, title: &str) -> Occurrence {
        Occurrence {
            day: NaiveDate::from_ymd_opt(2026, 3, day).expect("a day"),
            time: time.map(|(h, m)| NaiveTime::from_hms_opt(h, m, 0).expect("a time")),
            summary: title.to_string(),
            location: String::new(),
        }
    }

    #[test]
    fn up_next_shows_what_is_still_to_come_soonest_first() {
        let now = NaiveDate::from_ymd_opt(2026, 3, 10).expect("a day").and_hms_opt(15, 0, 0).expect("a time");
        let all = vec![
            event(11, Some((9, 0)), "tomorrow"),
            event(10, Some((17, 30)), "later"),
            event(10, Some((15, 12)), "soon"),
            event(10, Some((14, 50)), "just began"),
            event(10, Some((13, 0)), "over"),
            event(9, Some((18, 0)), "yesterday"),
        ];
        let shown = upcoming(all, now, true);
        assert_eq!(shown.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["just began", "soon", "later", "tomorrow"]);
        assert!(shown[0].next && !shown[1].next);
        assert!(shown[1].when.contains("12"), "how soon: {}", shown[1].when);
        assert_eq!(shown[1].detail, "15:12");
        // (the time is in the left column already)
        assert_eq!((shown[2].when.as_str(), shown[2].detail.as_str()), ("17:30", ""));
    }

    #[test]
    fn a_drive_is_said_in_gigabytes_or_terabytes() {
        assert_eq!((disk_size(41 << 30), disk_size(2048 << 30)), ("41 GB".to_string(), "2.0 TB".to_string()));
    }

    #[test]
    fn a_timer_reads_as_minutes_and_seconds() {
        assert_eq!((mmss(1500), mmss(61), mmss(9)), ("25:00".to_string(), "1:01".to_string(), "0:09".to_string()));
    }
}
