//! What may reach the terminal.
//!
//! Text in the status line comes from places the user doesn't control: the
//! session's directory, git branch names, the model's name. Printed raw, a
//! terminal reads control sequences in it, such as a clipboard write or a
//! cleared screen. Only colors and hyperlinks are ours to print.

use std::borrow::Cow;

use crate::js;

const ESC: char = '\x1b';
const BEL: char = '\x07';
/// The 8-bit form of the string terminator `ESC \`.
const C1_ST: char = '\u{9c}';

/// C0 controls other than newline, DEL, and the 8-bit C1 controls.
fn is_control(c: char) -> bool {
    c != '\n' && c.is_control()
}

/// The character that follows ESC in the 7-bit form of a C1 control that starts
/// a sequence.
fn c1_introducer(c: char) -> Option<char> {
    match c {
        '\u{90}' => Some('P'),
        '\u{98}' => Some('X'),
        '\u{9b}' => Some('['),
        '\u{9d}' => Some(']'),
        '\u{9e}' => Some('^'),
        '\u{9f}' => Some('_'),
        _ => None,
    }
}

/// Splits a sequence's introducer (`ESC [` or its 8-bit form) off the text.
fn split_introducer(text: &str) -> Option<(char, &str)> {
    let mut chars = text.chars();
    let first = chars.next()?;
    let introducer = if first == ESC {
        chars.next()?
    } else {
        c1_introducer(first)?
    };
    Some((introducer, chars.as_str()))
}

fn split_while(text: &str, matches: impl Fn(char) -> bool) -> (&str, &str) {
    text.split_at(text.find(|c| !matches(c)).unwrap_or(text.len()))
}

/// A color code or a hyperlink at the start of the text, in its 7-bit form, and
/// the text after it.
pub fn split_allowed_sequence(text: &str) -> Option<(String, &str)> {
    let (introducer, body) = split_introducer(text)?;
    match introducer {
        '[' => {
            let (parameters, rest) =
                split_while(body, |c| c.is_ascii_digit() || matches!(c, ';' | ':'));
            let rest = rest.strip_prefix('m')?;
            Some((format!("\x1b[{parameters}m"), rest))
        }
        ']' => {
            let (parameters, rest) = split_while(body.strip_prefix("8;")?, |c| {
                c.is_ascii_alphanumeric() || matches!(c, '=' | ':' | '_' | '.' | '-')
            });
            // No control characters or spaces, so the URL can't end the
            // sequence early or start another
            let (url, rest) = split_while(rest.strip_prefix(';')?, |c| c != ' ' && !c.is_control());
            let (terminator, rest) = if let Some(rest) = rest.strip_prefix(BEL) {
                ("\x07", rest)
            } else {
                let rest = rest
                    .strip_prefix("\x1b\\")
                    .or_else(|| rest.strip_prefix(C1_ST))?;
                ("\x1b\\", rest)
            };
            Some((format!("\x1b]8;{parameters};{url}{terminator}"), rest))
        }
        _ => None,
    }
}

/// The text after the escape sequence it starts with.
fn skip_sequence(text: &str) -> &str {
    let is_intermediate = |c| matches!(c, ' '..='/');
    let Some((introducer, body)) = split_introducer(text) else {
        return "";
    };
    match introducer {
        '[' => {
            let (_, rest) = split_while(body, |c| matches!(c, ' '..='?'));
            rest.strip_prefix(|c| matches!(c, '@'..='~'))
                .unwrap_or(rest)
        }
        // Strings that the terminal swallows up to their terminator
        ']' | 'P' | 'X' | '^' | '_' => {
            let (_, rest) = split_while(body, |c| !matches!(c, BEL | C1_ST | ESC));
            rest.strip_prefix([BEL, C1_ST])
                .or_else(|| rest.strip_prefix("\x1b\\"))
                // Any other ESC starts a new sequence
                .unwrap_or(rest)
        }
        c if is_intermediate(c) => {
            let (_, rest) = split_while(body, is_intermediate);
            rest.strip_prefix(|c| matches!(c, '0'..='~'))
                .unwrap_or(rest)
        }
        _ => body,
    }
}

/// The escape sequence at the start of the text and the text after it, as the
/// original finds them to measure text. Of the 8-bit forms it knows two.
pub fn split_sequence(text: &str) -> Option<(&str, &str)> {
    let (introducer, body) = match text.chars().next()? {
        ESC | '\u{9b}' | '\u{9d}' => split_introducer(text).unwrap_or((ESC, "")),
        _ => return None,
    };
    let after = |found: Option<usize>| match found {
        Some(at) => {
            let mut rest = body[at..].chars();
            rest.next();
            rest.as_str()
        }
        None => "",
    };
    let rest = match introducer {
        '[' => after(body.find(|c| matches!(c, '@'..='~'))),
        ']' => {
            let end = body
                .char_indices()
                .find(|&(at, c)| matches!(c, BEL | C1_ST) || body[at..].starts_with("\x1b\\"));
            let rest = after(end.map(|(at, _)| at));
            match end {
                Some((_, ESC)) => &rest[1..],
                _ => rest,
            }
        }
        _ => skip_sequence(text),
    };
    Some(text.split_at(text.len() - rest.len()))
}

/// A color code or hyperlink in a text, or a character.
pub enum Part {
    Sequence(String),
    Character(char),
}

pub fn characters(text: &str) -> impl Iterator<Item = Part> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if let Some((sequence, after)) = split_allowed_sequence(rest) {
            rest = after;
            return Some(Part::Sequence(sequence));
        }
        let c = rest.chars().next()?;
        rest = &rest[c.len_utf8()..];
        Some(Part::Character(c))
    })
}

/// Whether the text has a color code.
pub fn has_colors(text: &str) -> bool {
    text.match_indices([ESC, '\u{9b}']).any(|(at, _)| {
        split_allowed_sequence(&text[at..])
            .is_some_and(|(sequence, _)| sequence.starts_with("\x1b["))
    })
}

/// The text without any escape sequences.
pub fn strip_sequences(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == ESC || c1_introducer(c).is_some() {
            rest = skip_sequence(rest);
        } else {
            result.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    result
}

/// Sanitized text without its color codes.
pub fn strip_colors(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for part in characters(text) {
        match part {
            Part::Sequence(sequence) if sequence.starts_with("\x1b[") => {}
            Part::Sequence(sequence) => result.push_str(&sequence),
            Part::Character(c) => result.push(c),
        }
    }
    result
}

/// The text without control characters and escape sequences other than color
/// codes and safe hyperlinks. A tab becomes a space.
pub fn sanitize(text: &str) -> Cow<'_, str> {
    if !text.contains(is_control) {
        return Cow::Borrowed(text);
    }
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == ESC || c1_introducer(c).is_some() {
            if let Some((sequence, after)) = split_allowed_sequence(rest) {
                result.push_str(&sequence);
                rest = after;
            } else {
                // The original skips one UTF-16 unit after ESC, which leaves
                // half of a character outside the BMP
                if rest
                    .strip_prefix(ESC)
                    .is_some_and(|rest| rest.starts_with(|c: char| c.len_utf16() == 2))
                {
                    result.push(char::REPLACEMENT_CHARACTER);
                }
                rest = skip_sequence(rest);
            }
            continue;
        }
        if c == '\t' {
            result.push(' ');
        } else if !is_control(c) {
            result.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    Cow::Owned(result)
}

/// Whether sanitized text has anything to see besides codes and whitespace.
pub fn has_visible_text(text: &str) -> bool {
    characters(text).any(|part| matches!(part, Part::Character(c) if !js::is_whitespace(c)))
}

/// Private Use Area characters, which Nerd Font icons use. The Powerline
/// separators (U+E0B0 to U+E0D7) are left out: they're drawn one cell wide.
fn is_icon(c: char) -> bool {
    matches!(
        c,
        '\u{e000}'..='\u{e0af}'
            | '\u{e0d8}'..='\u{f8ff}'
            | '\u{f0000}'..='\u{ffffd}'
            | '\u{100000}'..='\u{10fffd}'
    )
}

/// Swaps spaces in sanitized text for characters that editors such as VS Code
/// don't trim. Terminals draw an icon two cells wide only when a space or an EN
/// SPACE follows, so the first space after one becomes an EN SPACE.
pub fn replace_spaces(text: &str) -> String {
    let mut result = String::with_capacity(text.len() * 2);
    let mut follows_icon = false;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == ESC
            && let Some((sequence, after)) = split_allowed_sequence(rest)
        {
            result.push_str(&sequence);
            rest = after;
            continue;
        }
        result.push(match c {
            ' ' if follows_icon => '\u{2002}',
            ' ' => '\u{a0}',
            other => other,
        });
        follows_icon = is_icon(c);
        rest = &rest[c.len_utf8()..];
    }
    result
}

/// Ported from src/utils/__tests__/terminal-sanitize.test.ts and the
/// replaceSpacesForOutput tests in ansi-width.test.ts.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_plain_text_unicode_and_newlines_alone() {
        let text = "main ✓ 日本語 👩‍💻 \u{e0a0} next\nline";
        assert_eq!(sanitize(text), text);
    }

    #[test]
    fn prints_a_tab_as_one_space() {
        assert_eq!(sanitize("0\t3"), "0 3");
        assert_eq!(
            sanitize("\x1b[32m1.2G\t.\x1b[39m\t"),
            "\x1b[32m1.2G .\x1b[39m "
        );
    }

    #[test]
    fn keeps_color_codes_and_safe_hyperlinks() {
        for text in [
            "\x1b[0mtext\x1b[39m",
            "\x1b[38;5;208mtext\x1b[39m",
            "\x1b[38:2::255:128:0mtext\x1b[39m",
            "\x1b[1;2mtext\x1b[39m",
            "\x1b]8;;https://github.com/o/r\x1b\\text\x1b]8;;\x1b\\",
            "\x1b]8;;https://github.com/o/r\x07text\x1b]8;;\x07",
            "\x1b]8;;https://example.com/café/日本\x1b\\text\x1b]8;;\x1b\\",
        ] {
            assert_eq!(sanitize(text), text, "{text:?}");
        }
    }

    #[test]
    fn drops_a_charset_escape_whole_keeping_the_colors_around_it() {
        assert_eq!(
            sanitize("\x1b[31mred\x1b(B\x1b[m plain"),
            "\x1b[31mred\x1b[m plain"
        );
    }

    #[test]
    fn drops_other_sequences_entirely() {
        for sequence in [
            "\x1b]52;c;ZWNobyBwd25lZA==\x07",
            "\x1b]0;hacked\x1b\\",
            "\x1b]2;hacked\x07",
            "\x1b]8;id=a b;https://x\x1b\\",
            "\x1b[2J",
            "\x1b[10;20H",
            "\x1b[K",
            "\x1bPq#0;2;0;0;0\x1b\\",
            "\x1b_payload\x1b\\",
            "\x1b^payload\x1b\\",
            "\x1bXpayload\x1b\\",
            "\x1bc",
            "\x1b(B",
            "\x1b$(C",
            "\x1b#8",
            "\u{9b}2J",
            "\u{9b}10;20H",
            "\u{9b}b",
            "\u{9d}52;c;ZWNobyBwd25lZA==\x07",
            "\u{9d}0;hacked\u{9c}",
            "\u{9d}8;;https://x/a b\u{9c}",
            "\u{90}q#0;2;0;0;0\u{9c}",
            "\u{9f}payload\x1b\\",
            "\u{9e}payload\u{9c}",
            "\u{98}payload\u{9c}",
        ] {
            assert_eq!(sanitize(&format!("a{sequence}b")), "ab", "{sequence:?}");
        }
    }

    #[test]
    fn drops_unfinished_sequences() {
        assert_eq!(sanitize("a\x1b"), "a");
        assert_eq!(sanitize("a\x1b]52;c;AAAA\x1b[1mb"), "a\x1b[1mb");
        assert_eq!(sanitize("a\x1b]0;title"), "a");
        assert_eq!(sanitize("a\x1b[3"), "a");
        assert_eq!(sanitize("a\x1b🚀b"), "a\u{fffd}b");
    }

    #[test]
    fn drops_control_characters() {
        for control in [
            '\x07', '\x08', '\r', '\x0e', '\x0c', '\x7f', '\u{9c}', '\u{85}',
        ] {
            assert_eq!(sanitize(&format!("a{control}b")), "ab", "{control:?}");
        }
    }

    #[test]
    fn writes_eight_bit_sequences_in_their_seven_bit_form() {
        assert_eq!(
            sanitize("\u{9b}38;5;208mred\u{9b}39m"),
            "\x1b[38;5;208mred\x1b[39m"
        );
        assert_eq!(
            sanitize("\u{9d}8;;https://github.com/o/r\u{9c}text\u{9d}8;;\x07"),
            "\x1b]8;;https://github.com/o/r\x1b\\text\x1b]8;;\x07"
        );
    }

    #[test]
    fn sees_text_past_codes_and_spaces() {
        assert!(has_visible_text("\x1b[0m \x1b[39mx"));
        assert!(!has_visible_text(
            "\x1b[0m \x1b[39m\u{a0}\x1b]8;;https://x\x07\x1b]8;;\x07"
        ));
    }

    #[test]
    fn replaces_ordinary_spaces_with_no_break_spaces() {
        assert_eq!(replace_spaces("a b  c"), "a\u{a0}b\u{a0}\u{a0}c");
    }

    #[test]
    fn replaces_the_space_after_an_icon_with_an_en_space() {
        for (text, expected) in [
            ("\u{f167} Opus", "\u{f167}\u{2002}Opus"),
            ("\u{f167a} Opus", "\u{f167a}\u{2002}Opus"),
            ("\u{10fffd} x", "\u{10fffd}\u{2002}x"),
            (
                "\x1b[36m\u{f167}\x1b[39m\x1b[0m x",
                "\x1b[36m\u{f167}\x1b[39m\x1b[0m\u{2002}x",
            ),
            ("\u{f167}\x1b]8;;\x07 x", "\u{f167}\x1b]8;;\x07\u{2002}x"),
            ("\x1b[36mA\x1b[39m x", "\x1b[36mA\x1b[39m\u{a0}x"),
            ("\u{e0b0} x", "\u{e0b0}\u{a0}x"),
            ("\u{e0c0} x", "\u{e0c0}\u{a0}x"),
            ("\u{f167}  a b", "\u{f167}\u{2002}\u{a0}a\u{a0}b"),
        ] {
            assert_eq!(replace_spaces(text), expected, "{text:?}");
        }
    }
}
