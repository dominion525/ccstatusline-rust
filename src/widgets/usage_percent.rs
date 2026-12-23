use super::{Widget, is_flag_enabled, is_hidden, raw_or_labeled, usage_bar};
use crate::context::Context;
use crate::number_format::NumberFormat;
use crate::settings::WidgetItem;
use crate::usage::{self, Limit, Window};

/// The used share of one usage limit.
pub struct UsagePercent {
    label: &'static str,
    window: Window,
}

pub static WEEKLY: UsagePercent = UsagePercent {
    label: "Weekly: ",
    window: Window::Weekly,
};

pub static WEEKLY_SONNET: UsagePercent = UsagePercent {
    label: "Weekly Sonnet: ",
    window: Window::Sonnet,
};

pub static WEEKLY_OPUS: UsagePercent = UsagePercent {
    label: "Weekly Opus: ",
    window: Window::Opus,
};

pub static FABLE_WEEKLY: UsagePercent = UsagePercent {
    label: "Weekly Fable: ",
    window: Window::Fable,
};

impl Widget for UsagePercent {
    fn default_color(&self) -> &'static str {
        "brightBlue"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let usage = context.usage?;
        let limit = Limit {
            resets_at_ms: usage.limits.resets_at_ms(self.window),
            ..usage.limits.get(self.window)
        };
        let Some(used_percent) = limit.used_percent else {
            let error = usage.error.filter(|_| !is_hidden(item, "no-data"));
            return error.map(|error| error.message().to_owned());
        };
        // The remaining share runs down, and so does the time left it is shown
        // against
        let is_inverted = is_flag_enabled(item, "invert");
        let direct = |percent: f64| {
            if is_inverted {
                100.0 - percent
            } else {
                percent
            }
        };
        let cursor = usage::shows_cursor(item)
            .then(|| limit.elapsed_percent_of_week(context.system.now_ms()))
            .flatten();
        let value = usage_bar::render(
            item,
            direct(used_percent.clamp(0.0, 100.0)),
            NumberFormat::for_percents(item, context.settings),
            cursor.map(direct),
        );
        Some(raw_or_labeled(item, self.label, &value))
    }
}

/// Ported from src/widgets/__tests__/WeeklyUsage.test.ts and the suite it shares
/// in helpers/usage-widget-suites.ts. The preview and editor cases there belong
/// to the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::System;
    use crate::test_support::{FakeSystem, render_widget};

    /// Renders with that percent used and half of the week gone.
    fn render(options: &str, used_percent: f64) -> Option<String> {
        let item = serde_json::from_str(&format!(r#"{{"type":"weekly-usage"{options}}}"#)).unwrap();
        let system = FakeSystem::new([]);
        let resets_at = system.now_ms() / 1000.0 + 302_400.0;
        let status = format!(
            r#"{{"rate_limits":{{"seven_day":{{"used_percentage":{used_percent},"resets_at":{resets_at}}}}}}}"#
        );
        render_widget(&WEEKLY, &item, &status, &system)
    }

    #[test]
    fn renders_every_display_mode() {
        for (options, expected) in [
            ("", "Weekly: 42.1%"),
            (r#","rawValue":true"#, "42.1%"),
            (r#","metadata":{"invert":"true"}"#, "Weekly: 57.9%"),
            (r#","rawValue":true,"metadata":{"invert":"true"}"#, "57.9%"),
            (
                r#","metadata":{"display":"progress","invert":"true"}"#,
                "Weekly: [███████████████████░░░░░░░░░░░░░] 57.9%",
            ),
            (
                r#","rawValue":true,"metadata":{"display":"progress-short"}"#,
                "[███████░░░░░░░░░] 42.1%",
            ),
            (
                r#","metadata":{"display":"line"}"#,
                "Weekly: ━━━━━━━───────── 42.1%",
            ),
            (r#","numberFormat":{"style":"whole"}"#, "Weekly: 42%"),
        ] {
            assert_eq!(render(options, 42.06).as_deref(), Some(expected));
        }
    }

    #[test]
    fn shows_why_there_is_no_percent_unless_told_to_hide_it() {
        for (options, expected) in [
            ("", Some("[No credentials]")),
            (r#","rawValue":true"#, Some("[No credentials]")),
            (r#","metadata":{"hide":"no-data"}"#, None),
        ] {
            let item = format!(r#"{{"type":"weekly-usage"{options}}}"#);
            let item = serde_json::from_str(&item).unwrap();
            let rendered = render_widget(&WEEKLY, &item, "{}", &FakeSystem::new([]));
            assert_eq!(rendered.as_deref(), expected, "{options}");
        }
    }

    #[test]
    fn marks_the_time_on_short_bars() {
        for (display, expected) in [
            ("slider", "Weekly: ▓▓░░░│░░░░ 20.0%"),
            ("slider-only", "Weekly: ▓▓░░░│░░░░"),
        ] {
            let options = format!(r#","metadata":{{"cursor":"true","display":"{display}"}}"#);
            assert_eq!(render(&options, 20.0).as_deref(), Some(expected));
        }
    }

    #[test]
    fn keeps_the_percent_within_bounds() {
        assert_eq!(render("", 120.0).as_deref(), Some("Weekly: 100.0%"));
        assert_eq!(render("", -5.0).as_deref(), Some("Weekly: 0.0%"));
    }
}
