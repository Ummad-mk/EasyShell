//! Carbon-copy desktop Weather Station widgets (3 distinct standalone designs) using cached high-DPI `resvg` vector layers:
//! 1. `GlassHorizon` ("Horizon Glass Weather") — `2396e6c7.png`
//! 2. `AstrolabeStation` ("Aether Celestial Station") — `a14bf56b.jpg` (transparent background outside sculpted gantry & crystal plinth)
//! 3. `TacticalSys04` ("Atmos SYS-04 Barometer") — `df7c79b4.jpg` (6 brass knobs, speaker grille, 4-screw OLED + PCB glass cloud, rotary gauges, 5-day bar)

use std::f32::consts::TAU;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::clock::ClockTime;
use rf_win::weather::{DailyWeather, ExtendedForecast, HourlyWeather, Observation};

use super::plan::{self, WeatherPicture};
use super::widgets_svg::{
    COMMON_DEFS, rasterize_svg, svg_fluted_ring, svg_gear, svg_hex_path, svg_screw, svg_weather_scene, xml_esc,
};
use crate::settings::EasyWeatherStyle;

pub fn weather_size(style: EasyWeatherStyle) -> (f32, f32) {
    match style {
        EasyWeatherStyle::GlassHorizon => (416.0, 232.0),
        EasyWeatherStyle::AstrolabeStation => (456.0, 272.0),
        EasyWeatherStyle::TacticalSys04 => (376.0, 304.0),
    }
}

#[derive(Default)]
pub struct WeatherLayerCache {
    static_key: u64,
    static_img: Option<Arc<RenderImage>>,
    dyn_key: u64,
    dyn_img: Option<Arc<RenderImage>>,
}

fn hash_val(h: impl Hash) -> u64 {
    let mut s = std::collections::hash_map::DefaultHasher::new();
    h.hash(&mut s);
    s.finish()
}

fn fmt_temp(c: f32, temp_f: bool) -> String {
    let v = if temp_f { c * 9.0 / 5.0 + 32.0 } else { c };
    format!("{:.0}°", v)
}

fn fmt_temp_unit(c: f32, temp_f: bool) -> (String, String) {
    let p = if temp_f { format!("{:.0}°F", c * 9.0 / 5.0 + 32.0) } else { format!("{:.0}°C", c) };
    let s = if temp_f { format!("{:.0}°C", c) } else { format!("{:.0}°F", c * 9.0 / 5.0 + 32.0) };
    (p, s)
}

fn wind_cardinal(deg: u16) -> &'static str {
    const DIRS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    DIRS[((deg as usize + 22) / 45) % 8]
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

fn date_upper(lt: ClockTime) -> String {
    let w = rf_win::dock::clock::weekday_index(lt.year, lt.month, lt.day);
    const W_FULL: [&str; 7] = ["SUNDAY", "MONDAY", "TUESDAY", "WEDNESDAY", "THURSDAY", "FRIDAY", "SATURDAY"];
    const M_FULL: [&str; 12] = [
        "JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE",
        "JULY", "AUGUST", "SEPTEMBER", "OCTOBER", "NOVEMBER", "DECEMBER",
    ];
    let m = (lt.month as usize).clamp(1, 12);
    format!("{} • {} {}, {}", W_FULL[w], M_FULL[m - 1], lt.day, lt.year)
}

fn fallback_hourly(obs: Option<Observation>) -> Vec<HourlyWeather> {
    let base_c = obs.map_or(17.0, |o| o.temp_c);
    let labels = ["NOW", "10 PM", "11 PM", "12 AM", "1 AM", "2 AM"];
    let offsets = [0.0, -1.5, -2.8, -4.0, -5.0, -5.6];
    let code = obs.map_or(2, |o| o.code);
    labels
        .iter()
        .zip(offsets.iter())
        .map(|(lbl, d)| HourlyWeather {
            hour_label: (*lbl).to_string(),
            temp_c: base_c + *d,
            code: if *lbl != "NOW" && *d <= -4.5 { 0 } else { code },
            is_day: obs.is_some_and(|o| o.is_day),
            precip_prob: None,
        })
        .collect()
}

fn fallback_daily(obs: Option<Observation>) -> Vec<DailyWeather> {
    let base_c = obs.map_or(22.0, |o| o.temp_c);
    let code = obs.map_or(2, |o| o.code);
    ["MON", "TUE", "WED", "THU", "FRI"]
        .iter()
        .enumerate()
        .map(|(i, d)| DailyWeather {
            day_label: (*d).to_string(),
            max_c: base_c + 2.0 - (i as f32 % 3.0),
            min_c: base_c - 6.0 - (i as f32 % 2.0),
            code: if i == 2 { 61 } else { code },
        })
        .collect()
}

fn svg_mini_weather_glyph(cx: f32, cy: f32, sc: f32, pic: WeatherPicture) -> String {
    match pic {
        WeatherPicture::Sun => format!(
            r##"<circle cx="{cx:.1}" cy="{cy:.1}" r="{:.1}" fill="#FBBF24"/>"##,
            4.5 * sc
        ),
        WeatherPicture::Moon => format!(
            r##"<circle cx="{cx:.1}" cy="{cy:.1}" r="{:.1}" fill="#E0F2FE"/>"##,
            4.2 * sc
        ),
        WeatherPicture::Rain | WeatherPicture::Drizzle | WeatherPicture::Thunder | WeatherPicture::Hail => format!(
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="{:.1}" fill="#CBD5E1"/>
               <line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#7DD3FC" stroke-width="1.1"/>
               <line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#7DD3FC" stroke-width="1.1"/>"##,
            cx - 5.5 * sc, cy - 3.0 * sc, 11.0 * sc, 5.0 * sc, 2.5 * sc,
            cx - 2.0 * sc, cy + 3.0 * sc, cx - 3.0 * sc, cy + 6.0 * sc,
            cx + 2.5 * sc, cy + 3.0 * sc, cx + 1.5 * sc, cy + 6.0 * sc,
        ),
        WeatherPicture::Snow => format!(
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="{:.1}" fill="#E2E8F0"/>
               <circle cx="{:.1}" cy="{:.1}" r="1.2" fill="#FFFFFF"/>
               <circle cx="{:.1}" cy="{:.1}" r="1.2" fill="#FFFFFF"/>"##,
            cx - 5.5 * sc, cy - 3.0 * sc, 11.0 * sc, 5.0 * sc, 2.5 * sc,
            cx - 2.5 * sc, cy + 4.5 * sc, cx + 2.5 * sc, cy + 4.5 * sc,
        ),
        WeatherPicture::CloudSun | WeatherPicture::CloudMoon => format!(
            r##"<circle cx="{:.1}" cy="{:.1}" r="{:.1}" fill="#FBBF24"/>
               <rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="{:.1}" fill="#E2E8F0" opacity="0.92"/>"##,
            cx + 3.2 * sc, cy - 2.4 * sc, 3.2 * sc,
            cx - 5.5 * sc, cy - 1.2 * sc, 10.5 * sc, 5.0 * sc, 2.5 * sc,
        ),
        _ => format!(
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="{:.1}" fill="#E2E8F0"/>"##,
            cx - 5.5 * sc, cy - 2.2 * sc, 11.0 * sc, 5.2 * sc, 2.5 * sc
        ),
    }
}

fn build_static_svg(style: EasyWeatherStyle) -> (String, f32, f32) {
    let (w, h) = weather_size(style);
    let body = match style {
        EasyWeatherStyle::TacticalSys04 => {
            // Exact carbon copy of df7c79b4.jpg: 6 brass knobs, 30 speaker holes, riveted WEATHER // SYS-04 plaque,
            // full-width 4-screw OLED glass cutout with brass ring window, fluted compass/humidity bezels, curved glass precip tube + ticks, 5-day screwed shelf, bottom date pill!
            let mut holes = String::new();
            for row in 0..3 {
                for col in 0..10 {
                    let hx = 166.0 + col as f32 * 5.6;
                    let hy = 23.0 + row as f32 * 4.8;
                    holes.push_str(&format!(r##"<circle cx="{hx:.1}" cy="{hy:.1}" r="1.35" fill="#171815"/>"##));
                }
            }
            // Precipitation graduated ticks along lower arch of centered tube (arc centered (188, 252), r=104)
            let mut p_ticks = String::new();
            for i in 0..=24 {
                let a = -0.58 + (i as f32 / 24.0) * 1.16;
                let major = i % 6 == 0;
                let r1 = 96.0;
                let r2 = if major { 90.0 } else { 92.5 };
                p_ticks.push_str(&format!(
                    r##"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="#9CA3AF" stroke-width="{}" opacity="0.72"/>"##,
                    188.0 + a.sin() * r1, 252.0 - a.cos() * r1,
                    188.0 + a.sin() * r2, 252.0 - a.cos() * r2,
                    if major { "1.2" } else { "0.8" }
                ));
            }
            // Humidity radial micro ticks around right gauge (cx=316, cy=183)
            let mut h_ticks = String::new();
            for i in 0..36 {
                let a = (i as f32 / 36.0) * TAU;
                h_ticks.push_str(&format!(
                    r##"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="#A8A29E" stroke-width="0.9" opacity="0.55"/>"##,
                    316.0 + a.cos() * 23.5, 183.0 + a.sin() * 23.5,
                    316.0 + a.cos() * 26.5, 183.0 + a.sin() * 26.5,
                ));
            }
            format!(
                r##"<defs>
                    {COMMON_DEFS}
                    <linearGradient id="sysOled" x1="0%" y1="0%" x2="0%" y2="100%">
                      <stop offset="0%" stop-color="#1E1F1D"/><stop offset="100%" stop-color="#121312"/>
                    </linearGradient>
                  </defs>
                  <!-- Top knurled brass thumb dials & Left/Right machined hardware lugs -->
                  <rect x="64" y="2" width="46" height="9" rx="3" fill="url(#gBrass)" stroke="#4A3A1D" stroke-width="0.9"/>
                  <rect x="266" y="2" width="46" height="9" rx="3" fill="url(#gBrass)" stroke="#4A3A1D" stroke-width="0.9"/>
                  <rect x="1" y="42" width="7" height="14" rx="2" fill="url(#gBrass)"/>
                  <rect x="1" y="106" width="7" height="44" rx="3" fill="url(#gBrass)"/>
                  <rect x="1" y="226" width="7" height="28" rx="3" fill="url(#gBrass)"/>
                  <rect x="368" y="42" width="7" height="28" rx="3" fill="url(#gBrass)"/>
                  <rect x="368" y="106" width="7" height="44" rx="3" fill="url(#gBrass)"/>
                  <rect x="368" y="226" width="7" height="28" rx="3" fill="url(#gBrass)"/>
                  <!-- Outer chamfered olive-charcoal aluminum frame -->
                  <rect x="7" y="9" width="362" height="286" rx="22" fill="url(#gOlive)" stroke="#85877E" stroke-width="1.6"/>
                  <rect x="12" y="14" width="352" height="276" rx="18" fill="none" stroke="rgba(0,0,0,0.55)" stroke-width="1.4"/>
                  <!-- Header riveted brass nameplate + speaker dots + LED bezel -->
                  <rect x="21" y="20" width="134" height="21" rx="9" fill="url(#gBrassH)" stroke="#42341A" stroke-width="1"/>
                  {sp1}{sp2}
                  <text x="88" y="34" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="9" font-weight="700" letter-spacing="0.4" fill="#1C1917">WEATHER // SYS-04</text>
                  {holes}
                  <circle cx="346" cy="31" r="6" fill="#2A2216" stroke="url(#gBrass)" stroke-width="1.2"/>
                  <circle cx="346" cy="31" r="3.4" fill="#FBBF77" filter="url(#fBlurSoft)"/>
                  <circle cx="346" cy="31" r="2.8" fill="#FEF3C7"/>
                  <!-- Full-width recessed dark OLED display panel + 4 corner brass screws -->
                  <rect x="21" y="49" width="334" height="92" rx="10" fill="url(#sysOled)" stroke="#52524E" stroke-width="1.3"/>
                  {os1}{os2}{os3}{os4}
                  <!-- Circular brass diorama housing inside OLED glass (right side) -->
                  <circle cx="272" cy="95" r="41" fill="#141513" stroke="url(#gBrass)" stroke-width="3.2"/>
                  <circle cx="272" cy="95" r="36.5" fill="none" stroke="rgba(255,255,255,0.22)" stroke-width="0.9"/>
                  <!-- Left Fluted Brass Wind Compass Dial -->
                  {flute_w}
                  <circle cx="60" cy="183" r="31" fill="#171816" stroke="url(#gBrass)" stroke-width="2.4"/>
                  <circle cx="60" cy="183" r="26.5" fill="none" stroke="rgba(200,164,100,0.4)" stroke-width="0.8"/>
                  <text x="60" y="161" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="6.4" font-weight="700" fill="#E7E5E4">N</text>
                  <text x="86.0" y="185.5" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="6.4" font-weight="700" fill="#E7E5E4">E</text>
                  <text x="60" y="210" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="6.4" font-weight="700" fill="#E7E5E4">S</text>
                  <text x="34.0" y="185.5" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="6.4" font-weight="700" fill="#E7E5E4">W</text>
                  <!-- Center Curved Glass Precipitation Plasma Channel & ticks -->
                  <path d="M 122 174 Q 188 144 254 174" fill="none" stroke="#64748B" stroke-width="11" stroke-linecap="round" opacity="0.45"/>
                  <path d="M 122 174 Q 188 144 254 174" fill="none" stroke="#141513" stroke-width="8" stroke-linecap="round"/>
                  {p_ticks}
                  <text x="122" y="196" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="7" fill="#D6D3CD">0%</text>
                  <text x="254" y="196" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="7" fill="#D6D3CD">100%</text>
                  <!-- Right Fluted Brass Humidity & UV Dial -->
                  {flute_h}
                  <circle cx="316" cy="183" r="31" fill="#171816" stroke="url(#gBrass)" stroke-width="2.4"/>
                  {h_ticks}
                  <!-- Lower 5-Day Screwed Forecast Panel + bottom orange reflection line -->
                  <rect x="21" y="224" width="334" height="42" rx="7" fill="#1A1B19" stroke="#52524E" stroke-width="1.2"/>
                  <line x1="64" y1="266" x2="312" y2="266" stroke="#F59E0B" stroke-width="1.4" opacity="0.55" filter="url(#fBlurSoft)"/>
                  {ds1}{ds2}
                  <line x1="88" y1="230" x2="88" y2="260" stroke="rgba(255,255,255,0.12)" stroke-width="1"/>
                  <line x1="155" y1="230" x2="155" y2="260" stroke="rgba(255,255,255,0.12)" stroke-width="1"/>
                  <line x1="221" y1="230" x2="221" y2="260" stroke="rgba(255,255,255,0.12)" stroke-width="1"/>
                  <line x1="288" y1="230" x2="288" y2="260" stroke="rgba(255,255,255,0.12)" stroke-width="1"/>
                  <!-- Bottom left screwed date plaque + right BARO/Battery micro icons -->
                  <rect x="21" y="272" width="166" height="17" rx="4" fill="#232421" stroke="#444640" stroke-width="1"/>
                  {bs1}{bs2}
                  <!-- Micro Calendar, Thermometer & Battery glyphs on bottom-right matching df7c79b4.jpg -->
                  <rect x="234" y="271.5" width="7" height="7" rx="1.2" fill="none" stroke="#D6D3CD" stroke-width="0.9"/>
                  <line x1="234" y1="274" x2="241" y2="274" stroke="#D6D3CD" stroke-width="0.8"/>
                  <line x1="246.5" y1="272" x2="246.5" y2="278" stroke="#D6D3CD" stroke-width="1.4" stroke-linecap="round"/>
                  <rect x="339" y="272" width="11" height="6" rx="1.2" fill="none" stroke="#D6D3CD" stroke-width="0.9"/>
                  <rect x="340.5" y="273.5" width="7" height="3" fill="#D6D3CD"/>
                  <rect x="350.5" y="273.8" width="1.5" height="2.4" fill="#D6D3CD"/>
                  <text x="355" y="288" text-anchor="end" font-family="Segoe UI, sans-serif" font-size="5.6" letter-spacing="0.3" fill="#A8A29E">STATION 04 // METEOROLOGICAL MODULE</text>"##,
                sp1 = svg_screw(28.0, 30.5, 2.3, true, 0.3),
                sp2 = svg_screw(148.0, 30.5, 2.3, true, -0.4),
                os1 = svg_screw(29.0, 57.0, 2.4, true, 0.5),
                os2 = svg_screw(347.0, 57.0, 2.4, true, -0.2),
                os3 = svg_screw(29.0, 133.0, 2.4, true, -0.3),
                os4 = svg_screw(347.0, 133.0, 2.4, true, 0.6),
                flute_w = svg_fluted_ring(60.0, 183.0, 35.0, 60, "#E5C88B", "#523F1F"),
                flute_h = svg_fluted_ring(316.0, 183.0, 35.0, 60, "#E5C88B", "#523F1F"),
                ds1 = svg_screw(27.0, 245.0, 2.2, true, 0.2),
                ds2 = svg_screw(349.0, 245.0, 2.2, true, -0.4),
                bs1 = svg_screw(28.0, 280.5, 2.0, true, 0.4),
                bs2 = svg_screw(180.0, 280.5, 2.0, true, -0.5),
            )
        }
        EasyWeatherStyle::AstrolabeStation => {
            // Exact copy of a14bf56b.jpg: Transparent silhouette outside sculptural titanium astrolabe arch + prism crystal plinth
            // Horizontal iridescent crystal struts connecting double arch ribs, upper telescoping emitter pistons, central levitating orb frame, 5 crystal hex pods!
            let hexes: String = (0..5)
                .map(|i| {
                    let hx = 104.0 + i as f32 * 62.0;
                    let d = svg_hex_path(hx, 195.0, 13.0, false);
                    format!(r##"<path d="{d}" fill="rgba(15,23,42,0.88)" stroke="url(#gPrismEdge)" stroke-width="1.5"/>"##)
                })
                .collect();
            format!(
                r##"<defs>
                    {COMMON_DEFS}
                    <linearGradient id="asArch" x1="0%" y1="0%" x2="100%" y2="0%">
                      <stop offset="0%" stop-color="#57534E"/><stop offset="50%" stop-color="#A8A29E"/><stop offset="100%" stop-color="#57534E"/>
                    </linearGradient>
                    <linearGradient id="asPlinth" x1="0%" y1="0%" x2="100%" y2="100%">
                      <stop offset="0%" stop-color="#64748B" stop-opacity="0.72"/>
                      <stop offset="50%" stop-color="#1E293B" stop-opacity="0.86"/>
                      <stop offset="100%" stop-color="#334155" stop-opacity="0.76"/>
                    </linearGradient>
                    <radialGradient id="asOrbGlass" cx="38%" cy="32%" r="62%">
                      <stop offset="0%" stop-color="#FFFFFF" stop-opacity="0.32"/>
                      <stop offset="45%" stop-color="#38BDF8" stop-opacity="0.16"/>
                      <stop offset="88%" stop-color="#0F172A" stop-opacity="0.72"/>
                      <stop offset="100%" stop-color="#E0F2FE" stop-opacity="0.55"/>
                    </radialGradient>
                  </defs>
                  <!-- Sweeping double observatory gantry arches -->
                  <path d="M 48 232 C 48 92 122 10 228 10 C 334 10 408 92 408 232" fill="none" stroke="url(#asArch)" stroke-width="7.5" stroke-linecap="round"/>
                  <path d="M 74 232 C 74 108 136 28 228 28 C 320 28 382 108 382 232" fill="none" stroke="#78716C" stroke-width="5.5" stroke-linecap="round"/>
                  <!-- Glow crystal rib spacer blocks connecting inner & outer arch -->
                  <rect x="44" y="102" width="30" height="7" rx="3" fill="rgba(103,232,249,0.55)" stroke="#E0F2FE" stroke-width="0.9"/>
                  <rect x="41" y="140" width="36" height="9" rx="4" fill="rgba(192,132,252,0.55)" stroke="#E0F2FE" stroke-width="0.9"/>
                  <rect x="47" y="178" width="28" height="7" rx="3" fill="rgba(103,232,249,0.55)" stroke="#E0F2FE" stroke-width="0.9"/>
                  <rect x="382" y="102" width="30" height="7" rx="3" fill="rgba(103,232,249,0.55)" stroke="#E0F2FE" stroke-width="0.9"/>
                  <rect x="379" y="140" width="36" height="9" rx="4" fill="rgba(192,132,252,0.55)" stroke="#E0F2FE" stroke-width="0.9"/>
                  <rect x="381" y="178" width="28" height="7" rx="3" fill="rgba(103,232,249,0.55)" stroke="#E0F2FE" stroke-width="0.9"/>
                  <!-- Left & Right telescoping brass/crystal orb clamp pistons -->
                  <line x1="126" y1="45" x2="152" y2="74" stroke="url(#gBrass)" stroke-width="4.2" stroke-linecap="round"/>
                  <ellipse cx="139" cy="59.5" rx="9" ry="4" transform="rotate(-44 139 59.5)" fill="rgba(165,243,252,0.55)" stroke="#E0F2FE" stroke-width="0.9"/>
                  <line x1="152" y1="74" x2="177" y2="74" stroke="url(#gBrass)" stroke-width="4" stroke-linecap="round"/>
                  <ellipse cx="179" cy="74" rx="4" ry="15" fill="rgba(165,243,252,0.45)" stroke="#E0F2FE" stroke-width="1"/>
                  <line x1="330" y1="45" x2="304" y2="74" stroke="url(#gBrass)" stroke-width="4.2" stroke-linecap="round"/>
                  <ellipse cx="317" cy="59.5" rx="9" ry="4" transform="rotate(44 317 59.5)" fill="rgba(165,243,252,0.55)" stroke="#E0F2FE" stroke-width="0.9"/>
                  <line x1="304" y1="74" x2="279" y2="74" stroke="url(#gBrass)" stroke-width="4" stroke-linecap="round"/>
                  <ellipse cx="277" cy="74" rx="4" ry="15" fill="rgba(165,243,252,0.45)" stroke="#E0F2FE" stroke-width="1"/>
                  <!-- Top faceted crystal bridge bar (widened cleanly) -->
                  <polygon points="150,18 306,18 314,26 306,34 150,34 142,26" fill="rgba(15,23,42,0.92)" stroke="url(#gPrismEdge)" stroke-width="1.3"/>
                  <!-- Central Levitating Sphere back darkened glass -->
                  <circle cx="228" cy="76" r="42" fill="#0B1120"/>
                  <!-- Left Rotary Cogwheel Dial with wide annular ring band for curved labels -->
                  <circle cx="116" cy="134" r="42.5" fill="rgba(11,16,28,0.94)" stroke="url(#gBrass)" stroke-width="1.8"/>
                  <circle cx="116" cy="134" r="28" fill="none" stroke="rgba(165,243,252,0.45)" stroke-width="1"/>
                  <!-- Right Fluid Plasma Channel & Cogwheel Frame (tube recessed cleanly inside r=26) -->
                  <circle cx="340" cy="134" r="42.5" fill="rgba(11,16,28,0.92)" stroke="rgba(103,232,249,0.55)" stroke-width="1.8"/>
                  <circle cx="340" cy="134" r="28" fill="none" stroke="rgba(165,243,252,0.35)" stroke-width="1"/>
                  <path d="M 314 132 C 314 114 328 108 340 108" fill="none" stroke="rgba(103,232,249,0.30)" stroke-width="5.5" stroke-linecap="round"/>
                  <!-- Sweeping frosted crystal 5-day curved shelf above plinth -->
                  <polygon points="68,200 388,200 400,226 56,226" fill="rgba(30,41,59,0.68)" stroke="url(#gPrismEdge)" stroke-width="1.3"/>
                  {hexes}
                  <!-- Heavy beveled Crystal Trapezoidal Base Plinth & Widened Marquee Pill -->
                  <polygon points="44,230 412,230 434,264 22,264" fill="url(#asPlinth)" stroke="url(#gPrismEdge)" stroke-width="1.8"/>
                  <rect x="82" y="240" width="292" height="17" rx="8" fill="rgba(10,14,26,0.88)" stroke="url(#gPrismEdge)" stroke-width="1.1"/>
                  <clipPath id="asOrbClip"><circle cx="228" cy="76" r="40"/></clipPath>"##
            )
        }
        EasyWeatherStyle::GlassHorizon => {
            // Exact carbon copy of 2396e6c7.png: midnight slate glass card + subtle contour topography + 6 hour glass cells rail
            let mut contours = String::new();
            for line in 0..5 {
                let y = 32.0 + line as f32 * 24.0;
                contours.push_str(&format!(
                    r##"<path d="M 8 {y:.1} C 110 {:.1} 260 {:.1} 408 {:.1}" fill="none" stroke="rgba(148,163,184,0.12)" stroke-width="1.1"/>"##,
                    y - 18.0, y + 20.0, y - 8.0
                ));
            }
            format!(
                r##"<defs>
                    {COMMON_DEFS}
                    <linearGradient id="ghBg" x1="0%" y1="0%" x2="100%" y2="100%">
                      <stop offset="0%" stop-color="#1E293B" stop-opacity="0.93"/>
                      <stop offset="100%" stop-color="#0F172A" stop-opacity="0.95"/>
                    </linearGradient>
                  </defs>
                  <rect x="4" y="4" width="408" height="224" rx="22" fill="url(#ghBg)" stroke="rgba(147,197,253,0.45)" stroke-width="1.8"/>
                  <line x1="60" y1="5" x2="356" y2="5" stroke="#BAE6FD" stroke-width="2" opacity="0.65"/>
                  <line x1="60" y1="227" x2="356" y2="227" stroke="#38BDF8" stroke-width="2" opacity="0.5"/>
                  {contours}
                  <!-- Connecting hairline behind 6 hourly pills -->
                  <line x1="40" y1="168" x2="376" y2="168" stroke="rgba(148,163,184,0.32)" stroke-width="1.2"/>"##
            )
        }
    };
    (format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{body}</svg>"#), w, h)
}

fn build_dynamic_svg(
    style: EasyWeatherStyle,
    obs: Option<Observation>,
    ext: Option<&ExtendedForecast>,
    coords: Option<(f64, f64)>,
    updated_at: Option<Instant>,
    city: &str,
    temp_f: bool,
    lt: ClockTime,
    elapsed_s: f32,
) -> (String, f32, f32) {
    let (w, h) = weather_size(style);
    let pic = obs.map_or(WeatherPicture::CloudSun, |o| plan::weather_picture(o.code, o.is_day));
    let cond = obs
        .map(|o| super::weather_text::code_label_en(o.code))
        .unwrap_or("Partly Cloudy")
        .to_string();
    let place = if city.trim().is_empty() { String::from("Local Weather") } else { city.trim().to_string() };
    let temp_c = obs.map_or(17.0, |o| o.temp_c);
    let high_c = ext.and_then(|e| e.high_c).unwrap_or(temp_c + 3.0);
    let low_c = ext.and_then(|e| e.low_c).unwrap_or(temp_c - 5.0);
    let feels_c = ext.and_then(|e| e.feels_like_c).unwrap_or(temp_c - 1.0);
    let wind_kph = ext.and_then(|e| e.wind_kph).unwrap_or(14.0);
    let wind_deg = ext.and_then(|e| e.wind_dir_deg).unwrap_or(315);
    let wind_dir = wind_cardinal(wind_deg);
    let humidity = ext.and_then(|e| e.humidity_pct).unwrap_or(64);
    let precip = ext.and_then(|e| e.precip_prob).unwrap_or(15);
    let uv = ext.and_then(|e| e.uv_index).unwrap_or(3.0);
    let baro = ext.and_then(|e| e.pressure_hpa).unwrap_or(1014.0);
    let (prim_t, sec_t) = fmt_temp_unit(temp_c, temp_f);

    let updated_label = match updated_at {
        Some(at) => {
            let mins = at.elapsed().as_secs() / 60;
            if mins == 0 { String::from("Updated just now") } else { format!("Updated {mins} min ago") }
        }
        None => String::from("Syncing telemetry..."),
    };

    let hourly: Vec<HourlyWeather> = ext
        .filter(|e| !e.hourly.is_empty())
        .map(|e| e.hourly.iter().take(6).cloned().collect())
        .unwrap_or_else(|| fallback_hourly(obs));
    let daily: Vec<DailyWeather> = ext
        .filter(|e| !e.daily.is_empty())
        .map(|e| e.daily.iter().take(5).cloned().collect())
        .unwrap_or_else(|| fallback_daily(obs));

    let body = match style {
        EasyWeatherStyle::TacticalSys04 => {
            let coords_s = xml_esc(
                &coords
                    .map(|(la, lo)| format!("{:.2}°{} • {:.2}°{}", la.abs(), if la >= 0.0 { 'N' } else { 'S' }, lo.abs(), if lo >= 0.0 { 'E' } else { 'W' }))
                    .unwrap_or_else(|| String::from("LOCAL SENSOR")),
            );
            let place_s = xml_esc(&place.to_uppercase());
            let cond_s = xml_esc(&cond.to_uppercase());
            let main_temp = xml_esc(&if obs.is_some() { prim_t } else { String::from("--°") });
            let alt_temp = xml_esc(&sec_t);
            let date_txt = xml_esc(&date_upper(lt));

            // Diorama clipped inside right circular brass window (cx=272, cy=95, r=36.5)
            let diorama = svg_weather_scene(271.0, 96.0, 0.84, pic, elapsed_s, true, false);

            // Compass directional arrow (`wind_deg`) inside compass dial (cx=60, cy=183)
            let w_rad = wind_deg as f32 * TAU / 360.0;
            let arrow_x = 60.0 + w_rad.sin() * 20.5;
            let arrow_y = 183.0 - w_rad.cos() * 20.5;
            let tail_x = 60.0 + w_rad.sin() * 14.0;
            let tail_y = 183.0 - w_rad.cos() * 14.0;

            // Curved amber plasma fill on centered precip arc (`Q` bezier control M 122 174 Q 188 144 254 174)
            let pf = (precip as f32 / 100.0).clamp(0.06, 1.0);
            // Approximate quad bezier point at `pf`
            let bx = (1.0 - pf).powi(2) * 122.0 + 2.0 * (1.0 - pf) * pf * 188.0 + pf * pf * 254.0;
            let by = (1.0 - pf).powi(2) * 174.0 + 2.0 * (1.0 - pf) * pf * 144.0 + pf * pf * 174.0;
            let ctrl_x = (1.0 - pf) * 122.0 + pf * 188.0;
            let ctrl_y = (1.0 - pf) * 174.0 + pf * 144.0;

            let mut day_cells = String::new();
            for (i, d) in daily.iter().enumerate() {
                let col_cx = 54.0 + i as f32 * 67.0;
                let d_pic = plan::weather_picture(d.code, true);
                let d_lbl = xml_esc(&d.day_label);
                let hl = xml_esc(&format!("{} | {}", fmt_temp(d.max_c, temp_f), fmt_temp(d.min_c, temp_f)));
                let glyph = svg_mini_weather_glyph(col_cx + 18.0, 253.0, 0.72, d_pic);
                day_cells.push_str(&format!(
                    r##"<text x="{col_cx:.1}" y="239" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="9" font-weight="700" fill="#F5F5F4">{d_lbl}</text>
                       <text x="{:.1}" y="255" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="8" font-weight="600" fill="#FDBA74">{hl}</text>
                       {glyph}"##,
                    col_cx - 7.0
                ));
            }

            format!(
                r##"<defs>{COMMON_DEFS}</defs>
                <clipPath id="sysOrbClip"><circle cx="272" cy="95" r="36.5"/></clipPath>
                <text x="334" y="29" text-anchor="end" font-family="Segoe UI, sans-serif" font-size="8.2" font-weight="700" fill="#F5F5F4">{place_s}</text>
                <text x="334" y="39" text-anchor="end" font-family="Segoe UI, sans-serif" font-size="6.8" fill="#D6D3CD">{coords_s}</text>
                <text x="36" y="106" font-family="Segoe UI, sans-serif" font-size="50" font-weight="700" fill="url(#gAmberGlow)" filter="url(#fGlowStrong)">{main_temp}<tspan dx="5" font-size="13.5" font-weight="600" fill="#D6D3CD">{alt_temp}</tspan></text>
                <text x="36" y="129" font-family="Segoe UI, sans-serif" font-size="12.5" font-weight="600" letter-spacing="0.4" fill="#F5F5F4">{cond_s}</text>
                <g clip-path="url(#sysOrbClip)">{diorama}</g>
                <!-- Compass Wind Pointer + Readout -->
                <line x1="{tail_x:.1}" y1="{tail_y:.1}" x2="{arrow_x:.1}" y2="{arrow_y:.1}" stroke="#FDBA74" stroke-width="2.0" stroke-linecap="round"/>
                <circle cx="{arrow_x:.1}" cy="{arrow_y:.1}" r="2.6" fill="#FEF3C7"/>
                <text x="60" y="176" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="5.6" fill="#D6D3CD">WIND:</text>
                <text x="60" y="185" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="6.8" font-weight="700" fill="#FFFFFF">{wind_kph:.0} km/h</text>
                <text x="60" y="194.5" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="6.4" font-weight="700" fill="#FDBA74">{wind_dir}</text>
                <!-- Curved Amber Plasma Fill inside Precipitation Channel -->
                <path d="M 122 174 Q {ctrl_x:.1} {ctrl_y:.1} {bx:.1} {by:.1}" fill="none" stroke="#FBBF77" stroke-width="5.2" stroke-linecap="round" filter="url(#fGlowStrong)"/>
                <circle cx="{bx:.1}" cy="{by:.1}" r="3.4" fill="#FFFBEB"/>
                <text x="188" y="196" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="8" font-weight="700" fill="#F5F5F4">PRECIPITATION: {precip}%</text>
                <!-- Humidity / UV Gauge Readout -->
                <text x="316" y="175" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="5.8" fill="#D6D3CD">HUMIDITY:</text>
                <text x="316" y="187.5" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="11" font-weight="700" fill="#FFFFFF">{humidity}%</text>
                <text x="316" y="197.5" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="5.8" fill="#FDBA74">UV INDEX: {uv:.0}</text>
                <!-- 5-Day Forecast Row -->
                {day_cells}
                <!-- Bottom Plaque & Baro Readout -->
                <text x="104" y="283.5" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="7.2" font-weight="600" fill="#E7E5E4">{date_txt}</text>
                <text x="334" y="278.5" text-anchor="end" font-family="Segoe UI, sans-serif" font-size="7.6" font-weight="600" fill="#E7E5E4">BARO: {baro:.0} hPa</text>"##
            )
        }
        EasyWeatherStyle::AstrolabeStation => {
            // Live orb scene clipped cleanly inside central glass sphere (`#asOrbClip`) + rotating cogwheel dials + curved `textPath`!
            let orb_scene = svg_weather_scene(227.0, 77.0, 0.85, pic, elapsed_s, false, true);
            let cog_left = svg_gear(116.0, 134.0, 21.0, 12, 6, elapsed_s * 0.45, "url(#gBrass)", "#4A3A1D", "#0B101C");
            let cog_right = svg_gear(340.0, 134.0, 21.0, 12, 6, -elapsed_s * 0.45, "url(#gBrass)", "#4A3A1D", "#0B101C");
            let needle_a = ((wind_kph / 50.0).clamp(0.1, 0.95)) * TAU - std::f32::consts::PI;
            let nx = 116.0 + needle_a.cos() * 23.0;
            let ny = 134.0 + needle_a.sin() * 23.0;

            let bridge_txt = xml_esc(&format!("UV INDEX: {:.0} // {}", uv, uv_word(uv)));
            let wind_arc = xml_esc(&format!("WIND: {wind_kph:.0} km/h {wind_dir}"));
            let hum_arc = xml_esc(&format!("HUMIDITY: {humidity}%"));
            let precip_arc = xml_esc(&format!("PRECIPITATION: {precip}%"));
            let uv_arc = xml_esc(&format!("UV INDEX: {uv:.0} • {}", uv_word(uv)));
            let main_t = xml_esc(&if obs.is_some() { prim_t } else { String::from("--°") });
            let alt_t = xml_esc(&sec_t);
            let sub_txt = xml_esc(&format!("{} • {}", cond.to_uppercase(), place.to_uppercase()));
            let marquee = xml_esc(&format!("ATMOSPHERIC TELEMETRY • STATION 04 • {}", updated_label.to_uppercase()));

            let mut pod_rows = String::new();
            for (i, d) in daily.iter().enumerate() {
                let hx = 104.0 + i as f32 * 62.0;
                let d_pic = plan::weather_picture(d.code, true);
                let glyph = svg_mini_weather_glyph(hx, 195.0, 0.85, d_pic);
                let cap = xml_esc(&format!("{} • {}/{}", d.day_label, fmt_temp(d.max_c, temp_f), fmt_temp(d.min_c, temp_f)));
                pod_rows.push_str(&format!(
                    r##"{glyph}
                       <text x="{hx:.1}" y="220" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="7.4" font-weight="600" fill="#E2E8F0">{cap}</text>"##
                ));
            }

            format!(
                r##"<defs>{COMMON_DEFS}</defs>
                <path id="asWindArc" d="M 80.5 134 A 35.5 35.5 0 0 1 151.5 134" fill="none"/>
                <path id="asHumArc" d="M 80.5 134 A 35.5 35.5 0 0 0 151.5 134" fill="none"/>
                <path id="asPrecipArc" d="M 304.5 134 A 35.5 35.5 0 0 1 375.5 134" fill="none"/>
                <path id="asUvArc" d="M 304.5 134 A 35.5 35.5 0 0 0 375.5 134" fill="none"/>
                <clipPath id="asOrbClip"><circle cx="228" cy="76" r="40"/></clipPath>
                <!-- Top crystal crest text -->
                <text x="228" y="28.5" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="6.8" font-weight="700" fill="#E0F2FE">{bridge_txt}</text>
                <!-- Clipped levitating crystal weather orb + crescent rim highlight -->
                <g clip-path="url(#asOrbClip)">{orb_scene}</g>
                <circle cx="228" cy="76" r="40" fill="none" stroke="rgba(165,243,252,0.75)" stroke-width="1.8"/>
                <path d="M 196 58 A 36 36 0 0 1 248 42" fill="none" stroke="rgba(255,255,255,0.55)" stroke-width="2.4" stroke-linecap="round"/>
                <!-- Left Rotating Cogwheel + Compass Needle + Centered Channel Curved Labels -->
                {cog_left}
                <line x1="116" y1="134" x2="{nx:.1}" y2="{ny:.1}" stroke="#7DD3FC" stroke-width="2.4" stroke-linecap="round"/>
                <circle cx="116" cy="134" r="3" fill="#E0F2FE"/>
                <text font-family="Segoe UI, sans-serif" font-size="5.6" font-weight="700" fill="#E2E8F0" dominant-baseline="central">
                  <textPath href="#asWindArc" startOffset="50%" text-anchor="middle">{wind_arc}</textPath>
                </text>
                <text font-family="Segoe UI, sans-serif" font-size="5.6" font-weight="700" fill="#FDE68A" dominant-baseline="central">
                  <textPath href="#asHumArc" startOffset="50%" text-anchor="middle">{hum_arc}</textPath>
                </text>
                <!-- Right Rotating Cogwheel + Centered Channel Curved Labels -->
                {cog_right}
                <path d="M 314 132 C 314 114 328 108 338 108" fill="none" stroke="#67E8F9" stroke-width="3.6" stroke-linecap="round" filter="url(#fGlowStrong)"/>
                <text font-family="Segoe UI, sans-serif" font-size="5.6" font-weight="700" fill="#BAE6FD" dominant-baseline="central">
                  <textPath href="#asPrecipArc" startOffset="50%" text-anchor="middle">{precip_arc}</textPath>
                </text>
                <text font-family="Segoe UI, sans-serif" font-size="5.6" font-weight="700" fill="#FDE68A" dominant-baseline="central">
                  <textPath href="#asUvArc" startOffset="50%" text-anchor="middle">{uv_arc}</textPath>
                </text>
                <!-- Center Big Pastel Gradient Temp -->
                <text x="228" y="156" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="38" font-weight="700" fill="url(#gPrismNum)" filter="url(#fGlowStrong)">{main_t}<tspan dx="3" font-size="11.5" font-weight="600" fill="#E0F2FE">{alt_t}</tspan></text>
                <text x="228" y="170" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="7.2" font-weight="700" letter-spacing="0.3" fill="#CBD5E1">{sub_txt}</text>
                <!-- 5 Day Pods & Plinth Bar -->
                {pod_rows}
                <text x="228" y="251.5" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="6.8" font-weight="600" letter-spacing="0.35" fill="#E0F2FE">{marquee}</text>"##
            )
        }
        EasyWeatherStyle::GlassHorizon => {
            let place_s = xml_esc(&place);
            let cond_s = xml_esc(&cond);
            let main_t = xml_esc(&if obs.is_some() { fmt_temp(temp_c, temp_f) } else { String::from("--°") });
            let sub_hl = xml_esc(&format!("H: {}   L: {}   Feels like {}", fmt_temp(high_c, temp_f), fmt_temp(low_c, temp_f), fmt_temp(feels_c, temp_f)));
            let tel_row = xml_esc(&format!("{precip}%  •  {wind_kph:.0} km/h {wind_dir}  •  {humidity}%  •  UV {uv:.0}"));
            let footer = xml_esc(&format!("Local Weather  •  {updated_label}"));
            let diorama = svg_weather_scene(340.0, 62.0, 1.25, pic, elapsed_s, false, false);

            let mut pills = String::new();
            for (idx, h) in hourly.iter().enumerate() {
                let x = 20.0 + idx as f32 * 64.0;
                let is_now = idx == 0;
                let h_pic = plan::weather_picture(h.code, true);
                let h_lbl = xml_esc(&h.hour_label);
                let h_t = xml_esc(&fmt_temp(h.temp_c, temp_f));
                let h_cond = xml_esc(super::weather_text::code_label_en(h.code));
                let glyph = svg_mini_weather_glyph(x + 15.0, 170.0, 0.85, h_pic);
                pills.push_str(&format!(
                    r##"<rect x="{x:.1}" y="142" width="58" height="54" rx="10" fill="{}" stroke="{}" stroke-width="{}"/>
                       <text x="{cx:.1}" y="154" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="8.2" font-weight="700" fill="{}">{h_lbl}</text>
                       {glyph}
                       <text x="{:.1}" y="174" font-family="Segoe UI, sans-serif" font-size="11.5" font-weight="700" fill="#FFFFFF">{h_t}</text>
                       <text x="{cx:.1}" y="188" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="7" fill="rgba(226,232,240,0.72)">{h_cond}</text>"##,
                    if is_now { "rgba(56,189,248,0.22)" } else { "rgba(255,255,255,0.06)" },
                    if is_now { "#7DD3FC" } else { "rgba(255,255,255,0.14)" },
                    if is_now { "1.5" } else { "1" },
                    if is_now { "#BAE6FD" } else { "#CBD5E1" },
                    x + 25.0,
                    cx = x + 29.0,
                ));
            }

            format!(
                r##"<defs>{COMMON_DEFS}</defs>
                <!-- Crosshair location pin -->
                <circle cx="27" cy="27" r="4.5" fill="none" stroke="#7DD3FC" stroke-width="1.4"/>
                <circle cx="27" cy="27" r="1.6" fill="#7DD3FC"/>
                <text x="38" y="31" font-family="Segoe UI, sans-serif" font-size="12.5" font-weight="600" fill="#F1F5F9">{place_s}</text>
                <text x="22" y="84" font-family="Segoe UI, sans-serif" font-size="52" font-weight="700" fill="#FFFFFF" filter="url(#fGlowStrong)">{main_t}</text>
                <text x="22" y="102" font-family="Segoe UI, sans-serif" font-size="13.5" font-weight="500" fill="#BAE6FD">{cond_s}</text>
                <text x="22" y="117" font-family="Segoe UI, sans-serif" font-size="10.2" fill="rgba(226,232,240,0.82)">{sub_hl}</text>
                <text x="22" y="131" font-family="Segoe UI, sans-serif" font-size="9.8" fill="rgba(203,213,225,0.75)">{tel_row}</text>
                {diorama}
                {pills}
                <text x="22" y="216" font-family="Segoe UI, sans-serif" font-size="9.2" fill="rgba(203,213,225,0.78)">{footer}</text>
                <text x="384" y="216" text-anchor="end" font-family="Segoe UI, sans-serif" font-size="9.2" fill="rgba(203,213,225,0.70)">Drag to move ⠿</text>"##
            )
        }
    };

    (format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{body}</svg>"#), w, h)
}

pub fn render_weather(
    cache: &mut WeatherLayerCache,
    style: EasyWeatherStyle,
    scale: f32,
    obs: Option<Observation>,
    ext: Option<&ExtendedForecast>,
    coords: Option<(f64, f64)>,
    updated_at: Option<Instant>,
    city: &str,
    temp_f: bool,
    lt: ClockTime,
    elapsed_s: f32,
) -> AnyElement {
    let (w, h) = weather_size(style);
    let hi_scale = (scale * 1.5).clamp(1.5, 3.0);

    let sk = hash_val((style as u8, hi_scale.to_bits()));
    if cache.static_key != sk || cache.static_img.is_none() {
        let (svg, lw, lh) = build_static_svg(style);
        cache.static_img = rasterize_svg(&svg, lw, lh, hi_scale);
        cache.static_key = sk;
    }

    // 10 FPS smooth diorama & cogwheel animation cadence cleanly keeps CPU ultra-low
    let anim_tick = (elapsed_s * 10.0).floor() as u64;
    let obs_key = obs.map(|o| (o.temp_c.to_bits(), o.code, o.is_day));
    let ext_key = ext.map(|e| (e.hourly.len(), e.daily.len(), e.precip_prob, e.humidity_pct, e.wind_kph.map(|v| v.to_bits())));
    let dk = hash_val((style as u8, obs_key, ext_key, city, temp_f, lt.hour, lt.minute, anim_tick, hi_scale.to_bits()));
    if cache.dyn_key != dk || cache.dyn_img.is_none() {
        let (svg, lw, lh) = build_dynamic_svg(style, obs, ext, coords, updated_at, city, temp_f, lt, elapsed_s);
        cache.dyn_img = rasterize_svg(&svg, lw, lh, hi_scale);
        cache.dyn_key = dk;
    }

    div()
        .relative()
        .w(px(w))
        .h(px(h))
        .when_some(cache.static_img.clone(), |d, img| {
            d.child(div().absolute().inset_0().child(gpui_kit::img(img).w(px(w)).h(px(h))))
        })
        .when_some(cache.dyn_img.clone(), |d, img| {
            d.child(div().absolute().inset_0().child(gpui_kit::img(img).w(px(w)).h(px(h))))
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn all_three_weather_stations_parse_and_rasterize_cleanly() {
        let lt = ClockTime { year: 2026, month: 12, day: 20, hour: 21, minute: 30, second: 0, millisecond: 0 };
        let obs = Some(Observation { temp_c: 22.2, code: 2, is_day: true });
        let ext = Some(ExtendedForecast {
            feels_like_c: Some(21.0),
            humidity_pct: Some(64),
            wind_kph: Some(14.0),
            wind_dir_deg: Some(315),
            pressure_hpa: Some(1014.0),
            precip_prob: Some(15),
            uv_index: Some(3.0),
            high_c: Some(24.0),
            low_c: Some(14.0),
            hourly: Vec::new(),
            daily: Vec::new(),
        });
        let styles = [
            EasyWeatherStyle::GlassHorizon,
            EasyWeatherStyle::AstrolabeStation,
            EasyWeatherStyle::TacticalSys04,
        ];
        let out_dir = std::env::var_os("EASYDOCK_WIDGET_PREVIEW_DIR").map(std::path::PathBuf::from);
        for st in styles {
            let (s_svg, sw, sh) = build_static_svg(st);
            let s_img = rasterize_svg(&s_svg, sw, sh, 2.0).expect("static weather svg rasterizes");
            let (d_svg, dw, dh) = build_dynamic_svg(st, obs, ext.as_ref(), Some((37.77, -122.42)), Some(Instant::now()), "San Francisco, CA", true, lt, 2.4);
            let d_img = rasterize_svg(&d_svg, dw, dh, 2.0).expect("dynamic weather svg rasterizes");
            if let Some(dir) = &out_dir {
                let _ = std::fs::create_dir_all(dir);
                crate::dock::widgets_clocks::tests::save_composited_bgra(&s_img, &d_img, &dir.join(format!("weather_{st:?}.png")));
            }
        }
    }
}
