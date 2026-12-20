//! Carbon-copy desktop Clock widgets (9 standalone styles across Cyber Steel, Brass & Charcoal, and Iridescent Crystal)
//! using cached high-DPI `resvg` static chassis + throttled dynamic SVG layer + 60 FPS GPUI sweeping hands/seconds arcs.

use std::f32::consts::TAU;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_win::dock::clock::ClockTime;

use super::widgets_svg::{
    COMMON_DEFS, rasterize_svg, svg_fluted_ring, svg_gear, svg_hex_path, svg_screw, xml_esc,
};
use crate::settings::EasyClockStyle;

pub fn clock_size(style: EasyClockStyle) -> (f32, f32) {
    match style {
        EasyClockStyle::PrismFlip => (256.0, 260.0),
        EasyClockStyle::PrismDigital => (246.0, 254.0),
        _ => (246.0, 246.0),
    }
}

#[derive(Default)]
pub struct ClockLayerCache {
    static_key: u64,
    static_img: Option<Arc<RenderImage>>,
    dyn_key: u64,
    dyn_img: Option<Arc<RenderImage>>,
}

fn date_parts(year: u16, month: u8, day: u8) -> (&'static str, &'static str, &'static str, &'static str) {
    let m = (month as usize).clamp(1, 12);
    let w = rf_win::dock::clock::weekday_index(year, month, day);
    const W_FULL: [&str; 7] = ["SUNDAY", "MONDAY", "TUESDAY", "WEDNESDAY", "THURSDAY", "FRIDAY", "SATURDAY"];
    const W_TITLE: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const M_FULL: [&str; 12] = [
        "JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE",
        "JULY", "AUGUST", "SEPTEMBER", "OCTOBER", "NOVEMBER", "DECEMBER",
    ];
    const M_TITLE: [&str; 12] = [
        "January", "February", "March", "April", "May", "June",
        "July", "August", "September", "October", "November", "December",
    ];
    (W_FULL[w], W_TITLE[w], M_FULL[m - 1], M_TITLE[m - 1])
}

fn hour12(h24: u8) -> (u8, &'static str) {
    let pm = h24 >= 12;
    let h = match h24 % 12 {
        0 => 12,
        v => v,
    };
    (h, if pm { "PM" } else { "AM" })
}

fn hash_val(h: impl Hash) -> u64 {
    let mut s = std::collections::hash_map::DefaultHasher::new();
    h.hash(&mut s);
    s.finish()
}

fn build_static_svg(style: EasyClockStyle) -> (String, f32, f32) {
    let (w, h) = clock_size(style);
    let cx = w * 0.5;
    let cy = h * 0.5;

    let body = match style {
        EasyClockStyle::PrismFlip => {
            // Exact copy of left clock in 55a7d783.jpg: sculpted hourglass titanium bridge & iridescent crystal struts, transparent outside
            let pm_hex = svg_hex_path(49.0, 56.0, 14.5, false);
            format!(
                r##"<defs>
                    {COMMON_DEFS}
                    <linearGradient id="pTopRail" x1="0%" y1="0%" x2="100%" y2="0%">
                      <stop offset="0%" stop-color="#9CA3AF"/><stop offset="50%" stop-color="#4B5563"/><stop offset="100%" stop-color="#9CA3AF"/>
                    </linearGradient>
                    <linearGradient id="pStrutL" x1="0%" y1="0%" x2="100%" y2="100%">
                      <stop offset="0%" stop-color="#A5F3FC" stop-opacity="0.82"/>
                      <stop offset="50%" stop-color="#E0E7FF" stop-opacity="0.35"/>
                      <stop offset="100%" stop-color="#C084FC" stop-opacity="0.78"/>
                    </linearGradient>
                    <linearGradient id="pStrutR" x1="100%" y1="0%" x2="0%" y2="100%">
                      <stop offset="0%" stop-color="#FDE68A" stop-opacity="0.75"/>
                      <stop offset="50%" stop-color="#A5F3FC" stop-opacity="0.40"/>
                      <stop offset="100%" stop-color="#E879F9" stop-opacity="0.78"/>
                    </linearGradient>
                    <linearGradient id="pCardL" x1="0%" y1="0%" x2="100%" y2="100%">
                      <stop offset="0%" stop-color="#38BDF8" stop-opacity="0.34"/>
                      <stop offset="55%" stop-color="#312E81" stop-opacity="0.55"/>
                      <stop offset="100%" stop-color="#A855F7" stop-opacity="0.38"/>
                    </linearGradient>
                    <linearGradient id="pCardR" x1="0%" y1="0%" x2="100%" y2="100%">
                      <stop offset="0%" stop-color="#A855F7" stop-opacity="0.30"/>
                      <stop offset="55%" stop-color="#475569" stop-opacity="0.55"/>
                      <stop offset="100%" stop-color="#F59E0B" stop-opacity="0.36"/>
                    </linearGradient>
                  </defs>
                  <!-- Sculpted hourglass titanium top & bottom bridges -->
                  <path d="M 14 26 Q 74 14 128 24 Q 182 34 242 22 L 242 30 Q 182 40 128 30 Q 74 20 14 33 Z" fill="url(#pTopRail)" stroke="#E2E8F0" stroke-width="0.8"/>
                  <path d="M 14 228 Q 74 240 128 232 Q 182 224 242 232 L 242 240 Q 182 232 128 240 Q 74 248 14 236 Z" fill="url(#pTopRail)" stroke="#94A3B8" stroke-width="0.8"/>
                  <!-- Center rear metallic spine -->
                  <rect x="116" y="28" width="24" height="202" rx="4" fill="#272A34" fill-opacity="0.72" stroke="#64748B" stroke-width="0.8"/>
                  <!-- Left & Right curved dichroic prism glass side struts -->
                  <path d="M 28 32 Q 48 130 28 230 L 38 230 Q 58 130 38 32 Z" fill="url(#pStrutL)" stroke="#E0F2FE" stroke-width="0.9"/>
                  <path d="M 218 32 Q 198 130 218 230 L 228 230 Q 208 130 228 32 Z" fill="url(#pStrutR)" stroke="#FDE68A" stroke-width="0.9"/>
                  <!-- Central machined steel axle bar + cylindrical caps -->
                  <rect x="10" y="126" width="236" height="8" rx="4" fill="url(#gSteel)" stroke="#E2E8F0" stroke-width="0.7"/>
                  <rect x="8" y="114" width="12" height="32" rx="4" fill="url(#gSteel)" stroke="#94A3B8" stroke-width="0.8"/>
                  <rect x="236" y="114" width="12" height="32" rx="4" fill="url(#gSteel)" stroke="#94A3B8" stroke-width="0.8"/>
                  <!-- Faceted Crystal Hexagon PM Jewel (top-left) -->
                  <path d="{pm_hex}" fill="rgba(56,189,248,0.28)" stroke="url(#gPrismEdge)" stroke-width="1.6"/>
                  <!-- Stacked translucent glass flip cards behind main digits -->
                  <rect x="34" y="70" width="84" height="118" rx="11" fill="rgba(165,243,252,0.12)" stroke="rgba(165,243,252,0.45)" stroke-width="0.9"/>
                  <rect x="38" y="74" width="82" height="112" rx="11" fill="url(#pCardL)" stroke="url(#gPrismEdge)" stroke-width="1.4"/>
                  <line x1="40" y1="130" x2="118" y2="130" stroke="rgba(224,242,254,0.45)" stroke-width="1.2"/>
                  <rect x="138" y="70" width="84" height="118" rx="11" fill="rgba(253,230,138,0.12)" stroke="rgba(232,121,249,0.45)" stroke-width="0.9"/>
                  <rect x="136" y="74" width="82" height="112" rx="11" fill="url(#pCardR)" stroke="url(#gPrismEdge)" stroke-width="1.4"/>
                  <line x1="138" y1="130" x2="216" y2="130" stroke="rgba(253,230,138,0.45)" stroke-width="1.2"/>
                  <!-- Lower frosted glass date bar -->
                  <rect x="30" y="202" width="154" height="22" rx="5" fill="rgba(15,23,42,0.68)" stroke="url(#gPrismEdge)" stroke-width="1.1"/>
                  <!-- Orbital seconds plasma cradle (bottom-right) -->
                  <circle cx="204" cy="212" r="20" fill="rgba(15,23,42,0.78)" stroke="url(#gPrismEdge)" stroke-width="1.5"/>"##
            )
        }
        EasyClockStyle::PrismAnalog => {
            // Exact copy of center clock in 55a7d783.jpg: circular planetary bronze gimbal ring + starfield + 1..12 numerals + hex day aperture
            let r_outer = 114.0;
            let r_inner = 101.0;
            let mut ticks_and_nums = String::new();
            for i in 1..=12 {
                let a = (i as f32 / 12.0) * TAU - std::f32::consts::FRAC_PI_2;
                let tx = cx + a.cos() * 79.0;
                let ty = cy + a.sin() * 79.0 + 4.5;
                // Skip numeral 6 so it never collides with bottom nested SUN*DEC*2026 & hex 20 medallion!
                if i != 6 {
                    ticks_and_nums.push_str(&format!(
                        r##"<text x="{tx:.2}" y="{ty:.2}" text-anchor="middle" font-family="Segoe UI, Arial, sans-serif" font-size="13" font-weight="600" fill="#E0F2FE">{i}</text>"##
                    ));
                }
            }
            for i in 0..60 {
                let a = (i as f32 / 60.0) * TAU;
                let major = i % 5 == 0;
                let r1 = r_inner - if major { 8.0 } else { 4.5 };
                let r2 = r_inner - 1.5;
                let x1 = cx + a.cos() * r1;
                let y1 = cy + a.sin() * r1;
                let x2 = cx + a.cos() * r2;
                let y2 = cy + a.sin() * r2;
                ticks_and_nums.push_str(&format!(
                    r##"<line x1="{x1:.2}" y1="{y1:.2}" x2="{x2:.2}" y2="{y2:.2}" stroke="{}" stroke-width="{}" opacity="0.78"/>"##,
                    if major { "#BAE6FD" } else { "#64748B" },
                    if major { "1.6" } else { "0.9" }
                ));
            }
            // Constellation web + tiny star specks inside sapphire dial
            let stars = [
                (cx - 46.0, cy - 42.0), (cx - 18.0, cy - 58.0), (cx + 26.0, cy - 48.0),
                (cx + 54.0, cy - 16.0), (cx - 52.0, cy + 16.0), (cx + 48.0, cy + 22.0),
            ];
            let mut stars_svg = String::new();
            for w_idx in 0..stars.len() - 1 {
                let (x1, y1) = stars[w_idx];
                let (x2, y2) = stars[w_idx + 1];
                stars_svg.push_str(&format!(
                    r##"<line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="#7DD3FC" stroke-width="0.6" stroke-dasharray="2,2" opacity="0.45"/>
                       <circle cx="{x1:.1}" cy="{y1:.1}" r="1.4" fill="#E0F2FE" opacity="0.8"/>"##
                ));
            }
            let hex_20 = svg_hex_path(cx, cy + 48.0, 14.5, false);
            format!(
                r##"<defs>
                    {COMMON_DEFS}
                    <radialGradient id="pDialBg" cx="50%" cy="45%" r="54%">
                      <stop offset="0%" stop-color="#1E2949" stop-opacity="0.95"/>
                      <stop offset="68%" stop-color="#0E1426" stop-opacity="0.96"/>
                      <stop offset="100%" stop-color="#080B16" stop-opacity="0.98"/>
                    </radialGradient>
                    <linearGradient id="pGimbal" x1="0%" y1="0%" x2="100%" y2="100%">
                      <stop offset="0%" stop-color="#A89378"/><stop offset="50%" stop-color="#5C5042"/><stop offset="100%" stop-color="#9A8569"/>
                    </linearGradient>
                  </defs>
                  <!-- Outer sculpted bronze gimbal ring + 4 cardinal prism lugs -->
                  <circle cx="{cx:.1}" cy="{cy:.1}" r="{r_outer:.1}" fill="url(#pGimbal)" stroke="#C7B293" stroke-width="1.2"/>
                  <rect x="113" y="2" width="20" height="14" rx="4" fill="url(#pGimbal)" stroke="#D6C4AA" stroke-width="0.9"/>
                  <rect x="113" y="230" width="20" height="14" rx="4" fill="url(#pGimbal)" stroke="#D6C4AA" stroke-width="0.9"/>
                  <rect x="2" y="113" width="14" height="20" rx="4" fill="url(#pGimbal)" stroke="#D6C4AA" stroke-width="0.9"/>
                  <rect x="230" y="113" width="14" height="20" rx="4" fill="url(#pGimbal)" stroke="#D6C4AA" stroke-width="0.9"/>
                  <!-- Recessed crystal dial & glowing nested rings -->
                  <circle cx="{cx:.1}" cy="{cy:.1}" r="{r_inner:.1}" fill="url(#pDialBg)" stroke="url(#gPrismEdge)" stroke-width="2.0"/>
                  <circle cx="{cx:.1}" cy="{cy:.1}" r="66" fill="none" stroke="rgba(165,243,252,0.45)" stroke-width="1.2"/>
                  <circle cx="{cx:.1}" cy="{cy:.1}" r="42" fill="none" stroke="rgba(192,132,252,0.45)" stroke-width="1.2"/>
                  {stars_svg}
                  {ticks_and_nums}
                  <!-- Nested lower orbital rings framing hex prism date jewel -->
                  <circle cx="{cx:.1}" cy="{y_sub:.1}" r="31" fill="rgba(10,16,32,0.85)" stroke="url(#gPrismEdge)" stroke-width="1.1"/>
                  <path d="{hex_20}" fill="rgba(56,189,248,0.22)" stroke="#E0F2FE" stroke-width="1.4"/>
                  <!-- Hidden curved paths inside static too -->
                  <path id="paArcTop" d="M 98 175 A 25 25 0 0 1 148 175" fill="none"/>
                  <path id="paArcBot" d="M 97 177 A 26 26 0 0 0 149 177" fill="none"/>"##,
                y_sub = cy + 48.0
            )
        }
        EasyClockStyle::PrismDigital => {
            // Exact copy of right clock in 55a7d783.jpg: thick faceted crystal block on prism pedestal base + J-curve seconds slot
            let pm_hex = svg_hex_path(196.0, 56.0, 17.5, false);
            let mut ticks = String::new();
            for (i, lbl) in ["00s", "10s", "20s", "30s", "40s", "50s", "60s"].iter().enumerate() {
                if i < 6 {
                    let x = 34.0 + i as f32 * 28.0;
                    ticks.push_str(&format!(
                        r##"<line x1="{x:.1}" y1="184" x2="{x:.1}" y2="190" stroke="#94A3B8" stroke-width="1"/>
                           <text x="{x:.1}" y="200" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="7.5" fill="#CBD5E1">{lbl}</text>"##
                    ));
                } else {
                    ticks.push_str(
                        r##"<line x1="201" y1="176" x2="207" y2="176" stroke="#94A3B8" stroke-width="1"/>
                           <text x="210" y="180" font-family="Segoe UI, sans-serif" font-size="7.5" fill="#CBD5E1">60s</text>"##
                    );
                }
            }
            format!(
                r##"<defs>
                    {COMMON_DEFS}
                    <linearGradient id="pBlock" x1="0%" y1="0%" x2="100%" y2="100%">
                      <stop offset="0%" stop-color="#64748B" stop-opacity="0.48"/>
                      <stop offset="28%" stop-color="#1E293B" stop-opacity="0.72"/>
                      <stop offset="72%" stop-color="#312E81" stop-opacity="0.72"/>
                      <stop offset="100%" stop-color="#67E8F9" stop-opacity="0.45"/>
                    </linearGradient>
                    <linearGradient id="pGlassBevel" x1="0%" y1="0%" x2="100%" y2="100%">
                      <stop offset="0%" stop-color="#FFFFFF" stop-opacity="0.75"/>
                      <stop offset="40%" stop-color="#A5F3FC" stop-opacity="0.35"/>
                      <stop offset="70%" stop-color="#F0ABFC" stop-opacity="0.45"/>
                      <stop offset="100%" stop-color="#E0F2FE" stop-opacity="0.80"/>
                    </linearGradient>
                  </defs>
                  <!-- Thick 3D crystal prism monolith slab (chamfered depth side right edge + diagonal sheen) -->
                  <polygon points="22,26 206,16 226,24 226,214 212,220 22,220" fill="url(#pBlock)" stroke="url(#pGlassBevel)" stroke-width="1.8"/>
                  <polygon points="208,16 226,24 226,214 208,214" fill="rgba(165,243,252,0.18)" stroke="rgba(224,242,254,0.65)" stroke-width="1"/>
                  <polygon points="24,26 146,18 92,135 24,135" fill="rgba(255,255,255,0.06)"/>
                  <!-- Faceted Crystal Hexagon PM Jewel -->
                  <path d="{pm_hex}" fill="rgba(56,189,248,0.25)" stroke="url(#gPrismEdge)" stroke-width="1.6"/>
                  <!-- Background J-curve glass groove track -->
                  <path d="M 34 176 H 170 Q 200 176 200 144 V 134" fill="none" stroke="rgba(15,23,42,0.75)" stroke-width="10" stroke-linecap="round"/>
                  <path d="M 34 176 H 170 Q 200 176 200 144 V 134" fill="none" stroke="rgba(165,243,252,0.40)" stroke-width="10.5" stroke-linecap="round"/>
                  {ticks}
                  <!-- Wider Frosted Crystal Pedestal Plinth -->
                  <polygon points="10,218 236,218 240,246 6,246" fill="rgba(30,41,59,0.78)" stroke="url(#pGlassBevel)" stroke-width="1.6"/>
                  <line x1="12" y1="223" x2="234" y2="223" stroke="rgba(255,255,255,0.35)" stroke-width="1.2"/>"##
            )
        }
        EasyClockStyle::CyberFlip => {
            // 7a8b9226 left: brushed gunmetal steel chamfered square chassis, 4 screws, cyan rim, PM chamber, carbon flip bays, technical label
            format!(
                r##"<defs>{COMMON_DEFS}</defs>
                <rect x="4" y="4" width="238" height="238" rx="24" fill="url(#gSteel)" stroke="#94A3B8" stroke-width="1.6"/>
                <rect x="11" y="11" width="224" height="224" rx="19" fill="none" stroke="rgba(15,23,42,0.7)" stroke-width="1.4"/>
                <line x1="68" y1="5" x2="178" y2="5" stroke="#38BDF8" stroke-width="2.4" filter="url(#fBlurSoft)"/>
                <line x1="68" y1="241" x2="178" y2="241" stroke="#38BDF8" stroke-width="2.4" filter="url(#fBlurSoft)"/>
                {s1}{s2}{s3}{s4}
                <!-- Recessed PM badge & cyber LED -->
                <rect x="20" y="18" width="46" height="19" rx="5" fill="#181C22" stroke="#64748B" stroke-width="1"/>
                <circle cx="57" cy="27.5" r="2.6" fill="#38BDF8"/>
                <text x="195" y="30" text-anchor="end" font-family="Segoe UI, sans-serif" font-size="7.5" font-weight="600" fill="rgba(226,232,240,0.65)">NEXUS // 01</text>
                <!-- Deep dark flip chamber -->
                <rect x="18" y="44" width="210" height="134" rx="14" fill="#111419" stroke="#0B0D11" stroke-width="1.5"/>
                <rect x="25" y="51" width="94" height="120" rx="10" fill="#23272F" stroke="#374151" stroke-width="1"/>
                <rect x="127" y="51" width="94" height="120" rx="10" fill="#23272F" stroke="#374151" stroke-width="1"/>
                <line x1="25" y1="111" x2="119" y2="111" stroke="#090B0E" stroke-width="2.4"/>
                <line x1="127" y1="111" x2="221" y2="111" stroke="#090B0E" stroke-width="2.4"/>
                <!-- Metal flip hinges + micro chevrons -->
                <rect x="23" y="102" width="5" height="18" rx="2" fill="#64748B"/>
                <rect x="116" y="102" width="5" height="18" rx="2" fill="#64748B"/>
                <rect x="125" y="102" width="5" height="18" rx="2" fill="#64748B"/>
                <rect x="218" y="102" width="5" height="18" rx="2" fill="#64748B"/>
                <text x="22" y="191" font-family="Segoe UI, sans-serif" font-size="6.8" font-weight="600" fill="rgba(226,232,240,0.72)">FLIP MECHANISM // SYS COMPONENT 01</text>
                <!-- Date plaque & right seconds dial -->
                <rect x="20" y="196" width="154" height="28" rx="6" fill="#14181F" stroke="#475569" stroke-width="1.1"/>
                <circle cx="206" cy="206" r="24" fill="#11151C" stroke="#64748B" stroke-width="1.5"/>"##,
                s1 = svg_screw(16.0, 16.0, 4.0, false, 0.5),
                s2 = svg_screw(230.0, 16.0, 4.0, false, -0.5),
                s3 = svg_screw(16.0, 230.0, 4.0, false, -0.4),
                s4 = svg_screw(230.0, 230.0, 4.0, false, 0.6),
            )
        }
        EasyClockStyle::BrassFlip => {
            // 8190eb12 left: Olive-charcoal chassis, top/side knurled brass knobs, perforated speaker vent, riveted PM nameplate, brass date plaque
            let mut grille = String::new();
            for row in 0..3 {
                for col in 0..16 {
                    let gx = 92.0 + col as f32 * 8.0;
                    let gy = 20.0 + row as f32 * 5.0;
                    grille.push_str(&format!(r##"<circle cx="{gx:.1}" cy="{gy:.1}" r="1.4" fill="#141512"/>"##));
                }
            }
            format!(
                r##"<defs>{COMMON_DEFS}</defs>
                <!-- Top & side knurled brass knobs -->
                <rect x="148" y="1" width="28" height="7" rx="3" fill="url(#gBrass)" stroke="#57431F" stroke-width="0.9"/>
                <rect x="184" y="1" width="24" height="7" rx="3" fill="url(#gBrass)" stroke="#57431F" stroke-width="0.9"/>
                <rect x="1" y="96" width="6" height="32" rx="3" fill="url(#gBrass)"/>
                <rect x="239" y="96" width="6" height="32" rx="3" fill="url(#gBrass)"/>
                <rect x="5" y="5" width="236" height="236" rx="22" fill="url(#gOlive)" stroke="#8B7448" stroke-width="1.6"/>
                <!-- Brass PM nameplate with rivets -->
                <rect x="18" y="16" width="54" height="20" rx="5" fill="url(#gBrassH)" stroke="#44351A" stroke-width="1"/>
                {sp1}{sp2}
                {grille}
                <!-- Flip chamber -->
                <rect x="18" y="44" width="210" height="134" rx="14" fill="#161714" stroke="#090A08" stroke-width="1.5"/>
                <rect x="25" y="51" width="94" height="120" rx="10" fill="#252723" stroke="#524A3A" stroke-width="1"/>
                <rect x="127" y="51" width="94" height="120" rx="10" fill="#252723" stroke="#524A3A" stroke-width="1"/>
                <line x1="25" y1="111" x2="119" y2="111" stroke="#090A08" stroke-width="2.4"/>
                <line x1="127" y1="111" x2="221" y2="111" stroke="#090A08" stroke-width="2.4"/>
                <rect x="23" y="102" width="5" height="18" rx="2" fill="url(#gBrass)"/>
                <rect x="116" y="102" width="5" height="18" rx="2" fill="url(#gBrass)"/>
                <rect x="125" y="102" width="5" height="18" rx="2" fill="url(#gBrass)"/>
                <rect x="218" y="102" width="5" height="18" rx="2" fill="url(#gBrass)"/>
                <!-- Bottom riveted brushed-brass nameplate -->
                <rect x="18" y="192" width="154" height="34" rx="6" fill="url(#gBrassH)" stroke="#4A3A1D" stroke-width="1.1"/>
                {sd1}{sd2}
                <!-- Knurled circular brass chronograph ring -->
                <circle cx="206" cy="206" r="26" fill="#1C1D19" stroke="url(#gBrass)" stroke-width="2.2"/>"##,
                sp1 = svg_screw(25.0, 26.0, 2.3, true, 0.2),
                sp2 = svg_screw(65.0, 26.0, 2.3, true, -0.3),
                sd1 = svg_screw(26.0, 209.0, 2.8, true, 0.4),
                sd2 = svg_screw(164.0, 209.0, 2.8, true, -0.5),
            )
        }
        EasyClockStyle::CyberAnalog | EasyClockStyle::BrassAnalog => {
            // Circular knurled bezels (`7a8b9226` middle & `8190eb12` middle), fluted 72-notch rim, luminous batons, date window
            let is_brass = style == EasyClockStyle::BrassAnalog;
            let (bezel_grad, dial_bg, bat_a, bat_b, gear_f) = if is_brass {
                ("url(#gBrass)", "#16181A", "#FDBA74", "#67E8F9", "#A88446")
            } else {
                ("url(#gSteel)", "#121720", "#E0F2FE", "#38BDF8", "#64748B")
            };
            let flute = svg_fluted_ring(cx, cy, 118.0, 84, if is_brass { "#E7CF94" } else { "#CBD5E1" }, if is_brass { "#5B4420" } else { "#1E293B" });
            let mut ticks = String::new();
            for i in 0..60 {
                let a = (i as f32 / 60.0) * TAU - std::f32::consts::FRAC_PI_2;
                let major = i % 5 == 0;
                let r1 = if major { 82.0 } else { 94.0 };
                let r2 = 102.0;
                let col = if major { if is_brass && (i / 5) % 2 == 1 { bat_b } else { bat_a } } else { "rgba(255,255,255,0.28)" };
                let w_l = if major { "3.8" } else { "1.0" };
                ticks.push_str(&format!(
                    r##"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="{col}" stroke-width="{w_l}" stroke-linecap="round"/>"##,
                    cx + a.cos() * r1, cy + a.sin() * r1, cx + a.cos() * r2, cy + a.sin() * r2
                ));
            }
            let _ = gear_f;
            format!(
                r##"<defs>{COMMON_DEFS}</defs>
                {flute}
                <circle cx="{cx:.1}" cy="{cy:.1}" r="113" fill="none" stroke="{bezel_grad}" stroke-width="5"/>
                <circle cx="{cx:.1}" cy="{cy:.1}" r="107" fill="{dial_bg}" stroke="{bezel_grad}" stroke-width="1.6"/>
                <circle cx="{cx:.1}" cy="{cy:.1}" r="62" fill="rgba(8,10,16,0.55)" stroke="{bat_b}" stroke-width="1.1" stroke-opacity="0.5"/>
                {ticks}
                <circle cx="{cx:.1}" cy="{y_sub:.1}" r="20" fill="#101216" stroke="{bezel_grad}" stroke-width="1.6"/>"##,
                y_sub = cy + 48.0
            )
        }
        EasyClockStyle::CyberHud => {
            // 7a8b9226 right: dark slate glass bezel, vertical cyan edge struts, right seconds drum chamber, 60s tick rail
            let mut ticks = String::new();
            for i in 0..=30 {
                let x = 22.0 + i as f32 * (202.0 / 30.0);
                let major = i % 5 == 0;
                ticks.push_str(&format!(
                    r##"<line x1="{x:.1}" y1="175" x2="{x:.1}" y2="{}" stroke="rgba(148,163,184,0.45)" stroke-width="1"/>"##,
                    if major { "181" } else { "178" }
                ));
            }
            format!(
                r##"<defs>{COMMON_DEFS}</defs>
                <rect x="4" y="4" width="238" height="238" rx="24" fill="rgba(18,24,34,0.92)" stroke="rgba(103,232,249,0.55)" stroke-width="1.8"/>
                <line x1="6" y1="68" x2="6" y2="178" stroke="#67E8F9" stroke-width="3" stroke-linecap="round"/>
                <line x1="240" y1="68" x2="240" y2="178" stroke="#67E8F9" stroke-width="3" stroke-linecap="round"/>
                <rect x="184" y="42" width="44" height="22" rx="11" fill="#172030" stroke="#38BDF8" stroke-width="1.2"/>
                <rect x="184" y="70" width="44" height="44" rx="8" fill="#0F172A" stroke="#475569" stroke-width="1.2"/>
                <rect x="20" y="156" width="206" height="14" rx="7" fill="#0C111C" stroke="rgba(56,189,248,0.45)" stroke-width="1.2"/>
                {ticks}
                <text x="22" y="191" font-family="Segoe UI, sans-serif" font-size="8" fill="rgba(203,213,225,0.65)">00s</text>
                <text x="224" y="191" text-anchor="end" font-family="Segoe UI, sans-serif" font-size="8" fill="rgba(203,213,225,0.65)">60s</text>
                <line x1="20" y1="204" x2="226" y2="204" stroke="rgba(148,163,184,0.22)" stroke-width="1"/>"##
            )
        }
        EasyClockStyle::BrassTelemetry => {
            // 8190eb12 right: Smoked frosted bezel held by 4 brass corner screws, perforated brass seconds housing, 00s..60s axis
            let mut ticks = String::new();
            for (i, lbl) in ["00s", "10s", "20s", "30s", "40s", "50s", "60s"].iter().enumerate() {
                let x = 22.0 + i as f32 * (202.0 / 6.0);
                ticks.push_str(&format!(
                    r##"<line x1="{x:.1}" y1="175" x2="{x:.1}" y2="181" stroke="rgba(200,164,100,0.6)" stroke-width="1"/>
                       <text x="{x:.1}" y="191" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="7.5" fill="rgba(231,229,228,0.65)">{lbl}</text>"##
                ));
            }
            format!(
                r##"<defs>{COMMON_DEFS}</defs>
                <rect x="4" y="4" width="238" height="238" rx="22" fill="rgba(26,27,29,0.92)" stroke="rgba(181,145,80,0.65)" stroke-width="1.8"/>
                {s1}{s2}{s3}{s4}
                <rect x="182" y="38" width="46" height="78" rx="9" fill="#2A261F" stroke="url(#gBrass)" stroke-width="1.3"/>
                <rect x="188" y="68" width="34" height="40" rx="5" fill="#131416" stroke="#765B2B" stroke-width="1"/>
                <rect x="20" y="156" width="206" height="14" rx="5" fill="#121315" stroke="rgba(200,164,100,0.48)" stroke-width="1.2"/>
                {ticks}
                <line x1="20" y1="204" x2="226" y2="204" stroke="rgba(200,164,100,0.28)" stroke-width="1"/>"##,
                s1 = svg_screw(17.0, 17.0, 4.8, true, 0.3),
                s2 = svg_screw(229.0, 17.0, 4.8, true, -0.4),
                s3 = svg_screw(17.0, 229.0, 4.8, true, -0.2),
                s4 = svg_screw(229.0, 229.0, 4.8, true, 0.5),
            )
        }
    };

    (format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{body}</svg>"#), w, h)
}

fn build_dynamic_svg(style: EasyClockStyle, lt: ClockTime, elapsed_s: f32, temp_str: &str, bat_pct: Option<u8>) -> (String, f32, f32) {
    let (w, h) = clock_size(style);
    let (hr, ampm) = hour12(lt.hour);
    let (w_full, w_title, m_full, m_title) = date_parts(lt.year, lt.month, lt.day);
    let m_short = &m_full[..3];
    let w_short = &w_full[..3];
    let sec_frac = f32::from(lt.second) / 60.0;
    let bat = bat_pct.map_or_else(|| String::from("--"), |p| format!("{p}%"));

    let body = match style {
        EasyClockStyle::PrismFlip => {
            let gears = format!(
                "{}{}{}",
                svg_gear(128.0, 114.0, 11.5, 10, 5, elapsed_s * 0.8, "url(#gBrass)", "#4A3A1D", "#1E222E"),
                svg_gear(128.0, 134.0, 9.5, 8, 4, -elapsed_s * 1.0, "url(#gBrass)", "#4A3A1D", "#1E222E"),
                svg_gear(128.0, 150.0, 8.0, 8, 4, elapsed_s * 1.2, "#B45309", "#451A03", "#1E222E"),
            );
            let date_txt = xml_esc(&format!("{w_title}, {m_title} {}, {}", lt.day, lt.year));
            let circ_len = TAU * 18.0;
            let dash_on = circ_len * sec_frac.max(0.02);
            format!(
                r##"<defs>{COMMON_DEFS}</defs>
                {gears}
                <text x="49" y="60" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="11" font-weight="700" fill="#F8FAFC">{ampm}</text>
                <text x="79" y="146" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="52" font-weight="700" fill="url(#gCyanGlow)" filter="url(#fGlowStrong)">{hr:02}</text>
                <text x="177" y="146" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="52" font-weight="700" fill="url(#gAmberGlow)" filter="url(#fGlowStrong)">{:02}</text>
                <text x="107" y="216" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="9.2" font-weight="600" fill="#E2E8F0">{date_txt}</text>
                <circle cx="204" cy="212" r="18" fill="none" stroke="url(#gPrismEdge)" stroke-width="2.6" stroke-dasharray="{dash_on:.1} {circ_len:.1}" transform="rotate(-90 204 212)"/>
                <text x="204" y="216" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="11" font-weight="700" fill="#E0F2FE">{:02}s</text>"##,
                lt.minute, lt.second
            )
        }
        EasyClockStyle::PrismAnalog => {
            let cx_p = w * 0.5;
            let cy_p = h * 0.5;
            let gears = format!(
                "{}{}",
                svg_gear(cx_p - 7.0, cy_p - 12.0, 22.0, 12, 6, elapsed_s * 0.4, "url(#gBrass)", "#4A3A1D", "#0E1426"),
                svg_gear(cx_p + 15.0, cy_p + 0.0, 14.5, 9, 5, -elapsed_s * 0.53, "#94A3B8", "#334155", "#0E1426"),
            );
            let cap_txt = xml_esc(&format!("{w_short} • {m_short} {}", lt.year));
            format!(
                r##"<defs>{COMMON_DEFS}</defs>
                <path id="paArcTop" d="M 101 169 A 22 22 0 0 1 145 169" fill="none"/>
                <path id="paArcBot" d="M 100 173 A 23 23 0 0 0 146 173" fill="none"/>
                {gears}
                <text font-family="Segoe UI, sans-serif" font-size="6.0" font-weight="700" letter-spacing="0.8" fill="#BAE6FD" dominant-baseline="central">
                  <textPath href="#paArcTop" startOffset="50%" text-anchor="middle">{cap_txt}</textPath>
                </text>
                <text font-family="Segoe UI, sans-serif" font-size="6.0" font-weight="700" letter-spacing="0.8" fill="#BAE6FD" dominant-baseline="central">
                  <textPath href="#paArcBot" startOffset="50%" text-anchor="middle">{cap_txt}</textPath>
                </text>
                <text x="{cx_p:.1}" y="{y_day:.1}" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="11.5" font-weight="700" fill="#FFFFFF">{day}</text>"##,
                y_day = cy_p + 52.0,
                day = lt.day
            )
        }
        EasyClockStyle::PrismDigital => {
            let date_line = xml_esc(&format!("{w_full} • {m_full} {}, {}", lt.day, lt.year));
            let t = sec_frac.clamp(0.02, 1.0);
            let (kx, ky) = if t <= 0.72 {
                (34.0 + (t / 0.72) * 136.0, 176.0)
            } else {
                let u = (t - 0.72) / 0.28;
                let a = u * std::f32::consts::FRAC_PI_2;
                (170.0 + a.sin() * 30.0, 176.0 - (1.0 - a.cos()) * 42.0)
            };
            let d_fill = if t <= 0.72 {
                format!("M 34 176 H {kx:.1}")
            } else {
                format!("M 34 176 H 170 Q 200 176 {kx:.1} {ky:.1}")
            };
            let bx = kx.clamp(42.0, 194.0);
            format!(
                r##"<defs>
                  {COMMON_DEFS}
                  <linearGradient id="pJFill" gradientUnits="userSpaceOnUse" x1="34" y1="176" x2="200" y2="134">
                    <stop offset="0%" stop-color="#67E8F9"/>
                    <stop offset="62%" stop-color="#A5F3FC"/>
                    <stop offset="100%" stop-color="#E879F9"/>
                  </linearGradient>
                </defs>
                <text x="196" y="60" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="11.5" font-weight="700" fill="#FFFFFF">{ampm}</text>
                <text x="114" y="118" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="52" font-weight="700" fill="url(#gPrismNum)" filter="url(#fGlowStrong)">{hr:02}:{:02}<tspan dx="4" font-size="15" font-weight="600" fill="#E0F2FE">{:02}</tspan></text>
                <path d="{d_fill}" fill="none" stroke="#38BDF8" stroke-width="9" stroke-linecap="round" opacity="0.45" filter="url(#fBlurSoft)"/>
                <path d="{d_fill}" fill="none" stroke="#67E8F9" stroke-width="6.2" stroke-linecap="round"/>
                <circle cx="{kx:.1}" cy="{ky:.1}" r="5.5" fill="#FFFFFF" stroke="#67E8F9" stroke-width="2"/>
                <text x="{bx:.1}" y="{:.1}" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="10.5" font-weight="700" fill="#F8FAFC">{:02}s</text>
                <text x="123" y="236" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="9.5" font-weight="600" letter-spacing="0.4" fill="#F1F5F9">{date_line}</text>"##,
                lt.minute,
                lt.second,
                (ky - 16.0).min(156.0),
                lt.second
            )
        }
        EasyClockStyle::CyberFlip | EasyClockStyle::BrassFlip => {
            let is_brass = style == EasyClockStyle::BrassFlip;
            let date_txt = xml_esc(&format!("{w_full}, {m_full} {}, {}", lt.day, lt.year));
            let circ_len = TAU * 21.0;
            let dash_on = circ_len * sec_frac.max(0.02);
            let (pm_fill, h_fill, m_fill, d_fill, arc_col, s_fill) = if is_brass {
                ("#231D12", "url(#gAmberGlow)", "#F8FAFC", "#1C1810", "#D4AF37", "#F8FAFC")
            } else {
                ("#E2E8F0", "#F8FAFC", "#F8FAFC", "#E2E8F0", "#38BDF8", "#7DD3FC")
            };
            format!(
                r##"<defs>{COMMON_DEFS}</defs>
                <text x="38" y="31" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="10" font-weight="700" fill="{pm_fill}">{ampm}</text>
                <text x="72" y="130" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="54" font-weight="700" fill="{h_fill}">{hr:02}</text>
                <text x="174" y="130" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="54" font-weight="700" fill="{m_fill}">{:02}</text>
                <text x="95" y="213" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="8.6" font-weight="700" fill="{d_fill}">{date_txt}</text>
                <circle cx="206" cy="206" r="21" fill="none" stroke="{arc_col}" stroke-width="3" stroke-dasharray="{dash_on:.1} {circ_len:.1}" transform="rotate(-90 206 206)"/>
                <text x="206" y="210" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="11.5" font-weight="700" fill="{s_fill}">{:02}s</text>"##,
                lt.minute, lt.second
            )
        }
        EasyClockStyle::CyberAnalog | EasyClockStyle::BrassAnalog => {
            let is_brass = style == EasyClockStyle::BrassAnalog;
            let cx_p = w * 0.5;
            let cy_p = h * 0.5;
            let gears = format!(
                "{}{}{}",
                svg_gear(cx_p - 19.0, cy_p - 21.0, 24.0, 12, 5, elapsed_s * 0.45, if is_brass { "url(#gBrass)" } else { "#64748B" }, "#1E293B", "#0F1218"),
                svg_gear(cx_p + 17.0, cy_p - 9.0, 20.0, 10, 5, -elapsed_s * 0.54, if is_brass { "#8A7144" } else { "#475569" }, "#1E293B", "#0F1218"),
                svg_gear(cx_p - 3.0, cy_p + 2.0, 13.0, 8, 4, elapsed_s * 0.72, if is_brass { "#C8A464" } else { "#38BDF8" }, "#0F172A", "#0F1218"),
            );
            format!(
                r##"<defs>{COMMON_DEFS}</defs>
                {gears}
                <text x="{cx_p:.1}" y="{y_sub:.1}" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="6.4" font-weight="700" fill="#CBD5E1">{w_short} • {m_short} {}</text>
                <text x="{cx_p:.1}" y="{y_day:.1}" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="12" font-weight="700" fill="#F8FAFC">{day}</text>"##,
                lt.year,
                y_sub = cy_p + 24.5,
                y_day = cy_p + 52.0,
                day = lt.day
            )
        }
        EasyClockStyle::CyberHud | EasyClockStyle::BrassTelemetry => {
            let is_brass = style == EasyClockStyle::BrassTelemetry;
            let bar_w = 198.0 * sec_frac.max(0.02);
            let kx = 24.0 + bar_w;
            let active_segs = ((lt.second as usize + 1) * 30 / 60).clamp(1, 30);
            let mut segs_svg = String::new();
            let (seg_on, seg_off, seg_head) = if is_brass {
                ("#FDBA74", "rgba(63,63,70,0.45)", "#67E8F9")
            } else {
                ("#38BDF8", "rgba(51,65,85,0.45)", "#E0F2FE")
            };
            for i in 0..30 {
                let sx = 24.0 + i as f32 * (198.0 / 30.0);
                let fill = if i + 1 == active_segs { seg_head } else if i < active_segs { seg_on } else { seg_off };
                segs_svg.push_str(&format!(
                    r##"<rect x="{sx:.1}" y="159" width="4.4" height="8" rx="1.2" fill="{fill}"/>"##
                ));
            }
            let date_line = xml_esc(&format!("{w_full} • {m_full} {}, {}", lt.day, lt.year));
            let t_esc = xml_esc(temp_str);
            let (dig_fill, col_col, pm_fill) = if is_brass {
                ("url(#gAmberGlow)", "#67E8F9", "#FDBA74")
            } else {
                ("url(#gCyanGlow)", "#7DD3FC", "#E0F2FE")
            };
            format!(
                r##"<defs>{COMMON_DEFS}</defs>
                <text x="58" y="102" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="50" font-weight="700" fill="{dig_fill}" filter="url(#fGlowStrong)">{hr:02}</text>
                <text x="102" y="100" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="44" font-weight="700" fill="{col_col}">:</text>
                <text x="146" y="102" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="50" font-weight="700" fill="{dig_fill}" filter="url(#fGlowStrong)">{:02}</text>
                <text x="206" y="57" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="10.5" font-weight="700" fill="{pm_fill}">{ampm}</text>
                <text x="206" y="96" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="16" font-weight="700" fill="#F8FAFC">{:02}</text>
                <text x="{kx:.1}" y="149" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="9" font-weight="700" fill="{col_col}">{:02}s</text>
                {segs_svg}
                <circle cx="{kx:.1}" cy="163" r="4.8" fill="#FFFFFF" stroke="#38BDF8" stroke-width="1.8"/>
                <text x="20" y="220" font-family="Segoe UI, sans-serif" font-size="7.8" font-weight="600" fill="#CBD5E1">{date_line}</text>
                <text x="226" y="220" text-anchor="end" font-family="Segoe UI, sans-serif" font-size="7.8" font-weight="600" fill="#E2E8F0">{t_esc} • {bat}</text>"##,
                lt.minute, lt.second, lt.second
            )
        }
    };

    (format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{body}</svg>"#), w, h)
}

fn hand(window: &mut Window, cx_p: f32, cy_p: f32, a_rad: f32, len: f32, back: f32, thick: f32, col: Hsla) {
    let (dx, dy) = (a_rad.sin(), -a_rad.cos());
    let mut pb = PathBuilder::stroke(px(thick));
    pb.move_to(point(px(cx_p - dx * back), px(cy_p - dy * back)));
    pb.line_to(point(px(cx_p + dx * len), px(cy_p + dy * len)));
    if let Ok(p) = pb.build() {
        window.paint_path(p, col);
    }
}

pub fn render_clock(
    cache: &mut ClockLayerCache,
    style: EasyClockStyle,
    scale: f32,
    lt: ClockTime,
    elapsed_s: f32,
    temp_str: &str,
    bat_pct: Option<u8>,
) -> AnyElement {
    let (w, h) = clock_size(style);
    let hi_scale = (scale * 1.5).clamp(1.5, 3.0);

    let sk = hash_val((style as u8, hi_scale.to_bits()));
    if cache.static_key != sk || cache.static_img.is_none() {
        let (svg, lw, lh) = build_static_svg(style);
        cache.static_img = rasterize_svg(&svg, lw, lh, hi_scale);
        cache.static_key = sk;
    }

    // Smooth ~12 FPS tick when skeleton gears animate; exact 1s tick otherwise!
    let anim_tick = match style {
        EasyClockStyle::PrismFlip | EasyClockStyle::PrismAnalog | EasyClockStyle::CyberAnalog | EasyClockStyle::BrassAnalog => {
            (elapsed_s * 12.0).floor() as u64
        }
        _ => 0,
    };
    let dk = hash_val((style as u8, lt.hour, lt.minute, lt.second, lt.day, anim_tick, temp_str, bat_pct, hi_scale.to_bits()));
    if cache.dyn_key != dk || cache.dyn_img.is_none() {
        let (svg, lw, lh) = build_dynamic_svg(style, lt, elapsed_s, temp_str, bat_pct);
        cache.dyn_img = rasterize_svg(&svg, lw, lh, hi_scale);
        cache.dyn_key = dk;
    }

    let is_analog = matches!(style, EasyClockStyle::CyberAnalog | EasyClockStyle::BrassAnalog | EasyClockStyle::PrismAnalog);
    let sec_f = f32::from(lt.second) + f32::from(lt.millisecond) / 1000.0;
    let min_f = f32::from(lt.minute) + sec_f / 60.0;
    let hr_f = f32::from(lt.hour % 12) + min_f / 60.0;
    let h_ang = (hr_f / 12.0) * TAU;
    let m_ang = (min_f / 60.0) * TAU;
    let s_ang = (sec_f / 60.0) * TAU;
    let (h_col, s_col): (Hsla, Hsla) = match style {
        EasyClockStyle::BrassAnalog => (rgb(0xF5EFE4).into(), rgb(0xFDBA74).into()),
        EasyClockStyle::PrismAnalog => (rgb(0xE0F2FE).into(), rgb(0xC084FC).into()),
        _ => (rgb(0xE2E8F0).into(), rgb(0x38BDF8).into()),
    };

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
        .when(is_analog, |d| {
            d.child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                        let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                        let r = 86.0;
                        hand(window, cx_p, cy_p, h_ang, r * 0.52, 10.0, 5.0, h_col);
                        hand(window, cx_p, cy_p, m_ang, r * 0.78, 12.0, 3.6, h_col);
                        hand(window, cx_p, cy_p, s_ang, r * 0.88, 18.0, 1.5, s_col);
                        hand(window, cx_p, cy_p, s_ang, 1.0, 1.0, 6.5, s_col);
                    },
                )
                .size_full(),
            )
        })
        .into_any_element()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn all_nine_clocks_parse_and_rasterize_cleanly() {
        let lt = ClockTime { year: 2026, month: 12, day: 20, hour: 21, minute: 19, second: 29, millisecond: 500 };
        let styles = [
            EasyClockStyle::CyberFlip,
            EasyClockStyle::BrassFlip,
            EasyClockStyle::PrismFlip,
            EasyClockStyle::CyberAnalog,
            EasyClockStyle::BrassAnalog,
            EasyClockStyle::PrismAnalog,
            EasyClockStyle::CyberHud,
            EasyClockStyle::BrassTelemetry,
            EasyClockStyle::PrismDigital,
        ];
        let out_dir = std::env::var_os("EASYDOCK_WIDGET_PREVIEW_DIR").map(std::path::PathBuf::from);
        for st in styles {
            let (s_svg, sw, sh) = build_static_svg(st);
            let s_img = rasterize_svg(&s_svg, sw, sh, 2.0).expect("static svg rasterizes");
            let (d_svg, dw, dh) = build_dynamic_svg(st, lt, 3.2, "+22°C", Some(85));
            let d_img = rasterize_svg(&d_svg, dw, dh, 2.0).expect("dynamic svg rasterizes");
            if let Some(dir) = &out_dir {
                let _ = std::fs::create_dir_all(dir);
                save_composited_bgra(&s_img, &d_img, &dir.join(format!("clock_{st:?}.png")));
            }
        }
    }

    pub(crate) fn save_composited_bgra(bot: &RenderImage, top: &RenderImage, path: &std::path::Path) {
        let sz = bot.size(0);
        let (w, h) = (sz.width.0 as u32, sz.height.0 as u32);
        let Some(b_bytes) = bot.as_bytes(0) else { return };
        let Some(t_bytes) = top.as_bytes(0) else { return };
        let mut out = vec![0u8; (w * h * 4) as usize];
        for i in 0..(w * h) as usize {
            let o = i * 4;
            // Start on dark obsidian slate card so transparent cutouts read clearly in preview
            let (mut r, mut g, mut b) = (18.0f32, 22.0f32, 30.0f32);
            for src in [b_bytes, t_bytes] {
                let sb = src[o] as f32;
                let sg = src[o + 1] as f32;
                let sr = src[o + 2] as f32;
                let sa = src[o + 3] as f32 / 255.0;
                r = sr * sa + r * (1.0 - sa);
                g = sg * sa + g * (1.0 - sa);
                b = sb * sa + b * (1.0 - sa);
            }
            out[o] = r.clamp(0.0, 255.0) as u8;
            out[o + 1] = g.clamp(0.0, 255.0) as u8;
            out[o + 2] = b.clamp(0.0, 255.0) as u8;
            out[o + 3] = 255;
        }
        if let Some(img) = image::RgbaImage::from_raw(w, h, out) {
            let _ = img.save(path);
        }
    }
}
