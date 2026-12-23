use super::{Widget, is_flag_enabled, is_hidden, raw_or_labeled, usage_bar};
use crate::context::Context;
use crate::js;
use crate::number_format::{NumberFormat, format_currency};
use crate::settings::WidgetItem;
use crate::usage::{ExtraUsage, Usage};

const DAY_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;

/// The spending beyond the plan's limits this month.
pub enum ExtraUsageWidget {
    Used,
    /// What was spent since the day began.
    Today,
    Remaining,
    Limit,
    /// The used share of the limit.
    Utilization,
    /// What remains for each day left in the month.
    DailyBudget,
}

impl Widget for ExtraUsageWidget {
    fn default_color(&self) -> &'static str {
        "green"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let label = match self {
            ExtraUsageWidget::Used => "Overage Used: ",
            ExtraUsageWidget::Today => "Overage Today: ",
            ExtraUsageWidget::Remaining => "Overage Left: ",
            ExtraUsageWidget::Limit => "Overage Limit: ",
            ExtraUsageWidget::Utilization => "Overage: ",
            ExtraUsageWidget::DailyBudget => "Daily Budget: ",
        };
        let usage = context.usage?;
        let extra = usage.limits.extra;
        let value = match extra.is_enabled {
            Some(false) if is_hidden(item, "disabled") => return None,
            Some(false) => Some("n/a".to_owned()),
            // Not known yet, which is no error
            Some(true) if matches!(self, ExtraUsageWidget::Today) && extra.used_cents.is_some() => {
                Some(self.value(item, context, &usage)?)
            }
            Some(true) => self.value(item, context, &usage),
            None => None,
        };
        if let Some(value) = value {
            return Some(raw_or_labeled(item, label, &value));
        }
        let error = usage.error.filter(|_| !is_hidden(item, "no-data"));
        error.map(|error| error.message().to_owned())
    }
}

impl ExtraUsageWidget {
    fn value(&self, item: &WidgetItem, context: &Context, usage: &Usage) -> Option<String> {
        let extra = &usage.limits.extra;
        let dollars = match self {
            ExtraUsageWidget::Used => extra.used_cents? / 100.0,
            ExtraUsageWidget::Today => usage.spent_today_cents? / 100.0,
            ExtraUsageWidget::Remaining => {
                (extra.limit_cents? / 100.0 - extra.used_cents? / 100.0).max(0.0)
            }
            ExtraUsageWidget::Limit => match extra.limit_cents {
                Some(cents) => cents / 100.0,
                None => return Some("none".to_owned()),
            },
            ExtraUsageWidget::Utilization => {
                let format = NumberFormat::for_percents(item, context.settings);
                return Some(usage_bar::render_used(
                    item,
                    utilization(extra)?,
                    format,
                    None,
                ));
            }
            ExtraUsageWidget::DailyBudget => {
                let cents = (extra.limit_cents? - extra.used_cents?).max(0.0);
                let is_weekdays_only = is_flag_enabled(item, "weekdaysOnly");
                cents / 100.0 / days_left(context.system.now_ms(), is_weekdays_only) as f64
            }
        };
        let format = NumberFormat::for_costs(item, context.settings);
        Some(format_currency(dollars, extra.currency, format))
    }
}

fn utilization(extra: &ExtraUsage) -> Option<f64> {
    extra.utilization.or_else(|| {
        let limit = extra.limit_cents.filter(|&cents| cents > 0.0)?;
        Some(extra.used_cents? / limit * 100.0)
    })
}

/// The days left in the month, in UTC as the limit is. Today is one of them
/// even on a weekend, as it can be spent on.
fn days_left(now_ms: f64, is_weekdays_only: bool) -> usize {
    let today = (now_ms / DAY_MS).floor() as i64;
    // The epoch was a Thursday
    let is_weekend = |day: i64| matches!((day + 4).rem_euclid(7), 0 | 6);
    let days = (today + 1..).take_while(|&day| js::civil_date(day).2 != 1);
    1 + days
        .filter(|&day| !is_weekdays_only || !is_weekend(day))
        .count()
}

/// Ported from the tests of the original's ExtraUsage widgets, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::System;
    use crate::test_support::{FakeSystem, render_widget};
    use crate::widgets;

    /// Renders with that in the usage cache, on Monday 5 October 2026.
    fn render(kind: &str, options: &str, cache: &str) -> Option<String> {
        let system = FakeSystem::new([]);
        system.set_now(js::parse_date("2026-10-05T15:00:00Z").unwrap());
        let config = system.home_dir().unwrap().join(".claude");
        let name = crate::node::sha256_hex(config.to_str().unwrap(), 16);
        let directory = system.cache_dir().unwrap();
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(directory.join(format!("usage-{name}.json")), cache).unwrap();
        let item = format!(r#"{{"type":"extra-usage-{kind}"{options}}}"#);
        let item: WidgetItem = serde_json::from_str(&item).unwrap();
        render_widget(widgets::get(&item.kind).unwrap(), &item, "{}", &system)
    }

    const KINDS: [&str; 5] = ["used", "remaining", "limit", "utilization", "daily-budget"];

    #[test]
    fn renders_each_amount() {
        const CACHE: &str =
            r#"{"extraUsageEnabled":true,"extraUsageLimit":50000,"extraUsageUsed":12345}"#;
        for (kind, options, expected) in [
            ("used", "", "Overage Used: $123.45"),
            ("used", r#","rawValue":true"#, "$123.45"),
            ("remaining", "", "Overage Left: $376.55"),
            ("limit", "", "Overage Limit: $500.00"),
            (
                "limit",
                r#","numberFormat":{"style":"compact"}"#,
                "Overage Limit: $500",
            ),
            ("utilization", "", "Overage: 24.7%"),
            (
                "utilization",
                r#","metadata":{"invert":"true"}"#,
                "Overage: 75.3%",
            ),
            (
                "utilization",
                r#","metadata":{"display":"slider"}"#,
                "Overage: ▓▓░░░░░░░░ 24.7%",
            ),
            // Over 27 days, 20 of them weekdays
            ("daily-budget", "", "Daily Budget: $13.95"),
            (
                "daily-budget",
                r#","metadata":{"weekdaysOnly":"true"}"#,
                "Daily Budget: $18.83",
            ),
        ] {
            let rendered = render(kind, options, CACHE);
            assert_eq!(rendered.as_deref(), Some(expected), "{kind} {options}");
        }
    }

    #[test]
    fn renders_nothing_left_once_the_limit_is_used_up() {
        const CACHE: &str =
            r#"{"extraUsageEnabled":true,"extraUsageLimit":50000,"extraUsageUsed":52000}"#;
        for (kind, expected) in [
            ("remaining", "Overage Left: $0.00"),
            ("daily-budget", "Daily Budget: $0.00"),
            ("utilization", "Overage: 100.0%"),
        ] {
            assert_eq!(render(kind, "", CACHE).as_deref(), Some(expected));
        }
    }

    #[test]
    fn renders_what_is_known_without_a_limit() {
        const CACHE: &str = r#"{"extraUsageEnabled":true,"extraUsageUsed":542}"#;
        for (kind, expected) in [
            ("used", Some("Overage Used: $5.42")),
            ("remaining", None),
            ("limit", Some("Overage Limit: none")),
            ("utilization", None),
            ("daily-budget", None),
        ] {
            assert_eq!(render(kind, "", CACHE).as_deref(), expected, "{kind}");
        }
    }

    #[test]
    fn renders_or_hides_that_extra_usage_is_off_or_unknown() {
        for kind in KINDS {
            const OFF: &str = r#"{"extraUsageEnabled":false}"#;
            assert!(render(kind, "", OFF).unwrap().ends_with(": n/a"));
            let hide = r#","metadata":{"hide":"disabled"}"#;
            assert_eq!(render(kind, hide, OFF), None);
            let unknown = r#"{"weeklyUsage":1}"#;
            let shown = render(kind, "", unknown);
            assert_eq!(shown.as_deref(), Some("[No credentials]"));
            let hide = r#","metadata":{"hide":"no-data"}"#;
            assert_eq!(render(kind, hide, unknown), None);
        }
    }

    #[test]
    fn counts_the_days_left_in_the_month() {
        for (date, all, weekdays) in [
            ("2026-10-05T15:00:00Z", 27, 20),
            ("2026-10-31T23:59:59Z", 1, 1),
            // A Saturday, then the last day, a Sunday
            ("2026-05-30T00:00:00Z", 2, 1),
            ("2026-12-01T00:00:00Z", 31, 23),
            ("2028-02-01T00:00:00Z", 29, 21),
        ] {
            let now_ms = js::parse_date(date).unwrap();
            let counted = [days_left(now_ms, false), days_left(now_ms, true)];
            assert_eq!(counted, [all, weekdays], "{date}");
        }
    }
}
