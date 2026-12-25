//! What there is to put on a line, and how to search it.

use std::sync::LazyLock;

use serde::Deserialize;

/// Recorded from the original by scripts/record_catalog.ts, in its order.
static ENTRIES: LazyLock<Vec<Entry>> =
    LazyLock::new(|| serde_json::from_str(include_str!("catalog.json")).expect("a valid catalog"));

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
    /// Whether there is a label before its value by default.
    pub has_label: bool,
    pub hideable: Vec<Hideable>,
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
    let query = normalized(query);
    let mut found: Vec<_> = (entries.iter())
        .filter_map(|entry| Some((score(entry, &query)?, entry.rank, *entry)))
        .collect();
    found.sort_by_key(|(score, rank, _)| (*score, *rank));
    found.into_iter().map(|(_, _, entry)| entry).collect()
}

/// The parts of a name, and whether they match the search.
pub fn marked<'a>(name: &'a str, query: &str) -> Vec<(&'a str, bool)> {
    let query = normalized(query);
    let text = name.to_ascii_lowercase();
    let substring = || {
        let start = text.find(&query)?;
        Some((start..start + query.len()).collect())
    };
    let positions = match query.as_str() {
        "" => None,
        query => initials(&text, query)
            .or_else(substring)
            .or_else(|| subsequence(text.char_indices(), query)),
    };
    let positions = positions.unwrap_or_default();
    let mut parts = Vec::new();
    let mut start = 0;
    for (index, _) in name.char_indices().skip(1) {
        if positions.contains(&index) != positions.contains(&start) {
            parts.push((&name[start..index], positions.contains(&start)));
            start = index;
        }
    }
    parts.push((&name[start..], positions.contains(&start)));
    parts
}

fn normalized(query: &str) -> String {
    query.trim().to_lowercase()
}

/// Lower is better. `None` when it doesn't match.
fn score(entry: &Entry, query: &str) -> Option<i64> {
    const TIER: i64 = 1000;
    if query.is_empty() {
        return Some(0);
    }
    let name = entry.name.to_lowercase();
    let kind = entry.kind.to_lowercase();
    let description = entry.description.to_lowercase();
    // The original adds up the distances from the first initial to the last and
    // to the first, which is the place of the last
    let initials_score = initials(&name, query).map(|positions| {
        let last = positions.last().copied().unwrap_or_default();
        let initials = name
            .char_indices()
            .filter(|(at, _)| is_word_start(&name, *at));
        initials.take_while(|(at, _)| *at < last).count() as i64
    });
    let (tier, score) = match initials_score {
        Some(score) if name.starts_with(query) => (0, score),
        None if name.starts_with(query) => (1, 0),
        Some(score) => (2, score),
        None if name.contains(query) => (3, 0),
        None if kind.contains(query) => (4, 0),
        None => {
            let everything = format!("{name} {description} {kind}");
            if let Some(score) = spread(&name, query) {
                (5, score)
            } else if description.contains(query) {
                (6, 0)
            } else if everything.contains(query) {
                (7, 0)
            } else if let Some(score) = spread(&kind, query) {
                (8, score)
            } else {
                (9, spread(&everything, query)?)
            }
        }
    };
    Some(tier * TIER + score)
}

fn is_word_start(text: &str, position: usize) -> bool {
    position == 0 || text[..position].ends_with([' ', '-', '_', '/'])
}

/// The positions of the query's characters, when they are in the text in order.
fn subsequence(mut text: impl Iterator<Item = (usize, char)>, query: &str) -> Option<Vec<usize>> {
    (query.chars())
        .map(|wanted| Some(text.find(|(_, c)| *c == wanted)?.0))
        .collect()
}

/// The same among the first characters of the words.
fn initials(text: &str, query: &str) -> Option<Vec<usize>> {
    let initials = text.char_indices();
    subsequence(initials.filter(|(at, _)| is_word_start(text, *at)), query)
}

/// How far apart the query's characters are in the text. Those that follow each
/// other or start a word count for less.
fn spread(text: &str, query: &str) -> Option<i64> {
    let characters: Vec<_> = text.char_indices().collect();
    let positions = subsequence(characters.iter().map(|(_, c)| *c).enumerate(), query)?;
    let last = *positions.last()? as i64;
    let pairs = positions.windows(2);
    let consecutive = pairs.filter(|pair| pair[1] == pair[0] + 1).count() as i64;
    let starts = positions
        .iter()
        .filter(|at| is_word_start(text, characters[**at].0));
    let starts = starts.count();
    let all_start = if starts == positions.len() { 40 } else { 0 };
    Some(last - consecutive * 5 - starts as i64 * 20 - all_start)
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
        let all: Vec<_> = entries().iter().collect();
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
                let parts = super::marked(&entry.name, &query).into_iter();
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
        assert_eq!(entries().len(), 105);
    }
}
