//! Shared weather observation + extended forecast state for EasyBar's weather chip and Desktop EasyWidgets.
//! Uses `LocatedWeather` + `fetch_extended` on a background thread so LeftIsland, EasyBar, and EasyWidgets share one feed.

use std::time::Instant;

use gpui_kit::*;
use rf_win::weather::{ExtendedForecast, Observation, Outcome, fetch_extended};
use rf_win::weather_location::LocatedWeather;

use super::plan;

pub struct WeatherState {
    pub observation: Option<Observation>,
    pub extended: Option<ExtendedForecast>,
    pub coords: Option<(f64, f64)>,
    pub updated_at: Option<Instant>,
    /// When the forecast (not only the current reading) was last read.
    extended_at: Option<Instant>,
    pub city: String,
    pub location: bool,
    gen_id: u64,
    active: bool,
}

impl Global for WeatherState {}

pub fn current(cx: &App) -> Option<Observation> {
    cx.try_global::<WeatherState>().and_then(|w| w.observation)
}

/// True when `WeatherState` already manages background polling for `(city, location)`.
pub fn is_handling(cx: &App, city: &str, location: bool) -> bool {
    cx.try_global::<WeatherState>()
        .is_some_and(|w| w.active && w.location == location && w.city == city)
}

pub fn publish(obs: Option<Observation>, cx: &mut App) {
    if !cx.has_global::<WeatherState>() {
        cx.set_global(WeatherState {
            observation: obs,
            extended: None,
            coords: None,
            updated_at: obs.map(|_| Instant::now()),
            extended_at: None,
            city: String::new(),
            location: false,
            gen_id: 0,
            active: false,
        });
    } else {
        cx.update_global::<WeatherState, _>(|w, _| {
            w.observation = obs;
            if obs.is_some() {
                w.updated_at = Some(Instant::now());
            }
        });
    }
}

/// How old a forecast may be when the weather pop-up opens before it is read again.
const FORECAST_STALE: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// The forecast is shown: read it now if there is none or it is old (without desktop widgets nothing else reads it).
pub fn refresh_extended(cx: &mut App) {
    let Some(w) = cx.try_global::<WeatherState>() else { return };
    let fresh = w.extended.is_some() && w.extended_at.is_some_and(|t| t.elapsed() < FORECAST_STALE);
    let (Some((lat, lon)), false, gen_id) = (w.coords, fresh, w.gen_id) else { return };
    cx.spawn(async move |cx| {
        let ext = cx.background_executor().spawn(async move { fetch_extended(lat, lon) }).await;
        cx.update(|cx| {
            if ext.is_some() && cx.try_global::<WeatherState>().is_some_and(|w| w.active && w.gen_id == gen_id) {
                cx.update_global::<WeatherState, _>(|w, _| {
                    w.extended = ext;
                    w.extended_at = Some(Instant::now());
                });
            }
        });
    })
    .detach();
}

pub fn sync(cx: &mut App) {
    let Some(s) = cx.try_global::<crate::settings::Settings>() else { return };
    let city = s.dock_weather_city.trim().to_string();
    let location = s.dock_weather_location;
    let bar_wants = s.dock_layout_mode == crate::settings::DockLayoutMode::EdgeAndTopPill
        && s.dock_top_pill.menu_bar_mode
        && s.dock_top_pill.bar_show_weather;
    let widget_wants = {
        let w = s.dock_widgets;
        w.in_drawer(crate::settings::MacWidgetId::Weather) || w.on_desktop(crate::settings::MacWidgetId::Weather)
    };
    let want = (bar_wants || widget_wants) && (!city.is_empty() || location);

    if !cx.has_global::<WeatherState>() {
        cx.set_global(WeatherState {
            observation: None,
            extended: None,
            coords: None,
            updated_at: None,
            extended_at: None,
            city: String::new(),
            location: false,
            gen_id: 0,
            active: false,
        });
    }

    let prev = {
        let w = cx.global::<WeatherState>();
        (w.active, w.city.clone(), w.location, w.extended.is_some(), w.coords)
    };
    let same = prev.0 == want && prev.1 == city && prev.2 == location;
    if same {
        // If Weather Widget was just enabled while the bar was already polling basic observation, fetch extended once.
        if want && widget_wants && !prev.3 {
            if let Some((lat, lon)) = prev.4 {
                let gen_id = cx.global::<WeatherState>().gen_id;
                cx.spawn(async move |cx| {
                    let ext = cx.background_executor().spawn(async move { fetch_extended(lat, lon) }).await;
                    cx.update(|cx| {
                        if cx.try_global::<WeatherState>().is_some_and(|w| w.active && w.gen_id == gen_id) {
                            cx.update_global::<WeatherState, _>(|w, _| {
                                if ext.is_some() {
                                    w.extended = ext;
                                    w.extended_at = Some(Instant::now());
                                    w.updated_at = w.extended_at;
                                }
                            });
                        }
                    });
                })
                .detach();
            }
        }
        return;
    }

    let gen_id = cx.update_global::<WeatherState, _>(|w, _| {
        w.gen_id += 1;
        w.city = city.clone();
        w.location = location;
        w.active = want;
        if !want {
            w.observation = None;
            w.extended = None;
            w.coords = None;
            w.updated_at = None;
        }
        w.gen_id
    });

    if !want {
        return;
    }

    cx.spawn(async move |cx| {
        let mut feed = LocatedWeather::new(&city, location);
        let mut failures = 0u32;
        let mut offline_tries = 0u32;
        let mut good_at: Option<Instant> = None;
        loop {
            if rf_win::power_lifecycle::is_suspended() {
                cx.background_executor()
                    .spawn(async {
                        rf_win::power_lifecycle::wait_while_suspended(std::time::Duration::from_secs(300));
                    })
                    .await;
                continue;
            }
            if let Some(wait) = rf_win::power_lifecycle::post_wake_remaining(rf_win::power_lifecycle::Wake::Web.ms()) {
                cx.background_executor().timer(wait).await;
                continue;
            }
            let online = cx
                .background_executor()
                .spawn(async { rf_win::power_lifecycle::has_internet() })
                .await;
            if !online {
                offline_tries = offline_tries.saturating_add(1);
                let backoff = match offline_tries {
                    1 => 15,
                    2 => 30,
                    _ => 60,
                };
                cx.background_executor().timer(std::time::Duration::from_secs(backoff)).await;
                continue;
            }
            offline_tries = 0;
            let want_ext = cx.update(|cx| {
                let ok = cx.try_global::<WeatherState>().is_some_and(|w| w.active && w.gen_id == gen_id);
                let ext = cx.try_global::<crate::settings::Settings>().is_some_and(|s| {
                    s.dock_widgets.in_drawer(crate::settings::MacWidgetId::Weather)
                        || s.dock_widgets.on_desktop(crate::settings::MacWidgetId::Weather)
                });
                ok.then_some(ext)
            });
            let Some(need_ext) = want_ext else { break };

            let (back, outcome, coords, extended) = cx
                .background_executor()
                .spawn(async move {
                    let o = feed.poll();
                    let coords = feed.coords();
                    let ext = if need_ext {
                        coords.and_then(|(lat, lon)| fetch_extended(lat, lon))
                    } else {
                        None
                    };
                    (feed, o, coords, ext)
                })
                .await;
            feed = back;
            failures = if matches!(outcome, Outcome::Failed) { failures + 1 } else { 0 };
            let observation = outcome.observation();
            let keep = plan::keeps_last_reading(location, &outcome, good_at.map(|t| t.elapsed()));
            if observation.is_some() {
                good_at = Some(Instant::now());
            }
            let stay = cx.update(|cx| {
                let valid = cx.try_global::<WeatherState>().is_some_and(|w| w.active && w.gen_id == gen_id);
                if valid && !keep {
                    cx.update_global::<WeatherState, _>(|w, _| {
                        w.observation = observation;
                        w.coords = coords;
                        if extended.is_some() {
                            w.extended = extended;
                            w.extended_at = Some(Instant::now());
                        }
                        if observation.is_some() {
                            w.updated_at = Some(Instant::now());
                        }
                    });
                }
                valid
            });
            if !stay {
                break;
            }
            cx.background_executor().timer(plan::next_weather_refresh(&outcome, failures)).await;
        }
    })
    .detach();
}
