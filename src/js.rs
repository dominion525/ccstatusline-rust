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

/// `Math.round(value)` for a value from 0.
pub fn round(value: f64) -> f64 {
    value.round()
}

/// `Date.parse(text)` for ISO 8601 dates, and times with an offset, which are
/// what Claude Code and its API write, and for the dates of HTTP headers.
/// JavaScript reads other forms too.
pub fn parse_date(text: &str) -> Option<f64> {
    parse_iso_date(text).or_else(|| parse_iso_date(&http_date_to_iso(text)?))
}

/// Rewrites a date such as `Wed, 21 Oct 2015 07:28:00 GMT`.
fn http_date_to_iso(text: &str) -> Option<String> {
    const MONTHS: &str = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let (_, date) = text.strip_suffix(" GMT")?.split_once(", ")?;
    let mut parts = date.split(' ');
    let (day, month, year, time) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let month = MONTHS.find(month).filter(|_| month.len() == 3)? / 3 + 1;
    Some(format!("{year}-{month:02}-{day}T{time}Z"))
}

fn parse_iso_date(text: &str) -> Option<f64> {
    let mut rest = text;
    let year = match rest.strip_prefix(['+', '-']) {
        Some(digits) => {
            let is_negative = rest.starts_with('-');
            rest = digits;
            let year = take_digits(&mut rest, 6)?;
            match (is_negative, year) {
                (true, 0) => return None,
                (true, year) => -year,
                (false, year) => year,
            }
        }
        None => take_digits(&mut rest, 4)?,
    };
    let mut date_part = || match rest.strip_prefix('-') {
        Some(digits) => {
            rest = digits;
            take_digits(&mut rest, 2)
        }
        None => Some(1),
    };
    let month = date_part().filter(|month| (1..=12).contains(month))?;
    let day = date_part().filter(|day| (1..=31).contains(day))?;
    let days = days_before_month(year, month) + day - 1;

    let time_ms = match rest.strip_prefix('T') {
        Some(time) => parse_time(time)?,
        None if rest.is_empty() => 0,
        None => return None,
    };
    let ms = (days * 86_400_000 + time_ms) as f64;
    (ms.abs() <= 8.64e15).then_some(ms)
}

/// Milliseconds since midnight UTC of a time such as `03:04:05.678+09:00`.
fn parse_time(text: &str) -> Option<i64> {
    let mut rest = text;
    let hour = take_digits(&mut rest, 2)?;
    rest = rest.strip_prefix(':')?;
    let minute = take_digits(&mut rest, 2)?;
    let mut second = 0;
    let mut ms = 0;
    if let Some(digits) = rest.strip_prefix(':') {
        rest = digits;
        second = take_digits(&mut rest, 2)?;
        if let Some(fraction) = rest.strip_prefix('.') {
            rest = fraction.trim_start_matches(|c: char| c.is_ascii_digit());
            let digits = &fraction[..fraction.len() - rest.len()];
            if digits.is_empty() {
                return None;
            }
            ms = format!("{digits:0<3}")[..3].parse().ok()?;
        }
    }
    let is_midnight_after = hour == 24 && minute == 0 && second == 0 && ms == 0;
    if (hour > 23 && !is_midnight_after) || minute > 59 || second > 59 {
        return None;
    }

    let offset_minutes = if rest == "Z" {
        0
    } else {
        let sign = if rest.starts_with('-') { -1 } else { 1 };
        rest = rest.strip_prefix(['+', '-'])?;
        let hours = take_digits(&mut rest, 2)?;
        rest = rest.strip_prefix(':').unwrap_or(rest);
        let minutes = take_digits(&mut rest, 2)?;
        if hours > 23 || minutes > 59 || !rest.is_empty() {
            return None;
        }
        sign * (hours * 60 + minutes)
    };
    Some((((hour * 60 + minute - offset_minutes) * 60) + second) * 1000 + ms)
}

fn take_digits(text: &mut &str, count: usize) -> Option<i64> {
    let digits = text.get(..count)?;
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    *text = &text[count..];
    digits.parse().ok()
}

/// Days from the Unix epoch to the first of the month, in the Gregorian
/// calendar.
fn days_before_month(year: i64, month: i64) -> i64 {
    // Years from March, so that a leap day is the last of its year
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let leap_days = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    year * 365 + leap_days + (month * 153 + 2) / 5 - 719_468
}

/// The year, month and day that many days after the epoch.
pub fn civil_date(days: i64) -> (i64, i64, i64) {
    // In eras of 400 years from March, so that a leap day comes last
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month + 2) / 5 + 1;
    let (year, month) = if month < 10 {
        (year, month + 3)
    } else {
        (year + 1, month - 9)
    };
    (era * 400 + year, month, day)
}

/// `new Date(ms).toISOString()` for the years 0 to 9999.
pub fn to_iso_string(ms: f64) -> String {
    const DAY_MS: i64 = 86_400_000;
    let ms = ms as i64;
    let (year, month, day) = civil_date(ms.div_euclid(DAY_MS));
    let ms = ms.rem_euclid(DAY_MS);
    let (seconds, ms) = (ms / 1000, ms % 1000);
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{ms:03}Z")
}

/// `String(value)` for a finite value from 0 up to 1e21.
pub fn number_to_string(value: f64) -> String {
    if value > 0.0 && value < 1e-6 {
        format!("{value:e}")
    } else {
        value.to_string()
    }
}

/// `value.toFixed(decimals)` for a finite value within 1e21 of 0. Rust
/// rounds a value exactly between two results to the even one, JavaScript away
/// from 0.
pub fn to_fixed(value: f64, decimals: usize) -> String {
    if value < 0.0 {
        return format!("-{}", to_fixed(-value, decimals));
    }
    // Without the sign of -0
    let value = value.abs();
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

    /// The expected values are what Node 26 returns.
    #[test]
    fn parses_iso_dates() {
        for (text, expected) in [
            ("2026-01-02T03:04:05.678Z", 1_767_323_045_678.0),
            ("2026-01-02T03:04Z", 1_767_323_040_000.0),
            ("2026-01-02", 1_767_312_000_000.0),
            ("2026-01", 1_767_225_600_000.0),
            ("2026", 1_767_225_600_000.0),
            ("2026T03:04Z", 1_767_236_640_000.0),
            ("2026-01-02T03:04:05.6789999+00:00", 1_767_323_045_678.0),
            ("2026-01-02T03:04:05.6Z", 1_767_323_045_600.0),
            ("2026-01-02T03:04:05+09:00", 1_767_290_645_000.0),
            ("2026-01-02T03:04:05+0900", 1_767_290_645_000.0),
            ("2026-01-02T03:04:05-01:30", 1_767_328_445_000.0),
            ("2026-01-02T03:04:05+23:59", 1_767_236_705_000.0),
            ("2026-02-30T00:00:00Z", 1_772_409_600_000.0),
            ("2026-01-02T24:00:00Z", 1_767_398_400_000.0),
            ("+002026-01-02T00:00:00Z", 1_767_312_000_000.0),
            ("-000001-01-01T00:00:00Z", -62_198_755_200_000.0),
            ("0001-01-01", -62_135_596_800_000.0),
            ("+275760-09-13T00:00:00Z", 8_640_000_000_000_000.0),
        ] {
            assert_eq!(parse_date(text), Some(expected), "{text}");
        }
        for text in [
            "2026-02-32T00:00:00Z",
            "2026-13-01",
            "2026-00-01",
            "2026-01-00",
            "2026-01-02T24:00:01Z",
            "2026-01-02T25:00Z",
            "2026-01-02T03:60Z",
            "2026-01-02T03:04:60Z",
            "2026-01-02T03:04:05+24:00",
            "2026-01-02T03:04:05+09",
            "2026-01-02T03:04:05.Z",
            "-000000-01-01T00:00:00Z",
            "+275760-09-13T00:00:00.001Z",
            "",
            "x",
            "２０２６",
        ] {
            assert_eq!(parse_date(text), None, "{text}");
        }
    }

    #[test]
    fn writes_iso_dates() {
        for date in [
            "2026-01-02T03:04:05.678Z",
            "2024-02-29T23:59:59.999Z",
            "1969-12-31T23:59:59.001Z",
            "0001-01-01T00:00:00.000Z",
        ] {
            assert_eq!(to_iso_string(parse_date(date).unwrap()), date);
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
            (-0.0, 1, "0.0"),
            (-0.125, 2, "-0.13"),
            (-0.001, 2, "-0.00"),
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
