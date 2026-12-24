use super::{Widget, is_flag_enabled, raw_or_labeled};
use crate::context::Context;
use crate::number_format::{NumberFormat, format_percent};
use crate::settings::WidgetItem;

/// The used share of the session's limit when it resets, at the recent pace.
pub struct BlockForecast;

impl Widget for BlockForecast {
    fn default_color(&self) -> &'static str {
        "brightBlue"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let forecast = context.usage?.forecast?;
        let format = NumberFormat::for_percents(item, context.settings);
        let text = |used_percent: f64| {
            let percent = if is_flag_enabled(item, "invert") {
                100.0 - used_percent
            } else {
                used_percent
            };
            format_percent(percent, format)
        };
        let projected = text(forecast.projected_percent);
        // Repeating the current percent would say nothing
        (projected != text(forecast.current_percent)).then(|| raw_or_labeled(item, "→", &projected))
    }
}

/// Ported from src/widgets/__tests__/BlockForecast.test.ts and
/// BlockLimitTimer.test.ts, except the TUI.
#[cfg(test)]
mod tests {
    use crate::system::System;
    use crate::test_support::{FakeSystem, render_widget};
    use crate::widgets;

    /// Renders with that percent used 100 minutes into the five hours.
    fn render(kind: &str, options: &str, used_percent: f64) -> Option<String> {
        let item = format!(r#"{{"type":"{kind}"{options}}}"#);
        let item = serde_json::from_str(&item).unwrap();
        let system = FakeSystem::new([]);
        system.set_now(1_793_196_000_000.0);
        let resets_at = system.now_ms() / 1000.0 + 12_000.0;
        let status = format!(
            r#"{{"rate_limits":{{"five_hour":{{"used_percentage":{used_percent},"resets_at":{resets_at}}}}}}}"#
        );
        render_widget(widgets::get(kind).unwrap(), &item, &status, &system)
    }

    #[test]
    fn renders_the_projected_percent() {
        const INVERT: &str = r#","metadata":{"invert":"true"}"#;
        const WHOLE: &str = r#","numberFormat":{"style":"whole"}"#;
        for (options, percent, expected) in [
            ("", 20.0, Some("→60.0%")),
            (r#","rawValue":true"#, 20.0, Some("60.0%")),
            (INVERT, 20.0, Some("→40.0%")),
            (INVERT, 50.0, Some("→0.0%")),
            ("", 0.01, None),
            (WHOLE, 0.1, None),
            ("", 0.1, Some("→0.3%")),
            ("", 0.0, None),
            ("", 100.0, None),
        ] {
            let rendered = render("block-forecast", options, percent);
            assert_eq!(rendered.as_deref(), expected, "{options} {percent}");
        }
    }

    #[test]
    fn renders_the_time_until_the_limit() {
        for (options, percent, expected) in [
            ("", 50.0, Some("Limit in: 1hr 40m")),
            (
                r#","metadata":{"compact":"true"}"#,
                50.0,
                Some("Limit in: 1h40m"),
            ),
            (r#","rawValue":true"#, 50.0, Some("1hr 40m")),
            ("", 99.99, Some("Limit in: 1m")),
            ("", 20.0, None),
            ("", 100.0, None),
        ] {
            let rendered = render("block-limit-timer", options, percent);
            assert_eq!(rendered.as_deref(), expected, "{options} {percent}");
        }
    }
}
