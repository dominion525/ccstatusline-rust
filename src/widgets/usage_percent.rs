use super::usage_time::Progress;
use super::{Widget, is_flag_enabled, is_hidden, raw_or_labeled, usage_bar};
use crate::context::Context;
use crate::number_format::NumberFormat;
use crate::settings::WidgetItem;
use crate::usage::{self, Window};

/// The used share of one usage limit.
pub struct UsagePercent {
    label: &'static str,
    window: Window,
}

pub static SESSION: UsagePercent = UsagePercent {
    label: "5h: ",
    window: Window::Session,
};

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
        if self.window == Window::Session
            && is_hidden(item, "at-limit")
            && is_at_session_limit(context)
        {
            return None;
        }
        let usage = context.usage?;
        let Some(used_percent) = usage.limits.get(self.window).used_percent else {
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
        // Finding when the session began can mean reading transcripts
        let cursor = (usage_bar::is_shown(item) && usage::shows_cursor(item))
            .then(|| Progress::of(self.window, context))
            .flatten();
        let value = usage_bar::render(
            item,
            direct(used_percent.clamp(0.0, 100.0)),
            NumberFormat::for_percents(item, context.settings),
            cursor.map(|progress| direct(progress.elapsed_percent())),
        );
        Some(raw_or_labeled(item, self.label, &value))
    }
}

/// Whether the session's limit is reached. The percent shown can be older.
pub fn is_at_session_limit(context: &Context) -> bool {
    let reported = || context.status.session_limit()?.used_percentage();
    context
        .usage
        .and_then(|usage| usage.api_session_percent)
        .or_else(reported)
        .is_some_and(|percent| percent >= 100.0)
}

/// Ported from src/widgets/__tests__/WeeklyUsage.test.ts, SessionUsage.test.ts and the suite it shares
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
    fn swaps_with_the_reset_timer_at_the_session_limit() {
        for (percent, expected) in [
            (60.0, [Some("5h: 60.0%"), None]),
            (99.7, [Some("5h: 99.7%"), None]),
            (100.0, [None, Some("Reset: 1hr")]),
            (100.4, [None, Some("Reset: 1hr")]),
        ] {
            let system = FakeSystem::new([]);
            let resets_at = system.now_ms() / 1000.0 + 3600.0;
            let status = format!(
                r#"{{"rate_limits":{{"five_hour":{{"used_percentage":{percent},"resets_at":{resets_at}}}}}}}"#
            );
            let items = [
                ("session-usage", "at-limit"),
                ("reset-timer", "under-limit"),
            ];
            let shown = items.map(|(kind, hide)| {
                let item = format!(r#"{{"type":"{kind}","metadata":{{"hide":"{hide}"}}}}"#);
                let item = serde_json::from_str(&item).unwrap();
                render_widget(crate::widgets::get(kind).unwrap(), &item, &status, &system)
            });
            assert_eq!(shown.each_ref().map(Option::as_deref), expected);
        }
    }

    #[test]
    fn keeps_the_percent_within_bounds() {
        assert_eq!(render("", 120.0).as_deref(), Some("Weekly: 100.0%"));
        assert_eq!(render("", -5.0).as_deref(), Some("Weekly: 0.0%"));
    }
}
