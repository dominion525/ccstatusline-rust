use super::{Widget, raw_or_labeled, usage_bar};
use crate::context::Context;
use crate::number_format::{NumberFormat, format_currency};
use crate::settings::WidgetItem;

/// The spend limit that a Claude apps gateway sets. Only the status has it.
pub enum SpendLimit {
    /// The used share of the limit.
    Usage,
    /// The spending and the limit.
    Amount,
}

impl Widget for SpendLimit {
    fn default_color(&self) -> &'static str {
        "brightMagenta"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let limit = context.status.spend_limit()?;
        let (label, value) = match self {
            SpendLimit::Usage => {
                let format = NumberFormat::for_percents(item, context.settings);
                let bar = usage_bar::render_used(item, limit.used_percentage()?, format, None);
                ("Spend Limit: ", bar)
            }
            SpendLimit::Amount => {
                let format = NumberFormat::for_costs(item, context.settings);
                let [used, limit] = [limit.used_usd()?, limit.limit_usd()?]
                    .map(|dollars| format_currency(dollars, None, format));
                ("Spend: ", format!("{used} / {limit}"))
            }
        };
        Some(raw_or_labeled(item, label, &value))
    }
}

/// Ported from src/widgets/__tests__/SpendLimitUsage.test.ts and
/// SpendLimitAmount.test.ts, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(widget: &SpendLimit, options: &str, limit: &str) -> Option<String> {
        let item = format!(r#"{{"type":"spend-limit"{options}}}"#);
        let item = serde_json::from_str(&item).unwrap();
        let status = format!(r#"{{"rate_limits":{{"spend_limit":{limit}}}}}"#);
        render_widget(widget, &item, &status, &FakeSystem::new([]))
    }

    #[test]
    fn renders_the_used_share() {
        for (options, percent, expected) in [
            ("", 62.8, "Spend Limit: 62.8%"),
            (r#","rawValue":true"#, 62.8, "62.8%"),
            (
                r#","metadata":{"invert":"true"}"#,
                62.8,
                "Spend Limit: 37.2%",
            ),
            // No cursor, as it is unknown when the limit's period began
            (
                r#","metadata":{"display":"slider","cursor":"true"}"#,
                62.8,
                "Spend Limit: ▓▓▓▓▓▓░░░░ 62.8%",
            ),
            ("", 112.4, "Spend Limit: 100.0%"),
            ("", 0.0, "Spend Limit: 0.0%"),
        ] {
            let limit = format!(r#"{{"used_percentage":{percent}}}"#);
            let rendered = render(&SpendLimit::Usage, options, &limit);
            assert_eq!(rendered.as_deref(), Some(expected));
        }
    }

    #[test]
    fn renders_the_amounts() {
        const LIMIT: &str = r#"{"used_usd":314.12,"limit_usd":500}"#;
        for (options, limit, expected) in [
            ("", LIMIT, "Spend: $314.12 / $500.00"),
            (r#","rawValue":true"#, LIMIT, "$314.12 / $500.00"),
            (
                r#","numberFormat":{"style":"whole"}"#,
                LIMIT,
                "Spend: $314 / $500",
            ),
            (
                "",
                r#"{"used_usd":540.5,"limit_usd":500}"#,
                "Spend: $540.50 / $500.00",
            ),
        ] {
            let rendered = render(&SpendLimit::Amount, options, limit);
            assert_eq!(rendered.as_deref(), Some(expected));
        }
    }

    #[test]
    fn renders_nothing_without_the_values() {
        for limit in ["null", "{}", r#"{"used_usd":1}"#, r#"{"limit_usd":1}"#] {
            assert_eq!(render(&SpendLimit::Usage, "", limit), None);
            assert_eq!(render(&SpendLimit::Amount, "", limit), None);
        }
    }
}
