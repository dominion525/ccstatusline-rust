use super::{Widget, is_hidden, raw_or_labeled};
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

/// Ported from src/widgets/__tests__/SessionCost.test.ts.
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
    fn renders_nothing_without_a_cost() {
        for status in ["{}", r#"{"cost":null}"#, r#"{"cost":{}}"#] {
            assert_eq!(render("", status), None);
        }
    }
}
