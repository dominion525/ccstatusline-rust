use super::usage_percent::is_at_session_limit;
use super::usage_time::Progress;
use super::{Widget, is_flag_enabled, is_hidden, raw_or_labeled, usage_bar, usage_time};
use crate::context::Context;
use crate::number_format::NumberFormat;
use crate::settings::WidgetItem;
use crate::usage::Window;

/// The time until a usage limit's window ends.
pub struct ResetTimer {
    label: &'static str,
    /// The label of a bar.
    bar_label: &'static str,
    window: Window,
}

pub static SESSION: ResetTimer = ResetTimer {
    label: "Reset: ",
    bar_label: "Reset ",
    window: Window::Session,
};

pub static WEEKLY: ResetTimer = ResetTimer {
    label: "Weekly Reset: ",
    bar_label: "Weekly Reset ",
    window: Window::Weekly,
};

impl Widget for ResetTimer {
    fn default_color(&self) -> &'static str {
        "brightBlue"
    }

    fn unsupported_option(&self, item: &WidgetItem) -> Option<&'static str> {
        let shows_date = is_flag_enabled(item, "absolute") && !usage_bar::is_shown(item);
        shows_date.then(|| usage_time::unsupported_date_option(item))?
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let label = if usage_bar::is_shown(item) {
            self.bar_label
        } else {
            self.label
        };
        let is_session = self.window == Window::Session;
        if is_session && is_hidden(item, "under-limit") && !is_at_session_limit(context) {
            return None;
        }
        let usage = context.usage?;
        let Some(progress) = Progress::of(self.window, context) else {
            return match usage.error {
                _ if is_hidden(item, "no-data") => None,
                Some(error) => Some(error.message().to_owned()),
                None => Some(raw_or_labeled(item, label, "[Loading]")),
            };
        };
        let remaining_ms = progress.remaining_ms();
        // Without a limit's, the session ends with its transcripts' block. One
        // that is no date can't be shown as one.
        let resets_at_ms = usage
            .limits
            .resets_at_ms(self.window)
            .unwrap_or_else(|| context.system.now_ms() + remaining_ms);
        let value = if usage_bar::is_shown(item) {
            let elapsed_percent = progress.elapsed_percent();
            let percent = if is_flag_enabled(item, "invert") {
                100.0 - elapsed_percent
            } else {
                elapsed_percent
            };
            let format = NumberFormat::for_percents(item, context.settings);
            usage_bar::render(item, percent, format, None)
        } else if is_flag_enabled(item, "absolute") && !resets_at_ms.is_nan() {
            usage_time::format_date(item, resets_at_ms, !is_session)
        } else {
            usage_time::format_duration(
                remaining_ms,
                is_flag_enabled(item, "compact"),
                !is_flag_enabled(item, "hours"),
            )
        };
        Some(raw_or_labeled(item, label, &value))
    }
}

/// Ported from src/widgets/__tests__/WeeklyResetTimer.test.ts and
/// BlockResetTimer.test.ts, except the TUI,
/// time zones and locales.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::System;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(options: &str, status: &str) -> Option<String> {
        let item = format!(r#"{{"type":"weekly-reset-timer"{options}}}"#);
        let item = serde_json::from_str(&item).unwrap();
        render_widget(&WEEKLY, &item, status, &FakeSystem::new([]))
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
    fn renders_the_time_left_of_the_session() {
        for (options, expected) in [
            ("", "Reset: 3hr 45m"),
            (r#","rawValue":true"#, "3hr 45m"),
            (r#","metadata":{"compact":"true"}"#, "Reset: 3h45m"),
            // It never names the weekday
            (
                r#","metadata":{"absolute":"true","weekday":"true"}"#,
                "Reset: 1970-01-01 03:45 UTC",
            ),
            (
                r#","metadata":{"display":"slider","invert":"true"}"#,
                "Reset ▓▓▓▓▓▓▓▓░░ 75.0%",
            ),
        ] {
            let system = FakeSystem::new([]);
            let resets_at = system.now_ms() / 1000.0 + 13_500.0;
            let status =
                format!(r#"{{"rate_limits":{{"five_hour":{{"resets_at":{resets_at}}}}}}}"#);
            let item = format!(r#"{{"type":"reset-timer"{options}}}"#);
            let item = serde_json::from_str(&item).unwrap();
            let rendered = render_widget(&SESSION, &item, &status, &system);
            assert_eq!(rendered.as_deref(), Some(expected));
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
            assert_eq!(WEEKLY.unsupported_option(&item), expected);
        }
    }
}
