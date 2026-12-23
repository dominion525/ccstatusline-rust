use super::{Widget, is_flag_enabled, is_hidden, raw_or_labeled, usage_bar, usage_time};
use crate::context::Context;
use crate::number_format::NumberFormat;
use crate::settings::WidgetItem;
use crate::usage::WEEK_MS;

pub struct WeeklyResetTimer;

impl Widget for WeeklyResetTimer {
    fn default_color(&self) -> &'static str {
        "brightBlue"
    }

    fn unsupported_option(&self, item: &WidgetItem) -> Option<&'static str> {
        let shows_date = is_flag_enabled(item, "absolute") && !usage_bar::is_shown(item);
        shows_date.then(|| usage_time::unsupported_date_option(item))?
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let label = if usage_bar::is_shown(item) {
            "Weekly Reset "
        } else {
            "Weekly Reset: "
        };
        let usage = context.usage?;
        let now_ms = context.system.now_ms();
        let resets_at_ms = usage.limits.weekly.resets_at_ms.unwrap_or(f64::NAN);
        let Some(elapsed_percent) = usage.limits.weekly.elapsed_percent_of_week(now_ms) else {
            return match usage.error {
                _ if is_hidden(item, "no-data") => None,
                Some(error) => Some(error.message().to_owned()),
                None => Some(raw_or_labeled(item, label, "[Loading]")),
            };
        };
        let value = if usage_bar::is_shown(item) {
            let percent = if is_flag_enabled(item, "invert") {
                100.0 - elapsed_percent
            } else {
                elapsed_percent
            };
            let format = NumberFormat::for_percents(item, context.settings);
            usage_bar::render(item, percent, format, None)
        } else if is_flag_enabled(item, "absolute") {
            usage_time::format_date(item, resets_at_ms)
        } else {
            usage_time::format_duration(
                (resets_at_ms - now_ms).clamp(0.0, WEEK_MS),
                is_flag_enabled(item, "compact"),
                !is_flag_enabled(item, "hours"),
            )
        };
        Some(raw_or_labeled(item, label, &value))
    }
}

/// Ported from src/widgets/__tests__/WeeklyResetTimer.test.ts, except the TUI,
/// time zones and locales.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::System;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(options: &str, status: &str) -> Option<String> {
        let item = format!(r#"{{"type":"weekly-reset-timer"{options}}}"#);
        let item = serde_json::from_str(&item).unwrap();
        render_widget(&WeeklyResetTimer, &item, status, &FakeSystem::new([]))
    }

    /// Renders 36 and a half hours before the reset.
    fn render_before_reset(options: &str) -> Option<String> {
        let resets_at = FakeSystem::new([]).now_ms() / 1000.0 + 131_400.0;
        let status = format!(r#"{{"rate_limits":{{"seven_day":{{"resets_at":{resets_at}}}}}}}"#);
        render(options, &status)
    }

    #[test]
    fn renders_the_time_left() {
        for (options, expected) in [
            ("", "Weekly Reset: 1d 12hr 30m"),
            (r#","rawValue":true"#, "1d 12hr 30m"),
            (
                r#","metadata":{"compact":"true"}"#,
                "Weekly Reset: 1d12h30m",
            ),
            (r#","metadata":{"hours":"true"}"#, "Weekly Reset: 36hr 30m"),
            (r#","metadata":{"label":"R "}"#, "R 1d 12hr 30m"),
            (
                r#","metadata":{"absolute":"true"}"#,
                "Weekly Reset: 1970-01-02 12:30 UTC",
            ),
            (
                r#","metadata":{"display":"slider","absolute":"true"}"#,
                "Weekly Reset ▓▓▓▓▓▓▓▓░░ 78.3%",
            ),
            (
                r#","metadata":{"display":"progress-short","invert":"true"}"#,
                "Weekly Reset [███░░░░░░░░░░░░░] 21.7%",
            ),
        ] {
            assert_eq!(render_before_reset(options).as_deref(), Some(expected));
        }
    }

    #[test]
    fn says_so_or_hides_without_a_reset_time() {
        // A failed request made only for this widget isn't an error
        for (options, expected) in [
            ("", Some("Weekly Reset: [Loading]")),
            (
                r#","metadata":{"display":"line"}"#,
                Some("Weekly Reset [Loading]"),
            ),
            (r#","metadata":{"hide":"no-data"}"#, None),
        ] {
            assert_eq!(render(options, "{}").as_deref(), expected);
        }
    }

    #[test]
    fn reports_date_options_only_where_they_apply() {
        for (metadata, expected) in [
            (r#"{"timezone":"local"}"#, None),
            (
                r#"{"absolute":"true","timezone":"local"}"#,
                Some("timezone"),
            ),
            (r#"{"absolute":"true","timezone":"UTC"}"#, None),
            (r#"{"absolute":"true","locale":"ja-JP"}"#, Some("locale")),
            (
                r#"{"absolute":"true","locale":"ja-JP","display":"line"}"#,
                None,
            ),
        ] {
            let item = format!(r#"{{"type":"weekly-reset-timer","metadata":{metadata}}}"#);
            let item = serde_json::from_str(&item).unwrap();
            assert_eq!(WeeklyResetTimer.unsupported_option(&item), expected);
        }
    }
}
