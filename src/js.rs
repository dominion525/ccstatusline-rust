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

/// `Number(text)`, or `None` for NaN and blank text.
pub fn parse_number(text: &str) -> Option<f64> {
    let text = trim(text);
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(digits) = text
            .get(..2)
            .filter(|start| start.eq_ignore_ascii_case(prefix))
            .map(|_| &text[2..])
        {
            return (!digits.is_empty())
                .then(|| {
                    digits.chars().try_fold(0.0, |value, digit| {
                        Some(value * f64::from(radix) + f64::from(digit.to_digit(radix)?))
                    })
                })
                .flatten();
        }
    }
    // Rust also reads names such as "inf", which JavaScript doesn't
    match text.trim_start_matches(['+', '-']) {
        "Infinity" => text.parse().ok(),
        rest if rest.starts_with(|c: char| c.is_ascii_digit() || c == '.') => text.parse().ok(),
        _ => None,
    }
}

/// `String(value)` for a finite value from 0 up to 1e21.
pub fn number_to_string(value: f64) -> String {
    if value > 0.0 && value < 1e-6 {
        format!("{value:e}")
    } else {
        value.to_string()
    }
}

/// `value.toFixed(decimals)` for a finite value from 0 up to 1e21. Rust rounds
/// a value exactly between two results to the even one, JavaScript up.
pub fn to_fixed(value: f64, decimals: usize) -> String {
    // Enough digits to tell the middle from the nearest other values
    const EXTRA_DIGITS: usize = 30;
    let digits = format!("{value:.*}", decimals + EXTRA_DIGITS);
    let is_middle = digits[digits.len() - EXTRA_DIGITS..]
        .strip_prefix('5')
        .is_some_and(|rest| rest.bytes().all(|digit| digit == b'0'));
    let value = if is_middle { value.next_up() } else { value };
    format!("{value:.decimals$}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_text_to_a_number() {
        for (text, expected) in [
            (" 12\n", Some(12.0)),
            ("-1.5e3", Some(-1500.0)),
            ("+.5", Some(0.5)),
            ("5.", Some(5.0)),
            ("0X1f", Some(31.0)),
            ("0b101", Some(5.0)),
            ("0o17", Some(15.0)),
            ("-Infinity", Some(f64::NEG_INFINITY)),
            ("0x", None),
            ("0xg", None),
            ("-0x1", None),
            ("inf", None),
            ("nan", None),
            ("1_000", None),
            ("12px", None),
            ("é1", None),
            ("", None),
        ] {
            assert_eq!(parse_number(text), expected, "{text}");
        }
    }

    #[test]
    fn writes_numbers_as_javascript_does() {
        for (value, expected) in [
            (0.0, "0"),
            (999.0, "999"),
            (1.5, "1.5"),
            (0.000001, "0.000001"),
            (0.00000015, "1.5e-7"),
        ] {
            assert_eq!(number_to_string(value), expected);
        }
    }

    #[test]
    fn rounds_the_middle_up() {
        for (value, decimals, expected) in [
            (0.25, 1, "0.3"),
            (0.35, 1, "0.3"), // just below the middle
            (1.25, 1, "1.3"),
            (0.5, 0, "1"),
            (2.5, 0, "3"),
            (2.5f64.next_down(), 0, "2"),
            (1.005, 2, "1.00"),
            (0.125, 2, "0.13"),
            (9.5, 0, "10"),
            (0.0, 1, "0.0"),
        ] {
            assert_eq!(to_fixed(value, decimals), expected, "{value}");
        }
    }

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
