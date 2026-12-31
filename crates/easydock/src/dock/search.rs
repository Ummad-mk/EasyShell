//! The dock's search: builds the ranked result list from local apps, Windows settings, bookmarks, and web search (`quick_search`).

use crate::quick_search::{Item, Section, Target, merge};
use crate::t;

/// A row of the result list.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Item(Item),
}

impl Entry {
    /// What a row is known by, to keep the selection on it when the rows change.
    pub fn key(&self) -> String {
        match self {
            Entry::Item(i) => i.target.key(),
        }
    }
}

/// The rows for the answers so far to the typed `query`: best match first if picks know one, then apps, settings, bookmarks, web.
pub fn entries(query: &str, local: &[Item]) -> Vec<Entry> {
    let mut local = local.to_vec();
    // a sum, a unit conversion or a colour code is answered above everything else (Enter copies the answer)
    if let Some(result) = crate::calc::answer(query) {
        let detail = t!("Kopyalamak için Enter").to_string();
        local.push(Item { target: Target::Calc { result: result.clone() }, title: result, detail, section: Section::Calc, score: 0 });
    }
    // Inline date arithmetic ("today + 90", "2026-12-31 - today") and quick timer commands ("timer 10").
    let today = chrono::Local::now().date_naive();
    if let Some(ans) = rf_core::search_smart::eval_smart_query(query, today) {
        match ans {
            rf_core::search_smart::SmartAnswer::DateResult { title, value } => {
                local.push(Item {
                    target: Target::Calc { result: value.clone() },
                    title: value,
                    detail: format!("{title} · {}", t!("Kopyalamak için Enter")),
                    section: Section::Calc,
                    score: 0,
                });
            }
            rf_core::search_smart::SmartAnswer::StartTimer { seconds, label } => {
                local.push(Item {
                    target: Target::Calc { result: format!("{label} ({seconds}s)") },
                    title: label,
                    detail: "EasyIsland timer · Enter copies label".to_string(),
                    section: Section::Calc,
                    score: 0,
                });
            }
        }
    }
    merge(query, local, Vec::new()).into_iter().map(Entry::Item).collect()
}

/// Where the selection is: on the first row until the user moves it, then on the row they chose.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Selection {
    #[default]
    First,
    /// A row, by its [`Entry::key`].
    Row(String),
}

impl Selection {
    /// The index of the selected row in `rows`.
    pub fn index(&self, rows: &[Entry]) -> usize {
        match self {
            Selection::First => 0,
            Selection::Row(k) => rows.iter().position(|e| e.key() == *k).unwrap_or(0),
        }
    }

    /// The selection after the user moved to index `ix` of `rows`.
    pub fn at(rows: &[Entry], ix: usize) -> Selection {
        rows.get(ix).map_or(Selection::First, |e| Selection::Row(e.key()))
    }
}

/// Whether the query is non-empty.
pub fn has_query(query: &str) -> bool {
    !query.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quick_search::{Section, Target};

    fn item(section: Section, target: Target, title: &str) -> Item {
        Item { target, title: title.into(), detail: String::new(), section, score: 0 }
    }

    fn app(name: &str) -> Item {
        item(Section::Apps, Target::App { id: format!("id-{name}"), name: name.into() }, name)
    }

    fn web(q: &str) -> Item {
        item(Section::Web, Target::Web { query: q.into() }, q)
    }

    fn mark(url: &str) -> Item {
        item(Section::Bookmarks, Target::Url { url: url.into() }, url)
    }

    fn titles(rows: &[Entry]) -> Vec<String> {
        rows.iter().map(|Entry::Item(i)| i.title.clone()).collect()
    }

    #[test]
    fn local_rows_stay_in_section_order() {
        let local = vec![app("Notepad"), mark("https://a.example/"), web("not")];
        assert_eq!(titles(&entries("", &local)), ["Notepad", "https://a.example/", "not"]);
    }

    #[test]
    fn selection_tracks_chosen_row_or_falls_back_to_first() {
        let rows = entries("", &[app("A"), mark("https://b/"), web("q")]);
        let chosen = Selection::at(&rows, 2);
        assert_eq!(titles(&rows)[chosen.index(&rows)], "q");
        let gone = entries("", &[app("Z")]);
        assert_eq!(chosen.index(&gone), 0);
        assert_eq!(Selection::at(&[], 3), Selection::First);
    }

    #[test]
    fn blank_query_has_no_query() {
        assert!(!has_query(""));
        assert!(!has_query("   "));
        assert!(has_query(" a"));
    }

    #[test]
    fn a_sum_is_answered_first() {
        let first = entries("2+2*3", &[]).into_iter().next().map(|e| match e {
            Entry::Item(i) => (i.title, i.section),
        });
        assert_eq!(first, Some(("8".to_string(), Section::Calc)));
        assert!(entries("notepad", &[]).is_empty());
    }
}
