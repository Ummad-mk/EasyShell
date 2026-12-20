//! Shared weather observation state for EasyBar's inline weather chip and the Desktop EasyWeather Widget.
//! Uses `LocatedWeather` on a background thread so LeftIsland, EasyBar, and EasyWidgets share one feed.

use std::time::Instant;

use gpui_kit::*;
use rf_win::weather::{Observation, Outcome};
use rf_win::weather_location::LocatedWeather;

use super::plan;

pub struct WeatherState {
    pub observation: Option<Observation>,
    pub city: String,
    pub location: bool,
    gen_id: u64,
    active: bool,
}

impl Global for WeatherState {}

pub fn current(cx: &App) -> Option<Observation> {
    cx.try_global::<WeatherState>().and_then(|w| w.observation)
}

pub fn publish(obs: Option<Observation>, cx: &mut App) {
    if !cx.has_global::<WeatherState>() {
        cx.set_global(WeatherState {
            observation: obs,
            city: String::new(),
            location: false,
            gen_id: 0,
            active: false,
        });
    } else {
        cx.update_global::<WeatherState, _>(|w, _| w.observation = obs);
    }
}

pub fn sync(cx: &mut App) {
    let Some(s) = cx.try_global::<crate::settings::Settings>() else { return };
    let city = s.dock_weather_city.trim().to_string();
    let location = s.dock_weather_location;
    let bar_wants = s.dock_layout_mode == crate::settings::DockLayoutMode::EdgeAndTopPill
        && s.dock_top_pill.menu_bar_mode
        && s.dock_top_pill.bar_show_weather;
    let widget_wants = s.dock_widgets.weather_enabled;
    let want = (bar_wants || widget_wants) && (!city.is_empty() || location);

    if !cx.has_global::<WeatherState>() {
        cx.set_global(WeatherState {
            observation: None,
            city: String::new(),
            location: false,
            gen_id: 0,
            active: false,
        });
    }

    let same = {
        let w = cx.global::<WeatherState>();
        w.active == want && w.city == city && w.location == location
    };
    if same {
        return;
    }

    let gen_id = cx.update_global::<WeatherState, _>(|w, _| {
        w.gen_id += 1;
        w.city = city.clone();
        w.location = location;
        w.active = want;
        if !want {
            w.observation = None;
        }
        w.gen_id
    });

    if !want {
        return;
    }

    cx.spawn(async move |cx| {
        let mut feed = LocatedWeather::new(&city, location);
        let mut failures = 0u32;
        let mut good_at: Option<Instant> = None;
        loop {
            let alive = cx.update(|cx| {
                cx.try_global::<WeatherState>().is_some_and(|w| w.active && w.gen_id == gen_id)
            });
            if !alive {
                break;
            }
            let (back, outcome) = cx
                .background_executor()
                .spawn(async move {
                    let o = feed.poll();
                    (feed, o)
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
                    cx.update_global::<WeatherState, _>(|w, _| w.observation = observation);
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
