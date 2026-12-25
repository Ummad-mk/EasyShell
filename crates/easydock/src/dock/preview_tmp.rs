//! TEMPORARY, not for commit: a window with every widget drawn from sample data, to look at.
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use rf_win::sysstatus::bt_battery::{DeviceBattery, DeviceKind};
use rf_win::sysstatus::screentime::{AppUsage, ScreenTimeSnapshot};
use rf_win::sysstatus::world_clock::WorldCityTime;
use rf_win::weather::{HourlyWeather, Observation};

use super::mac_widgets::{MacWidgetFeed, render_widget};
use crate::settings::{MacWidgetId as Id, ThemePref, WidgetSize as Size};

fn feed(theme: ThemePref) -> MacWidgetFeed {
    let battery = |name: &str, kind, percent, charging| DeviceBattery { key: name.into(), name: name.into(), kind, percent, charging, connected: true };
    let city = |name: &str, hour, is_day, offset: &str, day| WorldCityTime { city: name.into(), tz_id: String::new(), hour, minute: 24, second: 0, day_label: day, offset_label: offset.into(), is_day };
    let app = |name: &str, minutes| AppUsage { name: name.into(), exe_name: String::new(), minutes };
    let hour = |label: &str, temp_c, code, is_day| HourlyWeather { hour_label: label.into(), temp_c, code, is_day, precip_prob: None };
    let mut hourly_minutes = [0u8; 24];
    hourly_minutes[8..22].copy_from_slice(&[4, 22, 38, 41, 30, 12, 26, 44, 37, 29, 18, 33, 47, 40]);
    MacWidgetFeed {
        local: rf_win::dock::clock::ClockTime { year: 2026, month: 12, day: 25, hour: 15, minute: 24, second: 24, millisecond: 0 },
        h24: false,
        batteries: vec![battery("Laptop", DeviceKind::Laptop, 84, true), battery("Buds Pro", DeviceKind::Earbuds, 62, false), battery("MX Master", DeviceKind::Mouse, 9, false), battery("Keyboard", DeviceKind::Keyboard, 47, false)],
        world: vec![city("London", 10, true, "-5HRS", "Today"), city("New York", 5, false, "-10HRS", "Today"), city("Dubai", 14, true, "-1HRS", "Today"), city("Tokyo", 19, false, "+4HRS", "Tomorrow")],
        screen_time: ScreenTimeSnapshot { total_minutes: 442, hourly_minutes, top_apps: vec![app("Visual Studio Code", 160), app("Chrome", 115), app("WhatsApp", 38)], delta_vs_yesterday_pct: Some(-4), user_label: String::new() },
        obs: Some(Observation { temp_c: 19.0, code: 1, is_day: true }),
        city: "Lahore".into(),
        feels_like_c: Some(18.0),
        humidity_pct: Some(48),
        wind_kph: Some(11.0),
        precip_prob: Some(10),
        uv_index: Some(3.0),
        high_c: Some(21.0),
        low_c: Some(9.0),
        hourly: vec![hour("Now", 19.0, 0, true), hour("4 PM", 19.0, 0, true), hour("5 PM", 17.0, 3, true), hour("6 PM", 15.0, 3, true), hour("7 PM", 13.0, 0, false), hour("8 PM", 12.0, 61, false)],
        temp_f: false,
        dark: true,
        theme,
        opacity: 0.6,
        first_dow: 0,
        more: more(),
    }
}

fn more() -> super::more_widgets::MoreFeed {
    use super::more_widgets::*;
    use rf_win::sysstatus::radio::Power;
    let photo = read_bg(&MoreNeed { photo: Some(("D:/EasyShell/target/sample.png".into(), 328, 328)), ..Default::default() }).photo;
    let up = |when: &str, title: &str, detail: &str, next| Upcoming { when: when.into(), title: title.into(), detail: detail.into(), next };
    MoreFeed {
        bg: MoreBg {
            calendar: CalendarState::Read,
            upcoming: vec![up("In 12 min", "Design review", "3:36 PM · Room 4", true), up("5:00 PM", "Call with Sana", "", false), up("Tomorrow", "Dentist appointment in the old town", "9:30 AM", false)],
            tasks: vec![(0, true, "Send invoice".into()), (1, false, "Book train".into()), (2, false, "Reply to Ali".into())],
            system: Some(SystemNow { cpu: 23, ram: 61, gpu: 8, uptime_mins: 192 }),
            net: NetNow { down: 2_400_000, up: 150_000, history: [10u64, 14, 12, 30, 64, 58, 72, 40, 46, 80, 62, 70].iter().map(|v| v * 40_000).collect() },
            drives: vec![('C', 476_000_000_000, 41_000_000_000), ('D', 476_000_000_000, 161_000_000_000)],
            wifi: Some(Power::On),
            bluetooth: Some(Power::On),
            power_mode: Some(rf_win::sysstatus::toggles::PowerMode::Balanced),
            photo,
        },
        track: Some(Track { title: "Slow Ferry North".into(), artist: "Marta Oyelaran".into(), playing: true, can_toggle: true, can_previous: true, can_next: true, position_s: 83, length_s: 214, cover: None }),
        timer: (17 * 60 + 4, 25 * 60, true),
        dnd: false,
        wifi_name: "Home Wi-Fi".into(),
    }
}

struct Preview(MacWidgetFeed);

impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let feed = &self.0;
        let s = |id| render_widget(id, Size::Small, feed);
        let m = |id| render_widget(id, Size::Medium, feed);
        let two = |a, b| h_flex().gap(px(12.0)).child(a).child(b);
        h_flex()
            .size_full()
            .items_start()
            .p(px(16.0))
            .gap(px(16.0))
            .bg(if matches!(feed.theme, ThemePref::Light | ThemePref::Emperor) { rgb(0xC9D3D6) } else { rgb(0x2B3A42) })
            .child(v_flex().w(px(340.0)).gap(px(12.0)).child(m(Id::NowPlaying)).child(two(s(Id::NowPlaying), s(Id::FocusTimer))).child(m(Id::UpNext)))
            .child(v_flex().w(px(340.0)).gap(px(12.0)).child(m(Id::ToDo)).child(m(Id::QuickControls)).child(two(s(Id::System), s(Id::Network))))
            .child(v_flex().w(px(340.0)).gap(px(12.0)).child(two(s(Id::Storage), s(Id::Photo))).child(m(Id::Network)).child(m(Id::System)))
    }
}

#[::core::prelude::v1::test]
#[ignore = "opens a window"]
fn show_widgets() {
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(|cx| {
        gpui_kit::init(cx);
        crate::i18n::set(crate::i18n::Lang::En);
        let theme = match std::env::var("PREVIEW_THEME").as_deref() {
            Ok("light") => ThemePref::Light,
            Ok("emperor") => ThemePref::Emperor,
            Ok("black") => ThemePref::Black,
            _ => ThemePref::Dark,
        };
        let bounds = Bounds::new(point(px(20.0), px(20.0)), size(px(1084.0), px(548.0)));
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("easy-widget-preview".into()), ..Default::default() }),
            focus: false,
            ..Default::default()
        };
        let _ = cx.open_window(opts, |_, cx| cx.new(|_| Preview(feed(theme))));
        cx.spawn(async move |cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(12)).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
