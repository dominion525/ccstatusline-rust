//! Whether Claude is up.

use super::{Widget, is_flag_enabled, raw_or_labeled};
use crate::color::{self, ColorLevel};
use crate::context::Context;
use crate::hyperlink;
use crate::service_status::{Impact, PAGE_URL};
use crate::settings::WidgetItem;

pub struct ClaudeStatus;

pub fn shows_history(item: &WidgetItem) -> bool {
    is_flag_enabled(item, "history")
}

impl Widget for ClaudeStatus {
    fn default_color(&self) -> &'static str {
        "green"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let status = context.service_status.as_ref();
        let indicator = status.and_then(|status| status.indicator.as_deref());
        let word = match indicator {
            Some("none") => "ok",
            Some(indicator) => indicator,
            None => "?",
        };
        let mut text = raw_or_labeled(item, "Claude: ", word);
        if shows_history(item) {
            let level = context.settings.color_level;
            text = colorize(&text, indicator_color(indicator, level), level);
            if let Some(status) = status.filter(|_| indicator.is_some()) {
                text.push(' ');
                for impact in status.history(context.system.now_ms()) {
                    text += &colorize("▮", impact_color(impact, level), level);
                }
            }
        }
        Some(if is_flag_enabled(item, "linkToStatusPage") {
            hyperlink::render(PAGE_URL, &text)
        } else {
            text
        })
    }

    fn has_own_colors(&self, item: &WidgetItem) -> bool {
        shows_history(item)
    }
}

fn indicator_color(indicator: Option<&str>, level: ColorLevel) -> &'static str {
    let impact = match indicator {
        Some("none") => None,
        Some("minor") => Some(Impact::Minor),
        Some("major") => Some(Impact::Major),
        Some("critical") => Some(Impact::Critical),
        Some("maintenance") => return "cyan",
        _ => return "brightBlack",
    };
    impact_color(impact, level)
}

fn impact_color(impact: Option<Impact>, level: ColorLevel) -> &'static str {
    match impact {
        None => "green",
        Some(Impact::Minor) => "yellow",
        // The basic colors have no orange
        Some(Impact::Major) => match level {
            ColorLevel::Truecolor => "hex:ff8700",
            ColorLevel::Ansi256 => "ansi256:208",
            _ => "red",
        },
        Some(Impact::Critical) if level.is_basic() => "brightRed",
        Some(Impact::Critical) => "red",
    }
}

fn colorize(text: &str, color: &str, level: ColorLevel) -> String {
    match color::ansi_code(color, level, false) {
        code if code.is_empty() => text.to_owned(),
        code => format!("{code}{text}\x1b[39m"),
    }
}

/// Ported from src/widgets/__tests__/ClaudeStatus.test.ts, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(indicator: Option<&str>, options: &str) -> String {
        let system = FakeSystem::new([]);
        system.set_now(172_800_000.0);
        match indicator {
            Some(indicator) => {
                let body = format!(r#"{{"status":{{"indicator":"{indicator}"}}}}"#);
                system.reply(200, None, &body);
            }
            None => system.fail_request(),
        }
        if options.contains("history") {
            // From 13 to 8 hours ago, and since 4 hours ago
            let incidents = r#"{"incidents":[{"impact":"minor","started_at":"1970-01-02T11:00:00Z","resolved_at":"1970-01-02T16:00:00Z"},{"impact":"major","started_at":"1970-01-02T20:00:00Z"}]}"#;
            system.reply(200, None, incidents);
        }
        let item = format!(r#"{{"type":"claude-status"{options}}}"#);
        let item = serde_json::from_str(&item).unwrap();
        render_widget(&ClaudeStatus, &item, "{}", &system).unwrap()
    }

    #[test]
    fn names_the_status() {
        for (indicator, expected) in [
            (Some("none"), "Claude: ok"),
            (Some("minor"), "Claude: minor"),
            (Some("maintenance"), "Claude: maintenance"),
            (Some("strange"), "Claude: strange"),
            (None, "Claude: ?"),
        ] {
            assert_eq!(render(indicator, ""), expected);
        }
        assert_eq!(render(Some("major"), r#","rawValue":true"#), "major");
    }

    #[test]
    fn draws_the_history_in_its_own_colors() {
        let bars = |code: &str, count| format!("\x1b[38;5;{code}m▮\x1b[39m").repeat(count);
        let expected = format!(
            "\x1b[38;5;70mClaude: ok\x1b[39m {}{}{}",
            bars("70", 5),
            bars("178", 2),
            bars("208", 1)
        );
        let history = r#","metadata":{"history":"true"}"#;
        assert_eq!(render(Some("none"), history), expected);
        assert_eq!(render(None, history), "\x1b[38;5;59mClaude: ?\x1b[39m");
        let linked = r#","metadata":{"history":"true","linkToStatusPage":"true"}"#;
        assert_eq!(
            render(Some("none"), linked),
            format!("\x1b]8;;https://status.claude.com\x1b\\{expected}\x1b]8;;\x1b\\")
        );
    }
}
