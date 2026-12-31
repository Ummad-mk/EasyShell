//! Pure smart search helpers for EasyStart:
//! - Inline date math (`today + 90`, `today - 14`, `2026-12-31 - today`)
//! - Quick timer parsing (`timer 10`, `timer 90s`, `timer 1h`)
//! - Frequency-based query habit tracker (`SearchHabits`)

use std::collections::HashMap;

use chrono::{Datelike, Duration, NaiveDate};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SmartAnswer {
    /// Computed calendar date or day difference.
    DateResult { title: String, value: String },
    /// Quick countdown timer request in seconds.
    StartTimer { seconds: u64, label: String },
}

/// Evaluates `query` for inline date math or quick timer commands.
pub fn eval_smart_query(query: &str, today: NaiveDate) -> Option<SmartAnswer> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }

    // Quick timer: "timer 10", "timer 15m", "timer 90s", "timer 1h"
    if let Some(rest) = q.strip_prefix("timer ").map(str::trim) {
        if let Some(secs) = parse_timer_secs(rest) {
            let label = format_timer_label(secs);
            return Some(SmartAnswer::StartTimer { seconds: secs, label });
        }
    }

    // Date arithmetic: "today + 90" or "today - 14"
    if let Some(rest) = q.strip_prefix("today").map(str::trim) {
        if let Some(days_s) = rest.strip_prefix('+').map(str::trim) {
            if let Ok(days) = days_s.parse::<i64>() {
                if days.abs() <= 36_500 {
                    let target = today.checked_add_signed(Duration::days(days))?;
                    return Some(SmartAnswer::DateResult {
                        title: format!("today + {days} days"),
                        value: format!("{:04}-{:02}-{:02} ({})", target.year(), target.month(), target.day(), target.format("%a")),
                    });
                }
            }
        } else if let Some(days_s) = rest.strip_prefix('-').map(str::trim) {
            if let Ok(days) = days_s.parse::<i64>() {
                if days.abs() <= 36_500 {
                    let target = today.checked_sub_signed(Duration::days(days))?;
                    return Some(SmartAnswer::DateResult {
                        title: format!("today - {days} days"),
                        value: format!("{:04}-{:02}-{:02} ({})", target.year(), target.month(), target.day(), target.format("%a")),
                    });
                }
            }
        }
    }

    // Date difference: "2026-12-31 - today" or "31.12.2026 - today"
    if let Some((lhs, rhs)) = q.rsplit_once('-') {
        if rhs.trim() == "today" {
            let lhs = lhs.trim();
            let date = NaiveDate::parse_from_str(lhs, "%Y-%m-%d")
                .or_else(|_| NaiveDate::parse_from_str(lhs, "%d.%m.%Y"))
                .ok()?;
            let diff = date.signed_duration_since(today).num_days();
            return Some(SmartAnswer::DateResult {
                title: format!("{lhs} - today"),
                value: format!("{diff} days"),
            });
        }
    }

    None
}

fn parse_timer_secs(s: &str) -> Option<u64> {
    if s.is_empty() {
        return None;
    }
    let (num_s, mult) = if let Some(n) = s.strip_suffix('s') {
        (n.trim(), 1u64)
    } else if let Some(n) = s.strip_suffix('m') {
        (n.trim(), 60u64)
    } else if let Some(n) = s.strip_suffix('h') {
        (n.trim(), 3600u64)
    } else {
        (s, 60u64) // Default unit: minutes ("timer 10" = 10 min)
    };
    let val = num_s.parse::<u64>().ok()?;
    let total = val.checked_mul(mult)?;
    (total > 0 && total <= 24 * 3600).then_some(total)
}

fn format_timer_label(secs: u64) -> String {
    if secs >= 3600 && secs.is_multiple_of(3600) {
        format!("{}h timer", secs / 3600)
    } else if secs >= 60 && secs.is_multiple_of(60) {
        format!("{}m timer", secs / 60)
    } else {
        format!("{secs}s timer")
    }
}

/// Remembers which result ID the user picked for a given query prefix so future searches rank it first.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SearchHabits {
    counts: HashMap<String, HashMap<String, u32>>,
}

impl SearchHabits {
    pub fn record(&mut self, query: &str, result_id: &str) {
        let q = query.trim().to_lowercase();
        if q.is_empty() || result_id.trim().is_empty() {
            return;
        }
        let inner = self.counts.entry(q).or_default();
        *inner.entry(result_id.to_string()).or_insert(0) += 1;
        if self.counts.len() > 256 {
            if let Some(k) = self.counts.keys().next().cloned() {
                self.counts.remove(&k);
            }
        }
    }

    pub fn score(&self, query: &str, result_id: &str) -> u32 {
        let q = query.trim().to_lowercase();
        self.counts.get(&q).and_then(|m| m.get(result_id)).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_date_math_and_quick_timers() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        match eval_smart_query("today + 30", today) {
            Some(SmartAnswer::DateResult { value, .. }) => assert!(value.starts_with("2026-12-31")),
            other => panic!("unexpected: {other:?}"),
        }
        match eval_smart_query("2026-12-25 - today", today) {
            Some(SmartAnswer::DateResult { value, .. }) => assert_eq!(value, "24 days"),
            other => panic!("unexpected: {other:?}"),
        }
        assert_eq!(
            eval_smart_query("timer 10", today),
            Some(SmartAnswer::StartTimer { seconds: 600, label: "10m timer".into() })
        );
        assert_eq!(
            eval_smart_query("timer 45s", today),
            Some(SmartAnswer::StartTimer { seconds: 45, label: "45s timer".into() })
        );
        assert_eq!(eval_smart_query("hello world", today), None);
    }

    #[test]
    fn search_habits_tracks_frequency_by_query() {
        let mut h = SearchHabits::default();
        h.record("Ch", "chrome");
        h.record("ch", "chrome");
        h.record("ch", "chatgpt");
        assert_eq!(h.score("ch", "chrome"), 2);
        assert_eq!(h.score("CH", "chatgpt"), 1);
        assert_eq!(h.score("ch", "missing"), 0);
    }
}
