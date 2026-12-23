use super::{Widget, is_flag_enabled, is_hidden, raw_or_labeled, usage_bar, usage_time};
use crate::blocks;
use crate::context::Context;
use crate::number_format::NumberFormat;
use crate::settings::WidgetItem;
use crate::usage::SESSION_MS;

/// The time since the session limit's five hours began.
pub struct BlockTimer;

impl Widget for BlockTimer {
    fn default_color(&self) -> &'static str {
        "yellow"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let elapsed_ms = elapsed_ms(context);
        if elapsed_ms.is_none() && is_hidden(item, "no-data") {
            return None;
        }
        if usage_bar::is_shown(item) {
            let percent = elapsed_ms.map_or(0.0, |ms| {
                let elapsed_percent = ms / SESSION_MS * 100.0;
                if is_flag_enabled(item, "invert") {
                    100.0 - elapsed_percent
                } else {
                    elapsed_percent
                }
            });
            let format = NumberFormat::for_percents(item, context.settings);
            let bar = usage_bar::render(item, percent, format, None);
            return Some(raw_or_labeled(item, "Block ", &bar));
        }
        let is_compact = is_flag_enabled(item, "compact");
        let value = match elapsed_ms {
            Some(ms) => usage_time::format_duration(ms, is_compact, true),
            None if is_compact => "0h".to_owned(),
            None => "0hr 0m".to_owned(),
        };
        Some(raw_or_labeled(item, "Block: ", &value))
    }
}

fn elapsed_ms(context: &Context) -> Option<f64> {
    let resets_at_ms = context.usage?.limits.session.resets_at_ms;
    let start_ms = match resets_at_ms.filter(|ms| !ms.is_nan()) {
        Some(ms) => ms - SESSION_MS,
        None => blocks::current_start_ms(context.system)?,
    };
    Some((context.system.now_ms() - start_ms).clamp(0.0, SESSION_MS))
}

/// Ported from src/widgets/__tests__/BlockTimer.test.ts, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::System;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(options: &str, status: &str) -> Option<String> {
        let item = format!(r#"{{"type":"block-timer"{options}}}"#);
        let item = serde_json::from_str(&item).unwrap();
        render_widget(&BlockTimer, &item, status, &FakeSystem::new([]))
    }

    fn render_after(options: &str, elapsed_minutes: f64) -> Option<String> {
        let now = FakeSystem::new([]).now_ms() / 1000.0;
        let resets_at = now + (300.0 - elapsed_minutes) * 60.0;
        let status = format!(r#"{{"rate_limits":{{"five_hour":{{"resets_at":{resets_at}}}}}}}"#);
        render(options, &status)
    }

    #[test]
    fn renders_the_elapsed_time() {
        for (options, minutes, expected) in [
            ("", 225.0, "Block: 3hr 45m"),
            (r#","rawValue":true"#, 120.0, "2hr"),
            (r#","metadata":{"compact":"true"}"#, 225.0, "Block: 3h45m"),
            ("", 0.0, "Block: 0m"),
            ("", -60.0, "Block: 0m"),
            ("", 999.0, "Block: 5hr"),
            (
                r#","metadata":{"display":"progress-short","invert":"true"}"#,
                225.0,
                "Block [████░░░░░░░░░░░░] 25.0%",
            ),
            (
                r#","metadata":{"display":"progress"}"#,
                221.7,
                "Block [████████████████████████░░░░░░░░] 73.9%",
            ),
            (
                r#","metadata":{"display":"slider"}"#,
                150.0,
                "Block ▓▓▓▓▓░░░░░ 50.0%",
            ),
            (
                r#","metadata":{"display":"slider","cursor":"true"}"#,
                150.0,
                "Block ▓▓▓▓▓░░░░░ 50.0%",
            ),
            (
                r#","metadata":{"display":"slider-only"}"#,
                150.0,
                "Block ▓▓▓▓▓░░░░░",
            ),
            (
                r#","metadata":{"display":"slider","invert":"true"}"#,
                240.0,
                "Block ▓▓░░░░░░░░ 20.0%",
            ),
        ] {
            assert_eq!(render_after(options, minutes).as_deref(), Some(expected));
        }
    }

    #[test]
    fn renders_or_hides_the_lack_of_a_block() {
        for (options, expected) in [
            ("", Some("Block: 0hr 0m")),
            (r#","metadata":{"compact":"true"}"#, Some("Block: 0h")),
            (
                r#","metadata":{"display":"slider","invert":"true"}"#,
                Some("Block ░░░░░░░░░░ 0.0%"),
            ),
            (
                r#","metadata":{"display":"slider"},"numberFormat":{"style":"whole"}"#,
                Some("Block ░░░░░░░░░░ 0%"),
            ),
            (r#","metadata":{"hide":"no-data"}"#, None),
            (
                r#","metadata":{"display":"progress","hide":"no-data"}"#,
                None,
            ),
        ] {
            assert_eq!(render(options, "{}").as_deref(), expected, "{options}");
        }
    }
}
