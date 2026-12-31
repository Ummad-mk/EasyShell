//! Pure synced LRC lyrics parser and active-line resolver for EasyIsland media playback.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricLine {
    /// Timestamp in milliseconds from the start of the track.
    pub time_ms: u64,
    pub text: String,
}

/// Parses standard `[mm:ss.xx]` or `[mm:ss.xxx]` LRC synced lyrics into a sorted list of lines.
/// Supports multiple timestamps on a single line (e.g. `[00:12.00][01:12.00]Chorus`).
pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut out = Vec::new();
    for raw in lrc.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while let Some(after_open) = rest.strip_prefix('[') {
            let Some(close) = after_open.find(']') else { break };
            let tag = &after_open[..close];
            if let Some(ms) = parse_timestamp(tag) {
                stamps.push(ms);
                rest = &after_open[close + 1..];
            } else {
                // Skip metadata tags like [ar:...], [ti:...], [offset:...].
                rest = "";
                break;
            }
        }
        let text = rest.trim();
        if stamps.is_empty() || text.is_empty() {
            continue;
        }
        for time_ms in stamps {
            out.push(LyricLine { time_ms, text: text.to_string() });
        }
    }
    out.sort_by_key(|l| l.time_ms);
    out
}

fn parse_timestamp(tag: &str) -> Option<u64> {
    let (min_s, sec_part) = tag.split_once(':')?;
    let mins: u64 = min_s.trim().parse().ok()?;
    let (sec_s, frac_ms) = if let Some((s, f)) = sec_part.split_once('.') {
        let ms = match f.len() {
            0 => 0,
            1 => f.parse::<u64>().ok()? * 100,
            2 => f.parse::<u64>().ok()? * 10,
            _ => f[..3].parse::<u64>().ok()?,
        };
        (s, ms)
    } else {
        (sec_part, 0)
    };
    let secs: u64 = sec_s.trim().parse().ok()?;
    if secs >= 60 {
        return None;
    }
    Some((mins * 60 + secs) * 1000 + frac_ms)
}

/// Returns the index of the lyric line active at `position_ms`, if any.
pub fn active_line_index(lines: &[LyricLine], position_ms: u64) -> Option<usize> {
    if lines.is_empty() || position_ms < lines[0].time_ms {
        return None;
    }
    match lines.binary_search_by_key(&position_ms, |l| l.time_ms) {
        Ok(i) => Some(i),
        Err(i) => Some(i.saturating_sub(1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multi_stamp_lrc_and_finds_active_line() {
        let sample = "\
[ti:Test Song]
[ar:Artist]
[00:10.50]First line
[00:15.200][00:45.00]Chorus
[00:20.00]Second verse
";
        let lines = parse_lrc(sample);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0], LyricLine { time_ms: 10_500, text: "First line".into() });
        assert_eq!(lines[1], LyricLine { time_ms: 15_200, text: "Chorus".into() });
        assert_eq!(lines[2], LyricLine { time_ms: 20_000, text: "Second verse".into() });
        assert_eq!(lines[3], LyricLine { time_ms: 45_000, text: "Chorus".into() });
        assert_eq!(active_line_index(&lines, 5_000), None);
        assert_eq!(active_line_index(&lines, 10_500), Some(0));
        assert_eq!(active_line_index(&lines, 18_000), Some(1));
        assert_eq!(active_line_index(&lines, 50_000), Some(3));
    }
}
