//! Searches a list like the original does.

/// What a search looks at.
pub struct Record<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    pub description: &'a str,
    /// All of it, with further words.
    pub everything: String,
}

/// The values that match, the best match first. Those that match equally well stay
/// in order. All of them for no text.
pub fn search<'a, T: Copy>(
    values: impl IntoIterator<Item = T>,
    query: &str,
    record: impl Fn(T) -> Record<'a>,
) -> Vec<T> {
    let query = normalized(query);
    let values = values.into_iter();
    let mut found: Vec<_> = values
        .filter_map(|value| Some((score(&record(value), &query)?, value)))
        .collect();
    found.sort_by_key(|(score, _)| *score);
    found.into_iter().map(|(_, value)| value).collect()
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
fn score(record: &Record, query: &str) -> Option<i64> {
    const TIER: i64 = 1000;
    if query.is_empty() {
        return Some(0);
    }
    let name = record.name.to_lowercase();
    let kind = record.kind.to_lowercase();
    let description = record.description.to_lowercase();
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
            let everything = record.everything.to_lowercase();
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
