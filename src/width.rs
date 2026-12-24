//! How many columns text takes in a terminal, measured as the original does.

mod table;

use crate::terminal::split_sequence;

/// Takes no column by itself.
const ZERO: u8 = 1;
/// Two columns wide in East Asian text.
const WIDE: u8 = 1 << 1;
/// What the original's emoji pattern matches.
const EMOJI: u8 = 1 << 2;
const EMOJI_PRESENTATION: u8 = 1 << 3;
const PICTOGRAPHIC: u8 = 1 << 4;
const MARK: u8 = 1 << 5;
/// A mark that isn't drawn onto the character before it.
const SEPARATE: u8 = 1 << 6;

const ZERO_WIDTH_JOINER: char = '\u{200d}';
const ENCLOSING_KEYCAP: char = '\u{20e3}';
const ELLIPSIS: &str = "...";

fn flags(c: char) -> u8 {
    let code = c as u32;
    if code < 0x7f {
        return if code < 0x20 { ZERO } else { 0 };
    }
    let index = table::RANGES.partition_point(|(_, end, _)| *end < code);
    match table::RANGES.get(index) {
        Some((start, _, flags)) if *start <= code => *flags,
        _ => 0,
    }
}

fn is_emoji_modifier(c: char) -> bool {
    matches!(c, '\u{1f3fb}'..='\u{1f3ff}')
}

fn is_regional_indicator(c: char) -> bool {
    matches!(c, '\u{1f1e6}'..='\u{1f1ff}')
}

fn is_variation_selector(c: char) -> bool {
    matches!(c, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
}

/// Whether the character is drawn as a part of the one before it.
fn extends(c: char) -> bool {
    flags(c) & MARK != 0 || is_emoji_modifier(c)
}

/// The characters that are drawn as one at the start of text without escape
/// sequences, and the text after them.
pub fn split_cluster(text: &str) -> (&str, &str) {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return ("", "");
    };
    let mut rest = chars.as_str();
    if is_regional_indicator(first) {
        rest = rest.strip_prefix(is_regional_indicator).unwrap_or(rest);
        return text.split_at(text.len() - rest.len());
    }
    while let Some(next) = chars.next() {
        if next == ZERO_WIDTH_JOINER {
            chars.next();
        } else if !extends(next) {
            break;
        }
        rest = chars.as_str();
    }
    text.split_at(text.len() - rest.len())
}

pub fn cluster_width(cluster: &str) -> usize {
    if let [b' '..=b'~'] = cluster.as_bytes() {
        return 1;
    }
    if cluster
        .chars()
        .all(|c| c == ZERO_WIDTH_JOINER || extends(c))
    {
        return 0;
    }
    // Printed as a space
    if cluster.starts_with('\t') {
        return 1;
    }
    let width = graphemes_width(cluster);
    let is_emoji_style = |c| {
        c == ZERO_WIDTH_JOINER
            || c == ENCLOSING_KEYCAP
            || is_variation_selector(c)
            || is_regional_indicator(c)
            || is_emoji_modifier(c)
            || flags(c) & EMOJI_PRESENTATION != 0
    };
    // Terminals draw a pictograph such as ⚠ one column wide, unless asked for
    // the emoji
    if width > 1
        && !cluster.chars().any(is_emoji_style)
        && cluster.chars().any(|c| flags(c) & PICTOGRAPHIC != 0)
    {
        return 1;
    }
    width
}

/// The width of a cluster as the string-width package has it. That splits text
/// by Unicode's rules, which join less than `split_cluster`.
fn graphemes_width(cluster: &str) -> usize {
    let mut width = 0;
    let mut rest = cluster;
    while !rest.is_empty() {
        let (grapheme, after) = split_grapheme(rest);
        width += grapheme_width(grapheme);
        rest = after;
    }
    width
}

/// The first grapheme by Unicode's rules, and the text after it. Of the rules
/// for scripts, only those for Korean are here: the consonants that Indic scripts
/// write as one are split.
pub fn split_grapheme(text: &str) -> (&str, &str) {
    let mut chars = text.char_indices();
    let Some((_, first)) = chars.next() else {
        return ("", "");
    };
    let mut previous = first;
    let mut is_pictograph = flags(first) & PICTOGRAPHIC != 0;
    let mut is_half_flag = is_regional_indicator(first);
    for (index, c) in chars {
        let is_flag = is_half_flag && is_regional_indicator(c);
        let joins = if c == ZERO_WIDTH_JOINER || extends(c) {
            flags(c) & SEPARATE == 0
        } else if is_flag || is_joined_by_width(c) || joins_syllable(previous, c) {
            true
        } else {
            previous == ZERO_WIDTH_JOINER && is_pictograph && flags(c) & PICTOGRAPHIC != 0
        };
        if !joins {
            return text.split_at(index);
        }
        is_half_flag = false;
        if c != ZERO_WIDTH_JOINER && !extends(c) {
            is_pictograph = flags(c) & PICTOGRAPHIC != 0;
        }
        previous = c;
    }
    (text, "")
}

/// Characters that belong to the one before them without being marks: the zero
/// width non-joiner, the voiced marks of half-width kana, and the vowel am of Thai
/// and Lao.
fn is_joined_by_width(c: char) -> bool {
    matches!(
        c,
        '\u{200c}' | '\u{e33}' | '\u{eb3}' | '\u{ff9e}' | '\u{ff9f}'
    )
}

/// Whether both are parts of one Korean syllable.
fn joins_syllable(previous: char, c: char) -> bool {
    let is_lead = |c| matches!(c, '\u{1100}'..='\u{115f}' | '\u{a960}'..='\u{a97c}');
    let is_vowel = |c| matches!(c, '\u{1160}'..='\u{11a7}' | '\u{d7b0}'..='\u{d7c6}');
    let is_tail = |c| matches!(c, '\u{11a8}'..='\u{11ff}' | '\u{d7cb}'..='\u{d7fb}');
    let is_syllable = |c| matches!(c, '\u{ac00}'..='\u{d7a3}');
    let is_open = |c| is_syllable(c) && (c as u32 - 0xac00).is_multiple_of(28);
    (is_lead(previous) && (is_lead(c) || is_vowel(c) || is_syllable(c)))
        || ((is_vowel(previous) || is_open(previous)) && (is_vowel(c) || is_tail(c)))
        || ((is_tail(previous) || is_syllable(previous)) && is_tail(c))
}

fn grapheme_width(grapheme: &str) -> usize {
    let mut chars = grapheme.chars();
    let Some(first) = chars.next() else {
        return 0;
    };
    let first_flags = flags(first);
    if first_flags & ZERO != 0 {
        0
    } else if first_flags & WIDE != 0
        || grapheme.chars().any(|c| flags(c) & EMOJI != 0)
        || is_keycap(first, chars.as_str())
        || is_flag(first, chars.next())
    {
        2
    } else {
        1
    }
}

fn is_keycap(first: char, rest: &str) -> bool {
    matches!(first, '0'..='9' | '#' | '*')
        && rest
            .strip_prefix('\u{fe0f}')
            .unwrap_or(rest)
            .starts_with(ENCLOSING_KEYCAP)
}

fn is_flag(first: char, second: Option<char>) -> bool {
    let letter = |c: char| {
        let offset = (c as u32).checked_sub(0x1f1e6)?;
        (offset < 26).then(|| b'A' + offset as u8)
    };
    let (Some(first), Some(second)) = (letter(first), second.and_then(letter)) else {
        return false;
    };
    table::FLAGS
        .split(' ')
        .any(|flag| flag.as_bytes() == [first, second])
}

/// The text without escape sequences, as the original finds them.
pub fn visible_text(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some((_, after)) = split_sequence(rest) {
            rest = after;
        } else {
            result.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    result
}

/// How the hyperlink that a sequence opens is terminated, or `Some(None)` when it
/// closes one.
fn link_terminator(sequence: &str) -> Option<Option<&'static str>> {
    let body = (sequence.strip_prefix("\x1b]")).or_else(|| sequence.strip_prefix('\u{9d}'))?;
    let (_, url) = body.strip_prefix("8;")?.split_once(';')?;
    let (terminator, close) = [("\x07", "\x07"), ("\x1b\\", "\x1b\\"), ("\u{9c}", "\x1b\\")]
        .into_iter()
        .find(|(terminator, _)| url.ends_with(terminator))?;
    Some((url != terminator).then_some(close))
}

/// The columns that text takes. Color codes and hyperlinks take none.
pub fn of(text: &str) -> usize {
    if text.bytes().all(|b| matches!(b, b' '..=b'~')) {
        return text.len();
    }
    let visible = visible_text(text);
    let mut rest = visible.as_str();
    let mut width = 0;
    while !rest.is_empty() {
        let (cluster, after) = split_cluster(rest);
        width += cluster_width(cluster);
        rest = after;
    }
    width
}

/// Joins parts by gaps that together fill a number of columns.
pub fn spread(parts: &[String], columns: usize) -> String {
    let gaps = parts.len().saturating_sub(1);
    if gaps == 0 {
        return parts.concat();
    }
    let taken: usize = parts.iter().map(|part| of(part)).sum();
    let free = columns.saturating_sub(taken);
    let mut result = parts[0].clone();
    for (gap, part) in parts[1..].iter().enumerate() {
        let size = free / gaps + usize::from(gap < free % gaps);
        result.push_str(&" ".repeat(size));
        result.push_str(part);
    }
    result
}

/// The text cut to a number of columns, dots included. A hyperlink that the cut
/// leaves open is closed, colors aren't.
pub fn truncate(text: &str, columns: usize) -> String {
    if of(text) <= columns {
        return text.to_owned();
    }
    if columns <= ELLIPSIS.len() {
        return ".".repeat(columns);
    }
    cut(text, columns - ELLIPSIS.len()) + ELLIPSIS
}

/// The same without dots.
pub fn cut(text: &str, columns: usize) -> String {
    // Clusters are found in the visible text, as a code can stand inside one
    let visible = visible_text(text);
    let mut clusters = visible.as_str();
    let mut columns_left = columns;
    let mut cluster_bytes_left = 0;
    let mut open_link = None;
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some((sequence, after)) = split_sequence(rest) {
            if let Some(link) = link_terminator(sequence) {
                open_link = link;
            }
            result.push_str(sequence);
            rest = after;
            continue;
        }
        if cluster_bytes_left == 0 {
            let (cluster, after) = split_cluster(clusters);
            let Some(left) = columns_left.checked_sub(cluster_width(cluster)) else {
                break;
            };
            columns_left = left;
            cluster_bytes_left = cluster.len();
            clusters = after;
        }
        result.push(c);
        cluster_bytes_left -= c.len_utf8();
        rest = &rest[c.len_utf8()..];
    }
    if let Some(terminator) = open_link {
        result.push_str("\x1b]8;;");
        result.push_str(terminator);
    }
    result
}

/// Ported from src/utils/__tests__/ansi-width.test.ts and the width tests in
/// renderer-ansi.test.ts.
#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: &str = "\x1b]8;;https://example.com/docs\x1b\\";
    const CLOSE: &str = "\x1b]8;;\x1b\\";

    #[test]
    fn measures_text() {
        let tildes = " ~".repeat(200);
        for (text, width) in [
            ("", 0),
            ("hello world", 11),
            (tildes.as_str(), 400),
            // Characters drawn as one
            ("e\u{301}", 1),
            ("cafe\u{301} ok", 7),
            ("a\u{200d}", 1),
            ("#\u{fe0f}\u{20e3}", 2),
            ("1\u{20e3}", 2),
            ("a\u{1f3fb}", 2),
            ("e\x1b[31m\u{301}", 1),
            ("\u{1f469}\u{200d}\u{1f4bb}", 2),
            ("a\u{200d}b", 2),
            ("\u{1f1fa}\u{1f1f8}", 2),
            ("\u{1f1e6}\u{1f1e6}", 1),
            ("\u{1f1fa}", 1),
            ("\u{1000}\u{102b}", 2),
            // Control characters
            ("a\tb", 3),
            ("\t\t", 2),
            ("a\x7fb", 2),
            ("a\nb", 2),
            // Wide characters, icons and pictographs
            ("\u{e0b0}x", 2),
            ("中a", 3),
            ("\u{e0a0} main", 6),
            ("❤\u{fe0f}", 2),
            ("⚠ 2", 3),
            ("⚠\u{fe0f} 2", 4),
            ("😀 2", 4),
            ("⚠ 中 ⚠\u{fe0f} 🇺🇸", 10),
            // Hyperlinks
            ("A \x1b]8;;https://x\x1b\\click\x1b]8;;\x1b\\ B", 9),
            ("\x1b]8;;https://x\x07link\x1b]8;;\x07 tail", 9),
        ] {
            assert_eq!(of(text), width, "{text:?}");
        }
    }

    #[test]
    fn cuts_text_that_is_too_wide() {
        for (text, columns, expected) in [
            ("abcdef", 6, "abcdef"),
            ("abcdef", 5, "ab..."),
            ("abcdef", 3, "..."),
            ("abcdef", 2, ".."),
            ("abcdef", 0, ""),
            ("中中中", 5, "中..."),
            ("中中中中", 6, "中..."),
            ("\x1b[31mabcdef\x1b[39m", 5, "\x1b[31mab..."),
        ] {
            assert_eq!(truncate(text, columns), expected, "{text:?} to {columns}");
        }
    }

    #[test]
    fn closes_a_hyperlink_it_cuts() {
        assert_eq!(
            truncate(&format!("{OPEN}very-long-link-text{CLOSE}"), 10),
            format!("{OPEN}very-lo{CLOSE}...")
        );
        assert_eq!(
            truncate("\x1b]8;id=a;https://x\x07bel-link-text\x1b]8;id=a;\x07", 8),
            "\x1b]8;id=a;https://x\x07bel-l\x1b]8;;\x07..."
        );
        let closed = format!("{OPEN}a{CLOSE}bcdefgh");
        assert_eq!(truncate(&closed, 6), format!("{OPEN}a{CLOSE}bc..."));
    }

    #[test]
    fn never_exceeds_the_columns_when_a_code_splits_a_cluster() {
        let text = "\u{2764}\x1b[31m\u{fe0f}\x1b[39m".repeat(6);
        assert_eq!(of(&text), 12);
        for columns in 1..12 {
            assert!(of(&truncate(&text, columns)) <= columns, "{columns}");
        }
        assert_eq!(
            visible_text(&truncate(&text, 9)),
            "\u{2764}\u{fe0f}".repeat(3) + "..."
        );
    }
}
