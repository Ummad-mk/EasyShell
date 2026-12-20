//! Shared high-DPI SVG vector rasterization (`resvg` 0.46 -> GPUI premultiplied/straight BGRA `RenderImage`)
//! and precision hardware/crystal primitives used across all 13 desktop EasyWidgets.

use std::f32::consts::{PI, TAU};
use std::sync::{Arc, OnceLock};

use gpui_kit::RenderImage;
use resvg::{tiny_skia, usvg};

use super::plan::WeatherPicture;

fn font_db() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone()
}

/// Escapes dynamic strings (city, track, date, temp) safely before inserting into SVG text nodes.
pub fn xml_esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Rasterizes an SVG sized in `logical_w x logical_h` at `render_scale` into a GPUI `RenderImage` (BGRA bytes).
pub fn rasterize_svg(svg: &str, logical_w: f32, logical_h: f32, scale: f32) -> Option<Arc<RenderImage>> {
    let mut opt = usvg::Options::default();
    if svg.contains("<text") {
        opt.fontdb = font_db();
    }
    let tree = usvg::Tree::from_str(svg, &opt).ok()?;
    let s = scale.clamp(1.0, 3.0);
    let pw = (logical_w * s).ceil().max(1.0) as u32;
    let ph = (logical_h * s).ceil().max(1.0) as u32;
    let mut pix = tiny_skia::Pixmap::new(pw, ph)?;
    let sx = pw as f32 / tree.size().width().max(1.0);
    let sy = ph as f32 / tree.size().height().max(1.0);
    resvg::render(&tree, tiny_skia::Transform::from_scale(sx, sy), &mut pix.as_mut());
    // Convert tiny_skia premultiplied RGBA -> straight BGRA expected by GPUI RenderImage
    let mut data = pix.take();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
        px.swap(0, 2);
    }
    let buf = image::RgbaImage::from_raw(pw, ph, data)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
}

/// Computes an SVG path string (`M ... L ... Z`) for a machined gear wheel centered at `(cx, cy)`.
pub fn svg_gear_path(cx: f32, cy: f32, r_outer: f32, r_root: f32, teeth: usize, phase_rad: f32) -> String {
    let n = teeth.max(6);
    let mut d = String::with_capacity(n * 38);
    let step = TAU / n as f32;
    for i in 0..n {
        let a0 = phase_rad + i as f32 * step;
        let a1 = a0 + step * 0.20;
        let a2 = a0 + step * 0.44;
        let a3 = a0 + step * 0.64;
        let p0 = (cx + a0.cos() * r_root, cy + a0.sin() * r_root);
        let p1 = (cx + a1.cos() * r_outer, cy + a1.sin() * r_outer);
        let p2 = (cx + a2.cos() * r_outer, cy + a2.sin() * r_outer);
        let p3 = (cx + a3.cos() * r_root, cy + a3.sin() * r_root);
        if i == 0 {
            d.push_str(&format!("M {:.2} {:.2}", p0.0, p0.1));
        } else {
            d.push_str(&format!(" L {:.2} {:.2}", p0.0, p0.1));
        }
        d.push_str(&format!(
            " L {:.2} {:.2} L {:.2} {:.2} L {:.2} {:.2}",
            p1.0, p1.1, p2.0, p2.1, p3.0, p3.1
        ));
    }
    d.push_str(" Z");
    d
}

/// Returns complete `<g>` SVG markup for a skeleton cogwheel with spokes, inner ring, and hub collar.
pub fn svg_gear(cx: f32, cy: f32, r_outer: f32, teeth: usize, spokes: usize, phase_rad: f32, fill: &str, stroke: &str, hole_fill: &str) -> String {
    let r_root = r_outer * 0.84;
    let r_rim_in = r_outer * 0.62;
    let r_hub = r_outer * 0.25;
    let gear_d = svg_gear_path(cx, cy, r_outer, r_root, teeth, phase_rad);
    let mut spoke_svg = String::new();
    for i in 0..spokes.max(4) {
        let a = phase_rad + (i as f32 / spokes.max(4) as f32) * TAU;
        let x1 = cx + a.cos() * (r_hub * 0.8);
        let y1 = cy + a.sin() * (r_hub * 0.8);
        let x2 = cx + a.cos() * (r_rim_in + 1.2);
        let y2 = cy + a.sin() * (r_rim_in + 1.2);
        spoke_svg.push_str(&format!(
            r#"<line x1="{x1:.2}" y1="{y1:.2}" x2="{x2:.2}" y2="{y2:.2}" stroke="{fill}" stroke-width="2.2" stroke-linecap="round"/>"#
        ));
    }
    format!(
        r#"<g>
            <path d="{gear_d}" fill="{fill}" stroke="{stroke}" stroke-width="0.7"/>
            <circle cx="{cx:.2}" cy="{cy:.2}" r="{r_rim_in:.2}" fill="{hole_fill}" stroke="{stroke}" stroke-width="0.8"/>
            {spoke_svg}
            <circle cx="{cx:.2}" cy="{cy:.2}" r="{r_hub:.2}" fill="{fill}" stroke="{stroke}" stroke-width="0.7"/>
            <circle cx="{cx:.2}" cy="{cy:.2}" r="{:.2}" fill="{hole_fill}"/>
        </g>"#,
        r_hub * 0.42
    )
}

/// Slotted machined screw head SVG markup.
pub fn svg_screw(cx: f32, cy: f32, r: f32, brass: bool, slot_angle: f32) -> String {
    let (rim, face, slot) = if brass {
        ("#6B532B", "#D1AE6C", "#2A2010")
    } else {
        ("#334155", "#94A3B8", "#111827")
    };
    let dx = slot_angle.cos() * (r * 0.72);
    let dy = slot_angle.sin() * (r * 0.72);
    format!(
        r#"<g>
            <circle cx="{cx:.2}" cy="{cy:.2}" r="{r:.2}" fill="{face}" stroke="{rim}" stroke-width="0.9"/>
            <circle cx="{:.2}" cy="{:.2}" r="{:.2}" fill="none" stroke="rgba(255,255,255,0.45)" stroke-width="0.6"/>
            <line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="{slot}" stroke-width="1.25" stroke-linecap="round"/>
        </g>"#,
        cx,
        cy,
        (r - 0.6).max(0.5),
        cx - dx,
        cy - dy,
        cx + dx,
        cy + dy
    )
}

/// Machined fluted / coin-edge circular ring (`notches` ridges around `r_outer`).
pub fn svg_fluted_ring(cx: f32, cy: f32, r_outer: f32, notches: usize, col_light: &str, col_dark: &str) -> String {
    let mut s = String::with_capacity(notches * 95);
    for i in 0..notches {
        let a = (i as f32 / notches as f32) * TAU;
        let x1 = cx + a.cos() * (r_outer - 2.6);
        let y1 = cy + a.sin() * (r_outer - 2.6);
        let x2 = cx + a.cos() * r_outer;
        let y2 = cy + a.sin() * r_outer;
        let col = if i % 2 == 0 { col_light } else { col_dark };
        s.push_str(&format!(
            r#"<line x1="{x1:.2}" y1="{y1:.2}" x2="{x2:.2}" y2="{y2:.2}" stroke="{col}" stroke-width="1.35" stroke-linecap="butt"/>"#
        ));
    }
    s
}

/// Renders a faceted hexagonal SVG path centered at `(cx, cy)` with radius `r`.
pub fn svg_hex_path(cx: f32, cy: f32, r: f32, flat_top: bool) -> String {
    let offset = if flat_top { 0.0 } else { PI / 6.0 };
    let mut d = String::new();
    for i in 0..6 {
        let a = offset + i as f32 * (TAU / 6.0);
        let x = cx + a.cos() * r;
        let y = cy + a.sin() * r;
        if i == 0 {
            d.push_str(&format!("M {x:.2} {y:.2}"));
        } else {
            d.push_str(&format!(" L {x:.2} {y:.2}"));
        }
    }
    d.push_str(" Z");
    d
}

/// SVG `<defs>` gradient library common across widgets.
pub const COMMON_DEFS: &str = r##"
<linearGradient id="gSteel" x1="0%" y1="0%" x2="100%" y2="100%">
  <stop offset="0%" stop-color="#6A7078"/>
  <stop offset="48%" stop-color="#484D54"/>
  <stop offset="100%" stop-color="#2D3137"/>
</linearGradient>
<linearGradient id="gOlive" x1="0%" y1="0%" x2="15%" y2="100%">
  <stop offset="0%" stop-color="#5B5E57"/>
  <stop offset="12%" stop-color="#41443E"/>
  <stop offset="88%" stop-color="#333530"/>
  <stop offset="100%" stop-color="#222420"/>
</linearGradient>
<linearGradient id="gBrass" x1="0%" y1="0%" x2="100%" y2="100%">
  <stop offset="0%" stop-color="#E4C788"/>
  <stop offset="50%" stop-color="#B99452"/>
  <stop offset="100%" stop-color="#765B2B"/>
</linearGradient>
<linearGradient id="gBrassH" x1="0%" y1="0%" x2="0%" y2="100%">
  <stop offset="0%" stop-color="#DEC080"/>
  <stop offset="50%" stop-color="#B59150"/>
  <stop offset="100%" stop-color="#7F6230"/>
</linearGradient>
<linearGradient id="gPrismEdge" x1="0%" y1="0%" x2="100%" y2="100%">
  <stop offset="0%" stop-color="#A5F3FC" stop-opacity="0.95"/>
  <stop offset="32%" stop-color="#E0E7FF" stop-opacity="0.88"/>
  <stop offset="68%" stop-color="#E879F9" stop-opacity="0.85"/>
  <stop offset="100%" stop-color="#67E8F9" stop-opacity="0.95"/>
</linearGradient>
<linearGradient id="gPrismNum" x1="0%" y1="0%" x2="100%" y2="100%">
  <stop offset="0%" stop-color="#E0F2FE"/>
  <stop offset="48%" stop-color="#C4B5FD"/>
  <stop offset="100%" stop-color="#67E8F9"/>
</linearGradient>
<linearGradient id="gAmberGlow" x1="0%" y1="0%" x2="0%" y2="100%">
  <stop offset="0%" stop-color="#FFE0A6"/>
  <stop offset="55%" stop-color="#F7B267"/>
  <stop offset="100%" stop-color="#DE8A3C"/>
</linearGradient>
<linearGradient id="gCyanGlow" x1="0%" y1="0%" x2="0%" y2="100%">
  <stop offset="0%" stop-color="#F0F9FF"/>
  <stop offset="55%" stop-color="#7DD3FC"/>
  <stop offset="100%" stop-color="#38BDF8"/>
</linearGradient>
<radialGradient id="gSunCore" cx="50%" cy="50%" r="50%">
  <stop offset="0%" stop-color="#FFFBEB"/>
  <stop offset="45%" stop-color="#FBBF24"/>
  <stop offset="85%" stop-color="#F59E0B" stop-opacity="0.75"/>
  <stop offset="100%" stop-color="#D97706" stop-opacity="0"/>
</radialGradient>
<linearGradient id="gGlassCloud" x1="0%" y1="0%" x2="0%" y2="100%">
  <stop offset="0%" stop-color="#FFFFFF" stop-opacity="0.92"/>
  <stop offset="55%" stop-color="#E2E8F0" stop-opacity="0.78"/>
  <stop offset="100%" stop-color="#94A3B8" stop-opacity="0.58"/>
</linearGradient>
<linearGradient id="gCircuitCloud" x1="0%" y1="0%" x2="100%" y2="100%">
  <stop offset="0%" stop-color="#A8A29E" stop-opacity="0.34"/>
  <stop offset="50%" stop-color="#57534E" stop-opacity="0.45"/>
  <stop offset="100%" stop-color="#292524" stop-opacity="0.62"/>
</linearGradient>
<filter id="fBlurSoft" x="-30%" y="-30%" width="160%" height="160%">
  <feGaussianBlur stdDeviation="2.6"/>
</filter>
<filter id="fGlowStrong" x="-35%" y="-35%" width="170%" height="170%">
  <feGaussianBlur stdDeviation="3.4" result="b"/>
  <feMerge>
    <feMergeNode in="b"/>
    <feMergeNode in="SourceGraphic"/>
  </feMerge>
</filter>
"##;

/// Renders a crisp volumetric SVG weather illustration (`circuit_glass` = PCB smoked-glass cloud + amber sun for Atmos SYS-04;
/// otherwise lush iridescent/3D glass cloud + radiant sun + animated rain/snow particles).
pub fn svg_weather_scene(
    cx: f32,
    cy: f32,
    sc: f32,
    pic: WeatherPicture,
    elapsed_s: f32,
    circuit_glass: bool,
    crystal_orb: bool,
) -> String {
    let show_sun = matches!(pic, WeatherPicture::Sun | WeatherPicture::CloudSun | WeatherPicture::Rain | WeatherPicture::Drizzle);
    let show_moon = matches!(pic, WeatherPicture::Moon | WeatherPicture::CloudMoon);
    let show_cloud = !matches!(pic, WeatherPicture::Sun | WeatherPicture::Moon);
    let has_precip = matches!(pic, WeatherPicture::Rain | WeatherPicture::Drizzle | WeatherPicture::Thunder | WeatherPicture::Hail | WeatherPicture::Snow);
    let is_snow = matches!(pic, WeatherPicture::Snow);
    let bob = (elapsed_s * 1.5).sin() * 1.8 * sc;

    let mut out = String::new();

    if show_sun {
        let sx = cx + 11.0 * sc;
        let sy = cy - 9.0 * sc;
        let r_glow = 24.0 * sc;
        let r_core = 11.5 * sc;
        out.push_str(&format!(r#"<circle cx="{sx:.2}" cy="{sy:.2}" r="{r_glow:.2}" fill="url(#gSunCore)"/>"#));
        let rays = 14;
        for i in 0..rays {
            let a = (i as f32 / rays as f32) * TAU + elapsed_s * 0.18;
            let r1 = (13.5 + (i % 2) as f32 * 1.0) * sc;
            let r2 = (21.5 + (elapsed_s * 2.0 + i as f32).sin() * 1.2) * sc;
            let x1 = sx + a.cos() * r1;
            let y1 = sy + a.sin() * r1;
            let x2 = sx + a.cos() * r2;
            let y2 = sy + a.sin() * r2;
            out.push_str(&format!(
                r##"<line x1="{x1:.2}" y1="{y1:.2}" x2="{x2:.2}" y2="{y2:.2}" stroke="#FBBF24" stroke-width="{:.2}" stroke-linecap="round" opacity="0.88"/>"##,
                1.65 * sc
            ));
        }
        out.push_str(&format!(r##"<circle cx="{sx:.2}" cy="{sy:.2}" r="{r_core:.2}" fill="#FDE68A" stroke="#F59E0B" stroke-width="{:.2}"/>"##, 1.0 * sc));
    } else if show_moon {
        let mx = cx + 9.0 * sc;
        let my = cy - 7.0 * sc;
        let r = 11.0 * sc;
        out.push_str(&format!(
            r##"<path d="M {x:.2} {y0:.2} A {r:.2} {r:.2} 0 1 0 {x:.2} {y1:.2} A {ri:.2} {ri:.2} 0 1 1 {x:.2} {y0:.2} Z" fill="#E0F2FE" opacity="0.92"/>"##,
            x = mx,
            y0 = my - r,
            y1 = my + r,
            r = r,
            ri = r * 0.78
        ));
    }

    if show_cloud {
        let bx = cx - 4.0 * sc;
        let by = cy + 6.0 * sc + bob;
        let cloud_d = format!(
            "M {x0:.2} {y_base:.2} H {x_right:.2} C {c1x:.2} {y_base:.2} {c1x:.2} {y_mid:.2} {r_arc_x:.2} {y_mid:.2} \
             C {c2x:.2} {y_top1:.2} {top_x:.2} {y_top2:.2} {mid_x:.2} {y_crown:.2} \
             C {l_cx:.2} {y_top2:.2} {l_ax:.2} {y_lmid:.2} {l_start:.2} {y_lmid2:.2} \
             C {c0x:.2} {y_lmid2:.2} {c0x:.2} {y_base:.2} {x0:.2} {y_base:.2} Z",
            x0 = bx - 22.0 * sc,
            x_right = bx + 22.0 * sc,
            y_base = by + 13.0 * sc,
            c1x = bx + 31.0 * sc,
            y_mid = by - 1.0 * sc,
            r_arc_x = bx + 20.0 * sc,
            c2x = bx + 21.0 * sc,
            y_top1 = by - 15.0 * sc,
            top_x = bx + 7.0 * sc,
            y_top2 = by - 19.0 * sc,
            mid_x = bx - 3.0 * sc,
            y_crown = by - 14.0 * sc,
            l_cx = bx - 14.0 * sc,
            l_ax = bx - 21.0 * sc,
            y_lmid = by - 6.0 * sc,
            l_start = bx - 22.0 * sc,
            y_lmid2 = by - 2.0 * sc,
            c0x = bx - 31.0 * sc,
        );

        if circuit_glass {
            out.push_str(&format!(
                r##"<path d="{cloud_d}" fill="url(#gCircuitCloud)" stroke="#E7E5E4" stroke-width="{:.2}" stroke-opacity="0.72"/>"##,
                1.35 * sc
            ));
            // Inner glowing amber/cyan circuit board traces inside cloud silhouette (matching df7c79b4.jpg)
            let p1 = format!("M {:.2} {:.2} L {:.2} {:.2} L {:.2} {:.2}", bx - 22.0 * sc, by + 5.0 * sc, bx - 9.0 * sc, by + 5.0 * sc, bx - 3.0 * sc, by + 1.0 * sc);
            let p2 = format!("M {:.2} {:.2} L {:.2} {:.2} L {:.2} {:.2}", bx - 20.0 * sc, by + 9.0 * sc, bx - 4.0 * sc, by + 9.0 * sc, bx + 4.0 * sc, by + 5.0 * sc);
            let p3 = format!("M {:.2} {:.2} L {:.2} {:.2} L {:.2} {:.2}", bx + 3.0 * sc, by + 11.0 * sc, bx + 12.0 * sc, by + 11.0 * sc, bx + 18.0 * sc, by + 7.0 * sc);
            for (pd, node_x, node_y) in [
                (p1, bx - 3.0 * sc, by + 1.0 * sc),
                (p2, bx + 4.0 * sc, by + 5.0 * sc),
                (p3, bx + 18.0 * sc, by + 7.0 * sc),
            ] {
                out.push_str(&format!(
                    r##"<path d="{pd}" fill="none" stroke="#FBBF77" stroke-width="{:.2}" opacity="0.85"/>
                       <circle cx="{node_x:.2}" cy="{node_y:.2}" r="{:.2}" fill="#FEF3C7"/>"##,
                    1.05 * sc,
                    1.8 * sc
                ));
            }
        } else {
            let stroke_col = if crystal_orb { "#E0F2FE" } else { "#FFFFFF" };
            out.push_str(&format!(
                r##"<path d="{cloud_d}" fill="url(#gGlassCloud)" stroke="{stroke_col}" stroke-width="{:.2}" stroke-opacity="0.82"/>"##,
                1.1 * sc
            ));
            if crystal_orb {
                // Faceted polyhedral highlights inside crystal cloud (matching a14bf56b.jpg)
                out.push_str(&format!(
                    r##"<polygon points="{:.2},{:.2} {:.2},{:.2} {:.2},{:.2}" fill="#A5F3FC" fill-opacity="0.32"/>
                       <polygon points="{:.2},{:.2} {:.2},{:.2} {:.2},{:.2}" fill="#FBCFE8" fill-opacity="0.28"/>"##,
                    bx - 16.0 * sc, by + 4.0 * sc, bx - 2.0 * sc, by - 10.0 * sc, bx + 4.0 * sc, by + 7.0 * sc,
                    bx - 2.0 * sc, by - 10.0 * sc, bx + 14.0 * sc, by - 2.0 * sc, bx + 4.0 * sc, by + 7.0 * sc,
                ));
            }
        }
    }

    if has_precip || crystal_orb {
        let count = if is_snow { 7 } else { 8 };
        for i in 0..count {
            let seed = (i as f32 * 0.618_034) % 1.0;
            let fall = (elapsed_s * (if is_snow { 0.45 } else { 1.1 }) + seed) % 1.0;
            let px_x = cx - 22.0 * sc + seed * 44.0 * sc + if is_snow { (elapsed_s * 2.0 + i as f32).sin() * 2.0 * sc } else { 0.0 };
            let px_y = cy + 16.0 * sc + fall * 16.0 * sc;
            if is_snow {
                out.push_str(&format!(r##"<circle cx="{px_x:.2}" cy="{px_y:.2}" r="{:.2}" fill="#F0F9FF" opacity="0.88"/>"##, 1.5 * sc));
            } else {
                out.push_str(&format!(
                    r##"<line x1="{px_x:.2}" y1="{px_y:.2}" x2="{:.2}" y2="{:.2}" stroke="#BAE6FD" stroke-width="{:.2}" stroke-linecap="round" opacity="{:.2}"/>"##,
                    px_x,
                    px_y + 4.5 * sc,
                    1.2 * sc,
                    if has_precip { 0.85 } else { 0.50 }
                ));
            }
        }
    }

    out
}
