//! What there is to put on a line, and how to search it.

use std::sync::LazyLock;

use serde::Deserialize;

use crate::fuzzy::{self, Record};

/// Those recorded from the original by scripts/record_catalog.ts, in its order, and
/// then those that only this port has.
static ENTRIES: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    let parse = |json| serde_json::from_str::<Vec<_>>(json).expect("a valid catalog");
    let mut entries = parse(include_str!("catalog.json"));
    entries.extend(parse(include_str!("own-catalog.json")));
    entries
});

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub category: String,
    pub description: String,
    /// The place among the entries that match a search equally well.
    rank: usize,
    pub supports_raw_value: bool,
    pub supports_number_format: bool,
    /// What is before its value by default.
    pub label: Option<String>,
    /// The symbols that can be changed.
    pub glyphs: Vec<Glyph>,
    pub hideable: Vec<Hideable>,
}

#[derive(Debug, Deserialize)]
pub struct Glyph {
    pub id: String,
    pub label: String,
    pub default: String,
}

/// A state in which the widget can be hidden.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hideable {
    pub key: String,
    pub label: String,
    /// Whether it is hidden in it when the item doesn't say.
    #[serde(default)]
    pub default_enabled: bool,
}

pub fn entries() -> &'static [Entry] {
    &ENTRIES
}

pub fn get(kind: &str) -> Option<&'static Entry> {
    entries().iter().find(|entry| entry.kind == kind)
}

/// The entries that match, the best match first. All of them for no text.
pub fn search(entries: &[&'static Entry], query: &str) -> Vec<&'static Entry> {
    let mut entries = entries.to_vec();
    entries.sort_by_key(|entry| entry.rank);
    fuzzy::search(entries, query, |entry| Record {
        name: &entry.name,
        kind: &entry.kind,
        description: &entry.description,
        everything: format!("{} {} {}", entry.name, entry.description, entry.kind),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Search {
        query: String,
        found: Vec<usize>,
        marked: Vec<String>,
    }

    #[test]
    fn finds_what_the_original_does() {
        let searches = include_str!("../../../tests/fixtures/searches.json");
        let searches: Vec<Search> = serde_json::from_str(searches).unwrap();
        assert!(searches.len() > 1000);
        // The original's come first
        let all: Vec<_> = entries()[..105].iter().collect();
        for Search {
            query,
            found,
            marked,
        } in searches
        {
            let expected: Vec<_> = found.iter().map(|index| &all[*index].kind).collect();
            let found = search(&all, &query);
            let kinds: Vec<_> = found.iter().map(|entry| &entry.kind).collect();
            assert_eq!(kinds, expected, "{query:?}");
            let names = found.iter().take(marked.len()).map(|entry| {
                let parts = fuzzy::marked(&entry.name, &query).into_iter();
                parts
                    .map(|(text, matches)| match matches {
                        true => format!("[{text}]"),
                        false => text.to_owned(),
                    })
                    .collect::<String>()
            });
            assert_eq!(names.collect::<Vec<_>>(), marked, "{query:?}");
        }
    }

    #[test]
    fn has_every_widget() {
        let mut layout = Vec::new();
        for entry in entries() {
            if ccstatusline_rust::widgets::get(&entry.kind).is_none() {
                layout.push(entry.kind.as_str());
            }
        }
        assert_eq!(layout, ["separator", "flex-separator"]);
        assert_eq!(entries().len(), 106);
    }
}
