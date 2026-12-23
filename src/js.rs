//! JavaScript string semantics the original's output depends on.

/// What `\s` and `String.prototype.trim` treat as whitespace. It differs from
/// `char::is_whitespace` in U+FEFF (included) and U+0085 (not included).
pub fn is_whitespace(c: char) -> bool {
    c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace())
}

/// What `.` doesn't match in a regular expression.
pub fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

pub fn trim(text: &str) -> &str {
    text.trim_matches(is_whitespace)
}

/// `String.prototype.trimEnd`
pub fn trim_end(text: &str) -> &str {
    text.trim_end_matches(is_whitespace)
}

/// `Number.parseInt(text, 10)`, or `None` for NaN and values beyond `i64`.
pub fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim_start_matches(is_whitespace);
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end].parse::<i64>().ok().map(|value| sign * value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_what_javascript_trims() {
        assert_eq!(trim("\u{feff} \t\u{a0}a\u{3000}\n"), "a");
        assert_eq!(trim("\u{85}a\u{85}"), "\u{85}a\u{85}");
    }

    #[test]
    fn parses_a_leading_integer() {
        assert_eq!(parse_int("42"), Some(42));
        assert_eq!(parse_int(" +7px"), Some(7));
        assert_eq!(parse_int("-3"), Some(-3));
        assert_eq!(parse_int("px"), None);
        assert_eq!(parse_int(""), None);
    }
}
