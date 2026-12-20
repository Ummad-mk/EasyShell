//! Carbon-copy desktop Weather Station widgets (3 distinct standalone styles):
//! 1. `GlassHorizon` ("Horizon Glass Weather") — frosted sapphire glass, animated 3D sky diorama, 6-hour forecast rail
//! 2. `AstrolabeStation` ("Aether Celestial Station") — arched crystal gantry, levitating weather orb, rotary cog gauges, 5-day prism shelf
//! 3. `TacticalSys04` ("Atmos SYS-04 Barometer") — charcoal-brass instrument deck, OLED cutout, wind compass, precip arc, 5-day bar

use std::f32::consts::TAU;
use std::time::Instant;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::*;
use rf_win::dock::clock::ClockTime;
use rf_win::weather::{DailyWeather, ExtendedForecast, HourlyWeather, Observation};

use super::plan::{self, WeatherPicture};
use super::widgets_clocks::paint_gear;
use crate::settings::EasyWeatherStyle;

pub fn weather_size(style: EasyWeatherStyle) -> (f32, f32) {
    match style {
        EasyWeatherStyle::GlassHorizon => (396.0, 226.0),
        EasyWeatherStyle::AstrolabeStation => (418.0, 248.0),
        EasyWeatherStyle::TacticalSys04 => (344.0, 270.0),
    }
}

fn fmt_temp(c: f32, temp_f: bool) -> String {
    let v = if temp_f { c * 9.0 / 5.0 + 32.0 } else { c };
    format!("{:.0}°", v)
}

fn fmt_temp_unit(c: f32, temp_f: bool) -> (String, String) {
    let primary = if temp_f {
        format!("{:.0}°F", c * 9.0 / 5.0 + 32.0)
    } else {
        format!("{:.0}°C", c)
    };
    let secondary = if temp_f {
        format!("{:.0}°C", c)
    } else {
        format!("{:.0}°F", c * 9.0 / 5.0 + 32.0)
    };
    (primary, secondary)
}

fn wind_cardinal(deg: u16) -> &'static str {
    const DIRS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    DIRS[((deg as usize + 22) / 45) % 8]
}

fn pic_icon(pic: WeatherPicture) -> L {
    match pic {
        WeatherPicture::Sun => L::Sun,
        WeatherPicture::Moon => L::Moon,
        WeatherPicture::CloudSun => L::CloudSun,
        WeatherPicture::CloudMoon => L::CloudMoon,
        WeatherPicture::Cloud => L::Cloud,
        WeatherPicture::Fog => L::CloudFog,
        WeatherPicture::Drizzle => L::CloudDrizzle,
        WeatherPicture::Rain => L::CloudRain,
        WeatherPicture::Snow => L::CloudSnow,
        WeatherPicture::Thunder => L::CloudLightning,
        WeatherPicture::Hail => L::CloudHail,
    }
}

fn uv_word(uv: f32) -> &'static str {
    if uv >= 8.0 {
        "VERY HIGH"
    } else if uv >= 6.0 {
        "HIGH"
    } else if uv >= 3.0 {
        "MODERATE"
    } else {
        "LOW"
    }
}

fn drag_grip(muted: Hsla) -> impl IntoElement {
    h_flex()
        .gap(px(5.0))
        .items_center()
        .child(div().text_size(px(9.5)).text_color(muted).child("Drag to move"))
        .child(
            v_flex()
                .gap(px(2.0))
                .children((0..3).map(move |_| {
                    h_flex()
                        .gap(px(2.0))
                        .child(div().size(px(2.2)).rounded_full().bg(muted))
                        .child(div().size(px(2.2)).rounded_full().bg(muted))
                })),
        )
}

/// Paints an animated sky diorama (sun beams / moon halo / layered drifting clouds / falling rain or snow).
fn paint_diorama(
    window: &mut Window,
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    pic: WeatherPicture,
    elapsed_s: f32,
    sun_col: Hsla,
    cloud_col: Hsla,
    drop_col: Hsla,
) {
    let cx_s = ox + w * 0.56;
    let cy_s = oy + h * 0.36;
    let show_sun = matches!(pic, WeatherPicture::Sun | WeatherPicture::CloudSun | WeatherPicture::Rain | WeatherPicture::Drizzle);
    let show_moon = matches!(pic, WeatherPicture::Moon | WeatherPicture::CloudMoon);
    let show_cloud = !matches!(pic, WeatherPicture::Sun | WeatherPicture::Moon);

    if show_sun {
        // Warm glow halo rings
        for &(r, alpha) in &[(28.0, 0.14), (21.0, 0.25), (15.0, 0.90)] {
            let mut c = PathBuilder::stroke(px(if r > 18.0 { 3.5 } else { 14.0 }));
            let segs = 28;
            for i in 0..=segs {
                let a = (i as f32 / segs as f32) * TAU;
                let p = point(px(cx_s + a.cos() * (r * 0.5)), px(cy_s + a.sin() * (r * 0.5)));
                if i == 0 { c.move_to(p); } else { c.line_to(p); }
            }
            if let Ok(p) = c.build() {
                window.paint_path(p, Hsla { a: alpha, ..sun_col });
            }
        }
        // Rotating solar shafts
        for i in 0..10 {
            let a = (i as f32 / 10.0) * TAU + elapsed_s * 0.35;
            let pulse = (elapsed_s * 2.2 + i as f32).sin() * 2.2;
            let mut ray = PathBuilder::stroke(px(2.0));
            ray.move_to(point(px(cx_s + a.cos() * (17.0 + pulse)), px(cy_s + a.sin() * (17.0 + pulse))));
            ray.line_to(point(px(cx_s + a.cos() * (27.0 + pulse)), px(cy_s + a.sin() * (27.0 + pulse))));
            if let Ok(p) = ray.build() {
                window.paint_path(p, Hsla { a: 0.72, ..sun_col });
            }
        }
    } else if show_moon {
        let mut ring = PathBuilder::stroke(px(8.0));
        for i in 0..=24 {
            let a = (i as f32 / 24.0) * TAU;
            let p = point(px(cx_s + a.cos() * 10.0), px(cy_s + a.sin() * 10.0));
            if i == 0 { ring.move_to(p); } else { ring.line_to(p); }
        }
        if let Ok(p) = ring.build() {
            window.paint_path(p, rgba(0xE0F2FECC));
        }
    }

    if show_cloud {
        let bob = (elapsed_s * 1.4).sin() * 2.5;
        let puffs = [
            (ox + w * 0.36, oy + h * 0.56 + bob, 14.0),
            (ox + w * 0.48, oy + h * 0.48 + bob, 18.0),
            (ox + w * 0.62, oy + h * 0.58 + bob, 13.0),
            (ox + w * 0.48, oy + h * 0.62 + bob, 15.0),
        ];
        for (px_c, py_c, rad) in puffs {
            let mut ring = PathBuilder::stroke(px(rad));
            for i in 0..=20 {
                let a = (i as f32 / 20.0) * TAU;
                let p = point(px(px_c + a.cos() * (rad * 0.38)), px(py_c + a.sin() * (rad * 0.38)));
                if i == 0 { ring.move_to(p); } else { ring.line_to(p); }
            }
            if let Ok(p) = ring.build() {
                window.paint_path(p, cloud_col);
            }
        }
    }

    if matches!(pic, WeatherPicture::Rain | WeatherPicture::Drizzle | WeatherPicture::Thunder | WeatherPicture::Hail | WeatherPicture::Snow) {
        let snow = matches!(pic, WeatherPicture::Snow);
        let drops = 10;
        for i in 0..drops {
            let seed = (i as f32 * 0.618_034) % 1.0;
            let fall = (elapsed_s * (if snow { 0.45 } else { 1.35 }) + seed) % 1.0;
            let rx = ox + w * (0.28 + seed * 0.46) + if snow { (elapsed_s * 2.0 + i as f32).sin() * 4.0 } else { 0.0 };
            let ry = oy + h * (0.64 + fall * 0.32);
            let mut d = PathBuilder::stroke(px(if snow { 2.4 } else { 1.5 }));
            d.move_to(point(px(rx), px(ry)));
            d.line_to(point(px(rx - if snow { 0.5 } else { 2.0 }), px(ry + if snow { 0.5 } else { 6.5 })));
            if let Ok(p) = d.build() {
                window.paint_path(p, drop_col);
            }
        }
    }
}

fn fallback_hourly(obs: Option<Observation>, pic: WeatherPicture, cond: &str) -> Vec<HourlyWeather> {
    let base_c = obs.map_or(17.0, |o| o.temp_c);
    let labels = ["NOW", "10 PM", "11 PM", "12 AM", "1 AM", "2 AM"];
    let offsets = [0.0, -1.5, -2.8, -4.0, -5.0, -5.6];
    let code = obs.map_or(match pic {
        WeatherPicture::Rain => 61,
        WeatherPicture::Cloud => 3,
        _ => 2,
    }, |o| o.code);
    labels
        .iter()
        .zip(offsets.iter())
        .map(|(lbl, d)| HourlyWeather {
            hour_label: (*lbl).to_string(),
            temp_c: base_c + *d,
            code: if *lbl == "NOW" { code } else if *d <= -4.5 { 0 } else { code },
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|mut h| {
            let _ = cond;
            if h.hour_label == "NOW" {
                h.temp_c = base_c;
            }
            h
        })
        .collect()
}

fn fallback_daily(obs: Option<Observation>) -> Vec<DailyWeather> {
    let base_c = obs.map_or(22.0, |o| o.temp_c);
    let days = ["MON", "TUE", "WED", "THU", "FRI"];
    let code = obs.map_or(2, |o| o.code);
    days.iter()
        .enumerate()
        .map(|(i, d)| DailyWeather {
            day_label: (*d).to_string(),
            max_c: base_c + 2.0 - (i as f32 % 3.0),
            min_c: base_c - 6.0 - (i as f32 % 2.0),
            code: if i == 2 { 61 } else { code },
        })
        .collect()
}

pub fn render_weather(
    style: EasyWeatherStyle,
    obs: Option<Observation>,
    ext: Option<&ExtendedForecast>,
    coords: Option<(f64, f64)>,
    updated_at: Option<Instant>,
    city: &str,
    temp_f: bool,
    lt: ClockTime,
    elapsed_s: f32,
) -> AnyElement {
    let pic = obs.map_or(WeatherPicture::CloudSun, |o| plan::weather_picture(o.code, o.is_day));
    let cond = obs
        .and_then(|o| super::weather_text::code_label(o.code))
        .unwrap_or("Partly Cloudy")
        .to_string();
    let place = if city.trim().is_empty() {
        String::from("Local Weather")
    } else {
        city.trim().to_string()
    };

    let temp_c = obs.map_or(17.0, |o| o.temp_c);
    let high_c = ext.and_then(|e| e.high_c).unwrap_or(temp_c + 3.0);
    let low_c = ext.and_then(|e| e.low_c).unwrap_or(temp_c - 5.0);
    let feels_c = ext.and_then(|e| e.feels_like_c).unwrap_or(temp_c - 1.0);
    let wind_kph = ext.and_then(|e| e.wind_kph).unwrap_or(14.0);
    let wind_dir = ext.and_then(|e| e.wind_dir_deg).map(wind_cardinal).unwrap_or("NW");
    let humidity = ext.and_then(|e| e.humidity_pct).unwrap_or(64);
    let precip = ext.and_then(|e| e.precip_prob).unwrap_or(12);
    let uv = ext.and_then(|e| e.uv_index).unwrap_or(3.0);
    let baro = ext.and_then(|e| e.pressure_hpa).unwrap_or(1014.0);

    let updated_label = match updated_at {
        Some(at) => {
            let mins = at.elapsed().as_secs() / 60;
            if mins == 0 {
                String::from("Updated just now")
            } else {
                format!("Updated {mins} min ago")
            }
        }
        None => String::from("Syncing telemetry..."),
    };

    let hourly: Vec<HourlyWeather> = ext
        .filter(|e| !e.hourly.is_empty())
        .map(|e| e.hourly.iter().take(6).cloned().collect())
        .unwrap_or_else(|| fallback_hourly(obs, pic, &cond));

    let daily: Vec<DailyWeather> = ext
        .filter(|e| !e.daily.is_empty())
        .map(|e| e.daily.iter().take(5).cloned().collect())
        .unwrap_or_else(|| fallback_daily(obs));

    match style {
        EasyWeatherStyle::GlassHorizon => {
            let cyan: Hsla = rgb(0x7DD3FC).into();
            let sun_col: Hsla = rgb(0xFBBF24).into();
            let bg_contours = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let w = f32::from(bounds.size.width);
                    let _h = f32::from(bounds.size.height);
                    // Faint topographic wave lines across glass background
                    for line in 0..4 {
                        let mut pb = PathBuilder::stroke(px(1.0));
                        for step in 0..=24 {
                            let u = step as f32 / 24.0;
                            let x = ox + u * w;
                            let y = oy + 26.0 + line as f32 * 26.0 + ((u * 4.5 + line as f32).sin() * 11.0);
                            if step == 0 { pb.move_to(point(px(x), px(y))); } else { pb.line_to(point(px(x), px(y))); }
                        }
                        if let Ok(p) = pb.build() {
                            window.paint_path(p, rgba(0x94A3B818));
                        }
                    }
                    // Animated 3D Weather diorama upper-right
                    paint_diorama(
                        window,
                        ox + w - 148.0,
                        oy + 6.0,
                        136.0,
                        108.0,
                        pic,
                        elapsed_s,
                        sun_col,
                        rgba(0xE2E8F0AA).into(),
                        rgba(0x7DD3FCBB).into(),
                    );
                },
            )
            .size_full();

            div()
                .size_full()
                .relative()
                .rounded(px(22.0))
                .overflow_hidden()
                .bg(rgba(0x161D29E8))
                .border_2()
                .border_color(rgba(0x93C5FD44))
                .p(px(16.0))
                .flex()
                .flex_col()
                .justify_between()
                .child(div().absolute().inset_0().child(bg_contours))
                .child(div().absolute().top(px(0.0)).left(px(48.0)).right(px(48.0)).h(px(2.0)).bg(rgba(0xE0F2FE88)))
                // Top telemetry + Giant Temperature
                .child(
                    v_flex()
                        .gap(px(2.0))
                        .child(
                            h_flex()
                                .gap(px(5.0))
                                .items_center()
                                .child(div().size(px(7.0)).rounded_full().border_1().border_color(cyan).flex().items_center().justify_center().child(div().size(px(2.5)).rounded_full().bg(cyan)))
                                .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(0xE2E8F0)).child(place)),
                        )
                        .child(
                            div()
                                .text_size(px(44.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xFFFFFF))
                                .child(if obs.is_some() { fmt_temp(temp_c, temp_f) } else { String::from("--°") }),
                        )
                        .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(rgb(0xBAE6FD)).child(cond.clone()))
                        .child(
                            div()
                                .text_size(px(10.0))
                                .text_color(rgba(0xCBD5E1AA))
                                .child(format!(
                                    "H: {}   L: {}   Feels like {}",
                                    fmt_temp(high_c, temp_f),
                                    fmt_temp(low_c, temp_f),
                                    fmt_temp(feels_c, temp_f)
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(9.5))
                                .text_color(rgba(0xCBD5E199))
                                .child(format!(
                                    "{precip}% precip  •  {wind_kph:.0} km/h {wind_dir}  •  {humidity}% humidity  •  UV {uv:.0}"
                                )),
                        ),
                )
                // 6-hour forecast capsule row
                .child(
                    h_flex()
                        .w_full()
                        .gap(px(5.0))
                        .children(hourly.into_iter().enumerate().map(|(idx, h)| {
                            let is_now = idx == 0;
                            let h_pic = plan::weather_picture(h.code, true);
                            let h_cond = super::weather_text::code_label(h.code).unwrap_or("Clear");
                            div()
                                .flex_1()
                                .min_w_0()
                                .py(px(5.0))
                                .px(px(4.0))
                                .rounded(px(10.0))
                                .bg(if is_now { rgba(0x38BDF824) } else { rgba(0xFFFFFF0D) })
                                .border_1()
                                .border_color(if is_now { cyan } else { rgba(0xFFFFFF18).into() })
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(2.0))
                                .child(div().text_size(px(8.0)).font_weight(FontWeight::BOLD).text_color(if is_now { cyan } else { rgba(0xE2E8F0AA).into() }).child(h.hour_label))
                                .child(
                                    h_flex()
                                        .gap(px(3.0))
                                        .items_center()
                                        .child(Icon::new(pic_icon(h_pic)).size(px(11.0)).text_color(if is_now { rgb(0xFBBF24) } else { rgb(0xCBD5E1) }))
                                        .child(div().text_size(px(10.5)).font_weight(FontWeight::BOLD).text_color(rgb(0xFFFFFF)).child(fmt_temp(h.temp_c, temp_f))),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .text_center()
                                        .text_size(px(7.0))
                                        .text_color(rgba(0xCBD5E188))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(h_cond),
                                )
                        })),
                )
                // Footer strip
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .gap(px(5.0))
                                .items_center()
                                .child(Icon::new(L::Globe).size(px(10.5)).text_color(cyan))
                                .child(div().text_size(px(9.0)).text_color(rgba(0xCBD5E199)).child(format!("Local Weather  •  {updated_label}"))),
                        )
                        .child(drag_grip(rgba(0xCBD5E188).into())),
                )
                .into_any_element()
        }
        EasyWeatherStyle::AstrolabeStation => {
            let gold: Hsla = rgb(0xC8A464).into();
            let cyan: Hsla = rgb(0x7DD3FC).into();
            let violet: Hsla = rgb(0xC084FC).into();
            let (prim_t, sec_t) = fmt_temp_unit(temp_c, temp_f);
            let gear_angle = elapsed_s * 0.5;
            let gantry_canvas = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    let cx_p = ox + w * 0.5;

                    // Outer titanium observatory arch
                    let mut arch = PathBuilder::stroke(px(4.5));
                    let ar = w * 0.44;
                    let cy_arch = oy + h * 0.58;
                    for i in 0..=40 {
                        let a = std::f32::consts::PI * (i as f32 / 40.0);
                        let pt = point(px(cx_p - a.cos() * ar), px(cy_arch - a.sin() * (ar * 0.72)));
                        if i == 0 { arch.move_to(pt); } else { arch.line_to(pt); }
                    }
                    if let Ok(p) = arch.build() {
                        window.paint_path(p, rgb(0x78716C));
                    }

                    // Left cogwheel telemetry mechanism
                    paint_gear(window, ox + 74.0, oy + 106.0, 26.0, 12, gear_angle, gold, rgba(0xC8A46488).into());
                    // Right cogwheel mechanism
                    paint_gear(window, ox + w - 74.0, oy + 106.0, 26.0, 12, -gear_angle, gold, rgba(0x7DD3FC88).into());

                    // Suspended center crystal globe + weather diorama
                    let orb_r = 38.0;
                    let orb_y = oy + 66.0;
                    let mut orb = PathBuilder::stroke(px(2.0));
                    for i in 0..=36 {
                        let a = (i as f32 / 36.0) * TAU;
                        let p = point(px(cx_p + a.cos() * orb_r), px(orb_y + a.sin() * orb_r));
                        if i == 0 { orb.move_to(p); } else { orb.line_to(p); }
                    }
                    if let Ok(p) = orb.build() {
                        window.paint_path(p, rgba(0xA5F3FCBB));
                    }
                    paint_diorama(
                        window,
                        cx_p - 34.0,
                        orb_y - 30.0,
                        68.0,
                        60.0,
                        pic,
                        elapsed_s,
                        rgb(0xFBBF24).into(),
                        rgba(0xE0F2FEBB).into(),
                        cyan,
                    );
                },
            )
            .size_full();

            div()
                .size_full()
                .relative()
                .rounded(px(24.0))
                .bg(rgba(0x0D111CEE))
                .border_2()
                .border_color(rgba(0xA5F3FC44))
                .p(px(12.0))
                .flex()
                .flex_col()
                .justify_between()
                .child(div().absolute().inset_0().child(gantry_canvas))
                // Top bridge UV pill
                .child(
                    h_flex()
                        .w_full()
                        .justify_center()
                        .child(
                            div()
                                .px(px(10.0))
                                .py(px(2.5))
                                .rounded_full()
                                .bg(rgba(0x1E293BD8))
                                .border_1()
                                .border_color(rgba(0xA5F3FC66))
                                .text_size(px(8.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xE0F2FE))
                                .child(format!("UV INDEX: {:.0} // {}", uv, uv_word(uv))),
                        ),
                )
                // Middle flank telemetry captions + center orb space
                .child(
                    h_flex()
                        .w_full()
                        .items_end()
                        .justify_between()
                        .px(px(10.0))
                        .pt(px(46.0))
                        .child(
                            v_flex()
                                .items_center()
                                .gap(px(42.0))
                                .child(div().text_size(px(7.2)).font_weight(FontWeight::BOLD).text_color(rgb(0xE2E8F0)).child(format!("WIND: {wind_kph:.0} km/h {wind_dir}")))
                                .child(div().text_size(px(7.5)).font_weight(FontWeight::BOLD).text_color(gold).child(format!("HUMIDITY: {humidity}%"))),
                        )
                        .child(
                            v_flex()
                                .items_center()
                                .child(
                                    h_flex()
                                        .items_baseline()
                                        .gap(px(4.0))
                                        .child(div().text_size(px(34.0)).font_weight(FontWeight::BOLD).text_color(rgb(0xE0F2FE)).child(if obs.is_some() { prim_t } else { String::from("--°") }))
                                        .child(div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(violet).child(sec_t)),
                                )
                                .child(div().text_size(px(8.0)).font_weight(FontWeight::BOLD).text_color(rgb(0xCBD5E1)).child(format!("{} • {}", cond.to_uppercase(), place.to_uppercase()))),
                        )
                        .child(
                            v_flex()
                                .items_center()
                                .gap(px(42.0))
                                .child(div().text_size(px(7.2)).font_weight(FontWeight::BOLD).text_color(cyan).child(format!("PRECIP: {precip}%")))
                                .child(div().text_size(px(7.2)).font_weight(FontWeight::BOLD).text_color(gold).child(format!("UV: {uv:.0} • {}", uv_word(uv)))),
                        ),
                )
                // 5-day crystal pod shelf + base plinth
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(5.0))
                        .child(
                            h_flex()
                                .w_full()
                                .gap(px(5.0))
                                .children(daily.into_iter().map(|d| {
                                    let d_pic = plan::weather_picture(d.code, true);
                                    h_flex()
                                        .flex_1()
                                        .px(px(5.0))
                                        .py(px(3.5))
                                        .gap(px(4.0))
                                        .rounded(px(9.0))
                                        .bg(rgba(0x1E293BAA))
                                        .border_1()
                                        .border_color(rgba(0xA5F3FC44))
                                        .items_center()
                                        .justify_center()
                                        .child(Icon::new(pic_icon(d_pic)).size(px(10.0)).text_color(rgb(0xFBBF24)))
                                        .child(
                                            div()
                                                .text_size(px(7.2))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(0xE2E8F0))
                                                .child(format!("{} {}/{}", d.day_label, fmt_temp(d.max_c, temp_f), fmt_temp(d.min_c, temp_f))),
                                        )
                                })),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .px(px(10.0))
                                .py(px(3.5))
                                .rounded(px(7.0))
                                .bg(rgba(0x0F172ACC))
                                .border_1()
                                .border_color(rgba(0xA5F3FC55))
                                .justify_between()
                                .items_center()
                                .child(
                                    div()
                                        .text_size(px(7.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(cyan)
                                        .child(format!("ATMOSPHERIC TELEMETRY • STATION 04 • {updated_label}")),
                                )
                                .child(drag_grip(rgba(0xCBD5E177).into())),
                        ),
                )
                .into_any_element()
        }
        EasyWeatherStyle::TacticalSys04 => {
            let chassis: Hsla = rgb(0x3E413C).into();
            let brass: Hsla = rgb(0xC8A464).into();
            let amber: Hsla = rgb(0xFDBA74).into();
            let (prim_t, sec_t) = fmt_temp_unit(temp_c, temp_f);
            let coords_str = coords
                .map(|(la, lo)| format!("{la:.2}°  {lo:.2}°"))
                .unwrap_or_else(|| String::from("LOCAL SENSOR"));
            let wind_angle = ext.and_then(|e| e.wind_dir_deg).unwrap_or(315) as f32 * TAU / 360.0;

            let mid_canvas = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let w = f32::from(bounds.size.width);
                    let _h = f32::from(bounds.size.height);

                    // Top-right diorama inside OLED screen
                    paint_diorama(
                        window,
                        ox + w - 92.0,
                        oy + 10.0,
                        80.0,
                        68.0,
                        pic,
                        elapsed_s,
                        amber,
                        rgba(0xE7E5E488).into(),
                        rgb(0x7DD3FC).into(),
                    );

                    // Wind Compass Rose (lower-left middle gauge)
                    let cx_w = ox + 36.0;
                    let cy_w = oy + 118.0;
                    let mut c1 = PathBuilder::stroke(px(2.0));
                    for i in 0..=28 {
                        let a = (i as f32 / 28.0) * TAU;
                        let p = point(px(cx_w + a.cos() * 24.0), px(cy_w + a.sin() * 24.0));
                        if i == 0 { c1.move_to(p); } else { c1.line_to(p); }
                    }
                    if let Ok(p) = c1.build() {
                        window.paint_path(p, brass);
                    }
                    let mut needle = PathBuilder::stroke(px(2.2));
                    needle.move_to(point(px(cx_w), px(cy_w)));
                    needle.line_to(point(px(cx_w + wind_angle.sin() * 17.0), px(cy_w - wind_angle.cos() * 17.0)));
                    if let Ok(p) = needle.build() {
                        window.paint_path(p, amber);
                    }

                    // Precipitation plasma arc tube (center)
                    let arc_cx = ox + w * 0.5;
                    let arc_cy = oy + 132.0;
                    let mut bg_arc = PathBuilder::stroke(px(5.0));
                    for i in 0..=24 {
                        let a = -0.75 + (i as f32 / 24.0) * 1.5;
                        let p = point(px(arc_cx + a.sin() * 54.0), px(arc_cy - a.cos() * 54.0));
                        if i == 0 { bg_arc.move_to(p); } else { bg_arc.line_to(p); }
                    }
                    if let Ok(p) = bg_arc.build() {
                        window.paint_path(p, rgba(0x18181BAA));
                    }
                    let p_frac = (precip as f32 / 100.0).clamp(0.05, 1.0);
                    let lit = (p_frac * 24.0).round() as usize;
                    let mut fg_arc = PathBuilder::stroke(px(4.5));
                    for i in 0..=lit {
                        let a = -0.75 + (i as f32 / 24.0) * 1.5;
                        let p = point(px(arc_cx + a.sin() * 54.0), px(arc_cy - a.cos() * 54.0));
                        if i == 0 { fg_arc.move_to(p); } else { fg_arc.line_to(p); }
                    }
                    if let Ok(p) = fg_arc.build() {
                        window.paint_path(p, amber);
                    }

                    // Right Humidity / UV brass gauge ring
                    let cx_h = ox + w - 36.0;
                    let cy_h = oy + 118.0;
                    let mut c2 = PathBuilder::stroke(px(2.0));
                    for i in 0..=28 {
                        let a = (i as f32 / 28.0) * TAU;
                        let p = point(px(cx_h + a.cos() * 24.0), px(cy_h + a.sin() * 24.0));
                        if i == 0 { c2.move_to(p); } else { c2.line_to(p); }
                    }
                    if let Ok(p) = c2.build() {
                        window.paint_path(p, brass);
                    }
                },
            )
            .size_full();

            div()
                .size_full()
                .relative()
                .rounded(px(20.0))
                .bg(chassis)
                .border_2()
                .border_color(rgba(0xC8A46477))
                .p(px(12.0))
                .flex()
                .flex_col()
                .justify_between()
                // Brass side knobs
                .child(div().absolute().left(px(0.0)).top(px(74.0)).w(px(3.5)).h(px(34.0)).rounded_r(px(2.0)).bg(brass))
                .child(div().absolute().right(px(0.0)).top(px(74.0)).w(px(3.5)).h(px(34.0)).rounded_l(px(2.0)).bg(brass))
                // Top brass plaque + city & amber LED
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(2.5))
                                .rounded(px(5.0))
                                .bg(rgb(0x9E804C))
                                .border_1()
                                .border_color(brass)
                                .text_size(px(8.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0x1C1917))
                                .child("WEATHER // SYS-04"),
                        )
                        .child(
                            h_flex()
                                .gap(px(5.0))
                                .items_center()
                                .child(
                                    v_flex()
                                        .items_end()
                                        .child(div().text_size(px(8.0)).font_weight(FontWeight::BOLD).text_color(rgb(0xE7E5E4)).child(place.to_uppercase()))
                                        .child(div().text_size(px(6.8)).text_color(rgba(0xD6D3CD88)).child(coords_str)),
                                )
                                .child(div().size(px(6.0)).rounded_full().bg(amber)),
                        ),
                )
                // Main OLED readout + Middle rotary gauge deck
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(154.0))
                        .child(div().absolute().inset_0().child(mid_canvas))
                        .child(
                            v_flex()
                                .size_full()
                                .justify_between()
                                .child(
                                    div()
                                        .w(px(208.0))
                                        .p(px(10.0))
                                        .rounded(px(10.0))
                                        .bg(rgb(0x1C1D1B))
                                        .border_1()
                                        .border_color(rgba(0xC8A46455))
                                        .flex()
                                        .flex_col()
                                        .child(
                                            h_flex()
                                                .items_baseline()
                                                .gap(px(6.0))
                                                .child(div().text_size(px(34.0)).font_weight(FontWeight::BOLD).text_color(amber).child(if obs.is_some() { prim_t } else { String::from("--°") }))
                                                .child(div().text_size(px(11.0)).text_color(rgba(0xE7E5E499)).child(sec_t)),
                                        )
                                        .child(div().text_size(px(10.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(0xF5F5F4)).child(cond.to_uppercase())),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .px(px(6.0))
                                        .pb(px(10.0))
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            v_flex()
                                                .w(px(62.0))
                                                .items_center()
                                                .child(div().text_size(px(6.5)).text_color(rgba(0xE7E5E4AA)).child("WIND"))
                                                .child(div().text_size(px(8.0)).font_weight(FontWeight::BOLD).text_color(amber).child(format!("{wind_kph:.0} {wind_dir}"))),
                                        )
                                        .child(
                                            div()
                                                .pt(px(26.0))
                                                .text_size(px(7.8))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(rgb(0xE7E5E4))
                                                .child(format!("PRECIPITATION: {precip}%")),
                                        )
                                        .child(
                                            v_flex()
                                                .w(px(62.0))
                                                .items_center()
                                                .child(div().text_size(px(6.5)).text_color(rgba(0xE7E5E4AA)).child("HUMIDITY"))
                                                .child(div().text_size(px(8.5)).font_weight(FontWeight::BOLD).text_color(amber).child(format!("{humidity}%")))
                                                .child(div().text_size(px(6.5)).text_color(rgba(0xD6D3CD88)).child(format!("UV {uv:.0}"))),
                                        ),
                                ),
                        ),
                )
                // 5-day forecast strip + bottom brass footer
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(5.0))
                        .child(
                            h_flex()
                                .w_full()
                                .p(px(5.0))
                                .gap(px(4.0))
                                .rounded(px(8.0))
                                .bg(rgb(0x1C1D1B))
                                .border_1()
                                .border_color(rgba(0xC8A46455))
                                .children(daily.into_iter().map(|d| {
                                    let d_pic = plan::weather_picture(d.code, true);
                                    v_flex()
                                        .flex_1()
                                        .items_center()
                                        .gap(px(2.0))
                                        .child(div().text_size(px(7.5)).font_weight(FontWeight::BOLD).text_color(rgb(0xF5F5F4)).child(d.day_label))
                                        .child(
                                            h_flex()
                                                .gap(px(2.0))
                                                .items_center()
                                                .child(div().text_size(px(7.2)).text_color(amber).child(format!("{}|{}", fmt_temp(d.max_c, temp_f), fmt_temp(d.min_c, temp_f))))
                                                .child(Icon::new(pic_icon(d_pic)).size(px(8.5)).text_color(rgb(0xE7E5E4))),
                                        )
                                })),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .px(px(7.0))
                                        .py(px(2.5))
                                        .rounded(px(4.0))
                                        .bg(rgb(0x272824))
                                        .border_1()
                                        .border_color(rgba(0xC8A46455))
                                        .text_size(px(7.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(0xE7E5E4))
                                        .child(format!("{:02}/{:02}/{}  •  BARO {baro:.0} hPa", lt.month, lt.day, lt.year)),
                                )
                                .child(drag_grip(rgba(0xD6D3CD88).into())),
                        ),
                )
                .into_any_element()
        }
    }
}
