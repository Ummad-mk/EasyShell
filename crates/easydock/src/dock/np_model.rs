//! What the Now Playing card works out without drawing anything.

use std::time::{Duration, Instant};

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

/// How many bars the track line has.
pub const BARS: usize = 78;

/// How loud it is now, 0 to 1, from the spectrum's bands.
pub fn loudness(bands: &[f32]) -> f32 {
    (bands.iter().sum::<f32>() / bands.len().max(1) as f32 * 1.8).clamp(0.0, 1.0)
}

/// The loudness heard at each stretch of the track, so that the line draws the song as far as it has been heard.
#[derive(Default)]
pub struct Heard {
    track: String,
    bars: Vec<f32>,
}

impl Heard {
    /// Which track is playing: another one starts with an empty line.
    pub fn track(&mut self, track: String) {
        if self.track != track || self.bars.len() != BARS {
            self.track = track;
            self.bars = vec![0.0; BARS];
        }
    }

    /// Notes the loudness at the place `at` (0 to 1) of the track.
    pub fn hear(&mut self, at: f32, level: f32) {
        if let Some(bar) = self.bars.get_mut(((at * BARS as f32) as usize).min(BARS - 1)) {
            *bar = bar.max(level);
        }
    }

    pub fn bars(&self) -> &[f32] {
        &self.bars
    }
}

/// A number on its way from one value to another, fast first and slowing at the end.
#[derive(Clone, Copy)]
pub struct Tween {
    from: f32,
    to: f32,
    start: Instant,
    ms: u32,
}

impl Tween {
    pub fn still(value: f32) -> Self {
        Tween { from: value, to: value, start: Instant::now(), ms: 0 }
    }

    /// Heads for `to` from wherever it is, over `ms` (0: there at once). Heading there already, it carries on.
    pub fn go(&mut self, to: f32, ms: u32, now: Instant) {
        if to != self.to {
            self.run(self.at(now), to, ms, now);
        }
    }

    /// Starts over, from `from`.
    pub fn run(&mut self, from: f32, to: f32, ms: u32, now: Instant) {
        *self = Tween { from, to, start: now, ms };
    }

    pub fn at(&self, now: Instant) -> f32 {
        if !self.running(now) {
            return self.to;
        }
        let t = now.saturating_duration_since(self.start).as_secs_f32() * 1000.0 / self.ms as f32;
        self.from + (self.to - self.from) * (1.0 - (1.0 - t).powi(3))
    }

    pub fn running(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) < Duration::from_millis(self.ms.into())
    }
}

/// The players offered by name: the first three, the one shown taking the third place when it is further down the list.
pub fn players_shown<'a>(players: &'a [(String, String)], current: &str) -> Vec<&'a (String, String)> {
    let mut shown: Vec<_> = players.iter().take(3).collect();
    if !shown.iter().any(|(id, _)| id == current)
        && let Some(now) = players.iter().find(|(id, _)| id == current)
        && let Some(last) = shown.last_mut()
    {
        *last = now;
    }
    shown
}

/// When the card's sleep timer pauses the music.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sleep {
    Minutes(u32),
    EndOfTrack,
}

/// Is it time to pause: `left` of a timer in minutes has run out, or the track the timer was set on ends (`remaining_ms` of it)
/// or has already given way to another (`changed`).
pub fn sleep_due(kind: Sleep, left: Duration, changed: bool, remaining_ms: Option<u64>) -> bool {
    match kind {
        Sleep::Minutes(_) => left.is_zero(),
        Sleep::EndOfTrack => changed || remaining_ms.is_some_and(|ms| ms <= 900),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sleep_timer_waits_for_its_minutes_or_the_end_of_the_track() {
        let (none, some) = (Duration::ZERO, Duration::from_secs(1));
        assert!(!sleep_due(Sleep::Minutes(15), some, true, Some(0)), "minutes: the track does not matter");
        assert!(sleep_due(Sleep::Minutes(15), none, false, None));
        assert!(!sleep_due(Sleep::EndOfTrack, none, false, Some(5_000)));
        assert!(!sleep_due(Sleep::EndOfTrack, none, false, None));
        assert!(sleep_due(Sleep::EndOfTrack, some, false, Some(900)));
        assert!(sleep_due(Sleep::EndOfTrack, some, true, None));
    }

    #[test]
    fn three_players_are_offered_and_the_one_shown_is_among_them() {
        let all: Vec<(String, String)> = ["a", "b", "c", "d"].map(|n| (n.to_string(), n.to_uppercase())).into();
        let ids = |current| players_shown(&all, current).iter().map(|p| p.0.as_str()).collect::<Vec<_>>();
        assert_eq!(ids("a"), ["a", "b", "c"]);
        assert_eq!(ids("d"), ["a", "b", "d"]);
        assert_eq!(players_shown(&all[..1], "a").len(), 1);
        assert!(players_shown(&[], "a").is_empty());
    }

    #[test]
    fn a_tween_eases_out_turns_round_from_where_it_is_and_snaps_when_off() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut t = Tween::still(1.0);
        t.go(0.0, 200, t0);
        assert_eq!(t.at(t0), 1.0);
        assert!(t.at(t0 + ms(100)) < 0.2, "most of the way at half time");
        assert_eq!(t.at(t0 + ms(200)), 0.0);
        assert!(t.running(t0 + ms(199)) && !t.running(t0 + ms(200)));
        let mid = t.at(t0 + ms(100));
        t.go(1.0, 200, t0 + ms(100));
        assert!((t.at(t0 + ms(100)) - mid).abs() < 1e-6);
        t.go(0.5, 0, t0);
        assert_eq!((t.at(t0), t.running(t0)), (0.5, false));
    }

    #[test]
    fn the_line_keeps_what_was_heard_until_the_track_changes() {
        let mut h = Heard::default();
        h.track("one".into());
        h.hear(0.0, 0.3);
        h.hear(0.0, 0.2);
        h.hear(1.0, 0.9);
        assert_eq!((h.bars()[0], h.bars()[1], h.bars()[BARS - 1]), (0.3, 0.0, 0.9));
        h.track("one".into());
        assert_eq!(h.bars()[0], 0.3);
        h.track("two".into());
        assert!(h.bars().iter().all(|&v| v == 0.0));
        assert_eq!(loudness(&[0.0; 8]), 0.0);
        assert_eq!(loudness(&[1.0; 8]), 1.0);
    }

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
