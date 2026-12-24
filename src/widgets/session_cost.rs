use super::{Widget, is_flag_enabled, is_hidden, raw_or_labeled};
use crate::context::Context;
use crate::number_format::{NumberFormat, format_cost};
use crate::settings::WidgetItem;

/// What the session cost so far.
pub struct SessionCost;

impl Widget for SessionCost {
    fn default_color(&self) -> &'static str {
        "green"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let dollars = context.status.total_cost()?;
        // Less than half a cent, however many decimals are shown
        if (0.0..0.005).contains(&dollars) && is_hidden(item, "zero") {
            return None;
        }
        let format = NumberFormat::for_costs(item, context.settings);
        let value = format_cost(dollars, format);
        Some(raw_or_labeled(item, "Cost: ", &value))
    }
}

/// The session's cost per hour that Claude worked or, with `clockTime`, that
/// the session lasted.
pub struct SessionCostRate;

const HOUR_MS: f64 = 3_600_000.0;

/// The rate over a shorter time says little.
const MIN_DURATION_MS: f64 = 60_000.0;

impl Widget for SessionCostRate {
    fn default_color(&self) -> &'static str {
        "green"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let dollars = context.status.total_cost()?;
        let duration_ms = if is_flag_enabled(item, "clockTime") {
            context.status.total_duration_ms()
        } else {
            context.status.api_duration_ms()
        };
        let hours = duration_ms.filter(|&ms| ms >= MIN_DURATION_MS)? / HOUR_MS;
        let format = NumberFormat::for_costs(item, context.settings);
        let rate = format_cost(dollars / hours, format);
        Some(raw_or_labeled(item, "Rate: ", &format!("{rate}/hr")))
    }
}

/// Ported from src/widgets/__tests__/SessionCost.test.ts and
/// SessionCostRate.test.ts.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(options: &str, status: &str) -> Option<String> {
        let item = format!(r#"{{"type":"session-cost"{options}}}"#);
        let item = serde_json::from_str(&item).unwrap();
        render_widget(&SessionCost, &item, status, &FakeSystem::new([]))
    }

    #[test]
    fn renders_the_cost() {
        const HIDE: &str = r#","metadata":{"hide":"zero"}"#;
        for (options, dollars, expected) in [
            ("", 2.456, Some("Cost: $2.46")),
            (r#","rawValue":true"#, 2.456, Some("$2.46")),
            (
                r#","numberFormat":{"style":"whole"}"#,
                2.45,
                Some("Cost: $2"),
            ),
            ("", 0.0, Some("Cost: $0.00")),
            (HIDE, 0.0, None),
            (HIDE, 0.001, None),
            (HIDE, 0.005, Some("Cost: $0.01")),
            (HIDE, -0.001, Some("Cost: $-0.00")),
            (
                r#","numberFormat":{"decimals":4},"metadata":{"hide":"zero"}"#,
                0.001,
                None,
            ),
        ] {
            let status = format!(r#"{{"cost":{{"total_cost_usd":{dollars}}}}}"#);
            assert_eq!(render(options, &status).as_deref(), expected);
        }
    }

    #[test]
    fn renders_the_cost_per_hour() {
        const CLOCK: &str = r#","metadata":{"clockTime":"true"}"#;
        let rate = |options: &str, status: &str| {
            let item = format!(r#"{{"type":"session-cost-rate"{options}}}"#);
            let item = serde_json::from_str(&item).unwrap();
            render_widget(&SessionCostRate, &item, status, &FakeSystem::new([]))
        };
        let status = r#"{"cost":{"total_cost_usd":2.5,"total_duration_ms":7200000,"total_api_duration_ms":1800000}}"#;
        for (options, expected) in [
            ("", "Rate: $5.00/hr"),
            (r#","rawValue":true"#, "$5.00/hr"),
            (CLOCK, "Rate: $1.25/hr"),
            (r#","numberFormat":{"style":"whole"}"#, "Rate: $5/hr"),
        ] {
            assert_eq!(rate(options, status).as_deref(), Some(expected));
        }

        for (ms, expected) in [(59_999, None), (60_000, Some("Rate: $6.00/hr"))] {
            let status = format!(
                r#"{{"cost":{{"total_cost_usd":0.1,"total_duration_ms":{ms},"total_api_duration_ms":{ms}}}}}"#
            );
            assert_eq!(rate("", &status).as_deref(), expected);
            assert_eq!(rate(CLOCK, &status).as_deref(), expected);
        }
        for status in [
            "{}",
            r#"{"cost":{"total_api_duration_ms":1800000}}"#,
            r#"{"cost":{"total_cost_usd":2.5}}"#,
        ] {
            assert_eq!(rate("", status), None);
        }
    }

    #[test]
    fn renders_nothing_without_a_cost() {
        for status in ["{}", r#"{"cost":null}"#, r#"{"cost":{}}"#] {
            assert_eq!(render("", status), None);
        }
    }
}
