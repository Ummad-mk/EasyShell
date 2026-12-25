//! What the Now Playing card works out without drawing anything.

/// A colour as red, green and blue, each 0 to 1.
pub type Rgb = [f32; 3];

/// The colour of a cover (BGRA pixels): the hue that covers most of its colourful part. `None` for a cover with next to no colour
/// (white, black, grey), where the theme's own accent is the better one.
pub fn cover_tint(bgra: &[u8]) -> Option<Rgb> {
    let pixels = bgra.len() / 4;
    let step = (pixels / 4096).max(1);
    let mut buckets = [(0.0f32, [0.0f32; 3]); 12];
    let mut seen = 0usize;
    for p in bgra.as_chunks::<4>().0.iter().step_by(step) {
        seen += 1;
        let [r, g, b] = [p[2], p[1], p[0]].map(|v| v as f32 / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let chroma = max - min;
        if chroma < 0.15 || max < 0.2 {
            continue;
        }
        let hue = if max == r {
            ((g - b) / chroma).rem_euclid(6.0)
        } else if max == g {
            (b - r) / chroma + 2.0
        } else {
            (r - g) / chroma + 4.0
        };
        let bucket = &mut buckets[((hue * 2.0) as usize).min(11)];
        bucket.0 += chroma;
        for (sum, v) in bucket.1.iter_mut().zip([r, g, b]) {
            *sum += v * chroma;
        }
    }
    let (weight, sum) = buckets.into_iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    // a few stray coloured pixels do not make a cover colourful
    (weight > seen as f32 * 0.02).then(|| sum.map(|v| v / weight))
}

/// How bright a colour is to the eye (the WCAG figure).
fn luminance(c: Rgb) -> f32 {
    let [r, g, b] = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The WCAG contrast of two colours, 1 to 21.
pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (x, y) = (luminance(a) + 0.05, luminance(b) + 0.05);
    x.max(y) / x.min(y)
}

pub const BLACK: Rgb = [0.0; 3];
pub const WHITE: Rgb = [1.0; 3];

/// Black or white, whichever reads better on `fill`.
pub fn on(fill: Rgb) -> Rgb {
    if contrast(fill, BLACK) >= contrast(fill, WHITE) { BLACK } else { WHITE }
}

/// `tint` moved towards white (on a dark card) or black (on a light one) just far enough to stand out from the card (3 to 1, what
/// WCAG asks of a control).
pub fn readable(tint: Rgb, card: Rgb) -> Rgb {
    let towards = on(card);
    (0..=20)
        .map(|i| {
            let k = i as f32 / 20.0;
            [0, 1, 2].map(|c| tint[c] + (towards[c] - tint[c]) * k)
        })
        .find(|&c| contrast(c, card) >= 3.0)
        .unwrap_or(towards)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cover(rgb: [u8; 3]) -> Vec<u8> {
        [rgb[2], rgb[1], rgb[0], 255].repeat(64 * 64)
    }

    #[test]
    fn a_colourful_cover_gives_its_colour_and_a_grey_one_none() {
        let red = cover_tint(&cover([200, 30, 30])).expect("red is a colour");
        assert!(red[0] > 0.7 && red[1] < 0.2 && red[2] < 0.2);
        for grey in [[255, 255, 255], [0, 0, 0], [128, 128, 128]] {
            assert_eq!(cover_tint(&cover(grey)), None);
        }
        // mostly white with a tenth of blue: blue
        let mut art = cover([255, 255, 255]);
        art[..cover([0, 0, 0]).len() / 10 / 4 * 4].copy_from_slice(&cover([20, 40, 220])[..64 * 64 * 4 / 10 / 4 * 4]);
        assert!(cover_tint(&art).is_some_and(|c| c[2] > 0.8));
        assert_eq!(cover_tint(&[]), None);
    }

    #[test]
    fn the_colour_stands_out_on_light_and_dark_cards() {
        let dark = [22.0, 24.0, 31.0].map(|v| v / 255.0);
        let light = [248.0, 249.0, 251.0].map(|v| v / 255.0);
        for tint in [[1.0, 1.0, 0.2], [0.05, 0.05, 0.3], [0.9, 0.2, 0.2], [0.3, 1.0, 1.0]] {
            for card in [dark, light] {
                let c = readable(tint, card);
                assert!(contrast(c, card) >= 3.0, "{tint:?} on {card:?} gave {c:?}");
                assert!(contrast(on(c), c) >= 4.5, "the mark on the button reads: {c:?}");
            }
        }
        // one that already stands out is left as it is
        assert_eq!(readable([1.0, 1.0, 0.2], dark), [1.0, 1.0, 0.2]);
    }
}
