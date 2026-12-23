//! Times until and of a usage limit's reset, as text.

use super::is_flag_enabled;
use crate::settings::WidgetItem;

/// A duration such as `2d 12hr 5m`, or `2d12h5m` when compact.
pub fn format_duration(ms: f64, is_compact: bool, has_days: bool) -> String {
    let minutes = (ms.max(0.0) / 60_000.0) as u64;
    let (hours, minutes) = (minutes / 60, minutes % 60);
    let (days, hours) = if has_days {
        (hours / 24, hours % 24)
    } else {
        (0, hours)
    };
    let (hour_unit, separator) = if is_compact { ("h", "") } else { ("hr", " ") };
    let parts: Vec<_> = [(days, "d"), (hours, hour_unit), (minutes, "m")]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, unit)| format!("{count}{unit}"))
        .collect();
    if parts.is_empty() {
        return "0m".into();
    }
    parts.join(separator)
}

/// The option of `format_date` on the item that this port can't follow yet.
pub fn unsupported_date_option(item: &WidgetItem) -> Option<&'static str> {
    let is_set = |key: &str, default: &str| {
        let value = item.metadata.get(key);
        value.is_some_and(|value| !value.is_empty() && value != default)
    };
    if is_set("timezone", "UTC") {
        Some("timezone")
    } else if is_set("locale", "") {
        Some("locale")
    } else {
        None
    }
}

/// The date and time in UTC, in the form the item's flags ask for.
pub fn format_date(item: &WidgetItem, ms: f64) -> String {
    const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    let minutes = (ms / 60_000.0).floor() as i64;
    let days = minutes.div_euclid(24 * 60);
    let (hour, minute) = (minutes.rem_euclid(24 * 60) / 60, minutes.rem_euclid(60));

    let is_compact = is_flag_enabled(item, "compact");
    let time = if is_flag_enabled(item, "hour12") {
        let period = if hour >= 12 { "PM" } else { "AM" };
        format!("{}:{minute:02} {period}", (hour + 11) % 12 + 1)
    } else {
        format!("{hour:02}:{minute:02}")
    };
    let date = if is_flag_enabled(item, "weekday") {
        // The epoch was a Thursday
        WEEKDAYS[days.rem_euclid(7) as usize].to_owned()
    } else {
        let (year, month, day) = civil_date(days);
        if is_compact {
            format!("{month:02}-{day:02}")
        } else {
            format!("{year}-{month:02}-{day:02}")
        }
    };
    format!("{date} {time}{}", if is_compact { "Z" } else { " UTC" })
}

/// The year, month and day that many days after the epoch.
fn civil_date(days: i64) -> (i64, i64, i64) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js;

    #[test]
    fn formats_durations() {
        const MINUTE: f64 = 60_000.0;
        const HOUR: f64 = 60.0 * MINUTE;
        for (ms, compact, days, expected) in [
            (36.5 * HOUR, false, true, "1d 12hr 30m"),
            (36.5 * HOUR, true, true, "1d12h30m"),
            (36.5 * HOUR, false, false, "36hr 30m"),
            (24.0 * HOUR, false, true, "1d"),
            (MINUTE - 1.0, false, true, "0m"),
            (-HOUR, true, true, "0m"),
        ] {
            assert_eq!(format_duration(ms, compact, days), expected);
        }
    }

    #[test]
    fn formats_dates() {
        for (flags, date, expected) in [
            ("", "2026-03-15T08:30:00Z", "2026-03-15 08:30 UTC"),
            ("compact", "2026-03-15T08:30:59Z", "03-15 08:30Z"),
            ("hour12", "2026-03-15T00:05:00Z", "2026-03-15 12:05 AM UTC"),
            ("hour12 compact", "2026-03-15T12:05:00Z", "03-15 12:05 PMZ"),
            ("weekday", "2026-03-15T08:30:00Z", "Sun 08:30 UTC"),
            (
                "weekday hour12 compact",
                "2026-03-15T20:30:00Z",
                "Sun 8:30 PMZ",
            ),
            ("", "2024-02-29T23:59:00Z", "2024-02-29 23:59 UTC"),
            ("", "2000-03-01T00:00:00Z", "2000-03-01 00:00 UTC"),
            ("weekday", "1969-12-31T23:00:00Z", "Wed 23:00 UTC"),
            ("", "1969-12-31T23:00:00Z", "1969-12-31 23:00 UTC"),
        ] {
            let flags = flags.split_whitespace();
            let item = WidgetItem {
                metadata: flags.map(|flag| (flag.into(), "true".into())).collect(),
                ..Default::default()
            };
            let ms = js::parse_date(date).unwrap();
            assert_eq!(format_date(&item, ms), expected);
        }
    }
}
