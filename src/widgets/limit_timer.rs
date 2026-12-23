use super::{Widget, is_flag_enabled, raw_or_labeled, usage_time};
use crate::context::Context;
use crate::settings::WidgetItem;
use crate::usage::{WEEK_MS, Window};

/// The first day says too little about the week's pace.
const MIN_ELAPSED_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;

/// Shown for less too, as the limit isn't reached yet.
const MIN_SHOWN_MS: f64 = 60.0 * 1000.0;

/// The time until a usage limit is reached at the current pace, if that comes
/// before its reset.
pub struct LimitTimer {
    label: &'static str,
    window: Window,
}

pub static SESSION: LimitTimer = LimitTimer {
    label: "Limit in: ",
    window: Window::Session,
};

pub static WEEKLY: LimitTimer = LimitTimer {
    label: "Weekly limit in: ",
    window: Window::Weekly,
};

pub static FABLE_WEEKLY: LimitTimer = LimitTimer {
    label: "Fable limit in: ",
    window: Window::Fable,
};

impl Widget for LimitTimer {
    fn default_color(&self) -> &'static str {
        "red"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let usage = context.usage?;
        let limit_in_ms = match self.window {
            Window::Session => usage.forecast?.limit_in_ms?,
            _ => ms_until_weekly_limit(
                usage.limits.get(self.window).used_percent?,
                context.system.now_ms(),
                usage.limits.resets_at_ms(self.window)?,
            )?,
        };
        let is_compact = is_flag_enabled(item, "compact");
        let time = usage_time::format_duration(limit_in_ms.max(MIN_SHOWN_MS), is_compact, true);
        Some(raw_or_labeled(item, self.label, &time))
    }
}

/// At the average pace since the week began.
fn ms_until_weekly_limit(used_percent: f64, now_ms: f64, resets_at_ms: f64) -> Option<f64> {
    let left_ms = resets_at_ms - now_ms;
    let elapsed_ms = now_ms - (resets_at_ms - WEEK_MS);
    let is_measurable =
        left_ms > 0.0 && elapsed_ms >= MIN_ELAPSED_MS && used_percent > 0.0 && used_percent < 100.0;
    let limit_in_ms = (100.0 - used_percent) * elapsed_ms / used_percent;
    (is_measurable && limit_in_ms < left_ms).then_some(limit_in_ms)
}

/// Ported from src/widgets/__tests__/WeeklyLimitTimer.test.ts, except the TUI,
/// and src/utils/__tests__/weekly-limit.test.ts.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::System;
    use crate::test_support::{FakeSystem, render_widget};

    const DAY_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;

    #[test]
    fn renders_the_time_until_the_limit() {
        let system = FakeSystem::new([]);
        let resets_at = (system.now_ms() + 2.0 * DAY_MS) / 1000.0;
        for (options, percent, expected) in [
            // 72% in 5 days, so the other 28% take 46 hours and 40 minutes
            ("", "72", Some("Weekly limit in: 1d 22hr 40m")),
            (
                r#","metadata":{"compact":"true"}"#,
                "72",
                Some("Weekly limit in: 1d22h40m"),
            ),
            (r#","rawValue":true"#, "72", Some("1d 22hr 40m")),
            (r#","metadata":{"label":"L "}"#, "72", Some("L 1d 22hr 40m")),
            ("", "99.9999", Some("Weekly limit in: 1m")),
            ("", "50", None),
        ] {
            let status = format!(
                r#"{{"rate_limits":{{"seven_day":{{"used_percentage":{percent},"resets_at":{resets_at}}}}}}}"#
            );
            let item = format!(r#"{{"type":"weekly-limit-timer"{options}}}"#);
            let item = serde_json::from_str(&item).unwrap();
            let rendered = render_widget(&WEEKLY, &item, &status, &system);
            assert_eq!(rendered.as_deref(), expected, "{options} {percent}");
        }
    }

    #[test]
    fn renders_nothing_without_a_limit() {
        let item = serde_json::from_str(r#"{"type":"weekly-limit-timer"}"#).unwrap();
        for widget in [&WEEKLY, &FABLE_WEEKLY] {
            let rendered = render_widget(widget, &item, "{}", &FakeSystem::new([]));
            assert_eq!(rendered, None);
        }
    }

    #[test]
    fn finds_the_limit_only_before_the_reset() {
        for (percent, left_ms, expected) in [
            (80.0, 2.0 * DAY_MS, Some(1.25 * DAY_MS)),
            // Reached with the reset
            (75.0, 1.75 * DAY_MS, None),
            (0.0, 2.0 * DAY_MS, None),
            (-1.0, 2.0 * DAY_MS, None),
            (100.0, 2.0 * DAY_MS, None),
            (50.0, 6.0 * DAY_MS, Some(DAY_MS)),
            (50.0, 6.0 * DAY_MS + 1.0, None),
            (99.0, 0.0, None),
            (99.0, f64::NAN, None),
        ] {
            let found = ms_until_weekly_limit(percent, 0.0, left_ms);
            assert_eq!(found, expected, "{percent} {left_ms}");
        }
    }
}
