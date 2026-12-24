//! How far a usage limit's window has run, and times as text.

use super::is_flag_enabled;
use crate::blocks;
use crate::context::Context;
use crate::js;
use crate::settings::WidgetItem;
use crate::time_zone::{Locale, local_time};
use crate::usage::{SESSION_MS, WEEK_MS, Window};

/// How far a window has run.
pub struct Progress {
    pub elapsed_ms: f64,
    duration_ms: f64,
}

impl Progress {
    /// Unless it is unknown when the window ends. For the session's, the
    /// transcripts tell when no limit does.
    pub fn of(window: Window, context: &Context) -> Option<Self> {
        let duration_ms = match window {
            Window::Session => SESSION_MS,
            _ => WEEK_MS,
        };
        let resets_at_ms = context.usage?.limits.resets_at_ms(window);
        let start_ms = match resets_at_ms.filter(|ms| !ms.is_nan()) {
            Some(ms) => ms - duration_ms,
            None if window == Window::Session => blocks::current_start_ms(context.system)?,
            None => return None,
        };
        let elapsed_ms = (context.system.now_ms() - start_ms).clamp(0.0, duration_ms);
        Some(Progress {
            elapsed_ms,
            duration_ms,
        })
    }

    pub fn remaining_ms(&self) -> f64 {
        self.duration_ms - self.elapsed_ms
    }

    pub fn elapsed_percent(&self) -> f64 {
        self.elapsed_ms / self.duration_ms * 100.0
    }
}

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
    locale(item).is_none().then_some("locale")
}

fn locale(item: &WidgetItem) -> Option<Locale> {
    Locale::find(item.metadata.get("locale").map_or("", String::as_str))
}

/// The date and time in the item's time zone, in the form its flags ask for.
pub fn format_date(item: &WidgetItem, ms: f64, can_name_weekday: bool) -> String {
    let is_compact = is_flag_enabled(item, "compact");
    let zone = item.metadata.get("timezone").map_or("", String::as_str);
    let default = || Locale::find("en-US").expect("known locale");
    let locale = locale(item).unwrap_or_else(default);
    let is_utc = matches!(zone, "" | "UTC");
    let local = (!is_utc).then(|| local_time(ms, zone, &locale)).flatten();
    // UTC in the default locale stands in for a zone that doesn't exist
    let locale = if is_utc || local.is_some() {
        locale
    } else {
        default()
    };
    let (ms, suffix) = match local {
        Some(local) if is_compact => (local.ms, String::new()),
        Some(local) => (local.ms, format!(" {}", local.zone_name)),
        None => (ms, if is_compact { "Z" } else { " UTC" }.to_owned()),
    };
    let minutes = (ms / 60_000.0).floor() as i64;
    let days = minutes.div_euclid(24 * 60);
    let (hour, minute) = (minutes.rem_euclid(24 * 60) / 60, minutes.rem_euclid(60));

    let time = if is_flag_enabled(item, "hour12") {
        let (hour, period) = locale.half_day_hour(hour);
        format!("{hour}{} {period}", locale.digits(&format!(":{minute:02}")))
    } else {
        locale.digits(&format!("{hour:02}:{minute:02}"))
    };
    let date = if can_name_weekday && is_flag_enabled(item, "weekday") {
        // The epoch was a Thursday
        locale.weekday((days + 4).rem_euclid(7) as usize).to_owned()
    } else {
        let (year, month, day) = js::civil_date(days);
        locale.digits(&if is_compact {
            format!("{month:02}-{day:02}")
        } else {
            format!("{year}-{month:02}-{day:02}")
        })
    };
    format!("{date} {time}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_how_far_a_window_has_run() {
        use crate::system::System;
        use crate::test_support::{FakeSystem, render_widget};

        const WEEK_SECONDS: f64 = WEEK_MS / 1000.0;
        for (resets_in, expected) in [
            (WEEK_SECONDS / 4.0, "25.0%"),
            (-1.0, "0.0%"),
            (WEEK_SECONDS * 2.0, "100.0%"),
        ] {
            let system = FakeSystem::new([]);
            let resets_at = system.now_ms() / 1000.0 + resets_in;
            let status = format!(
                r#"{{"rate_limits":{{"seven_day":{{"used_percentage":1,"resets_at":{resets_at}}}}}}}"#
            );
            let item = r#"{"type":"weekly-reset-timer","rawValue":true,"metadata":{"display":"slider","invert":"true"}}"#;
            let item = serde_json::from_str(item).unwrap();
            let widget = crate::widgets::get("weekly-reset-timer").unwrap();
            let bar = render_widget(widget, &item, &status, &system).unwrap();
            assert!(bar.ends_with(&format!(" {expected}")), "{bar}");
        }
    }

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
            assert_eq!(format_date(&item, ms, true), expected);
        }
    }
}
