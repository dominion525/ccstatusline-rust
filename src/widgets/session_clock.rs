use std::path::Path;

use super::{Widget, is_hidden, raw_or_labeled};
use crate::context::Context;
use crate::settings::WidgetItem;
use crate::transcript;

/// How long the session has lasted.
pub struct SessionClock;

impl Widget for SessionClock {
    fn default_color(&self) -> &'static str {
        "yellow"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let duration_ms = context.status.total_duration_ms().or_else(|| {
            let path = context.status.transcript_path.as_deref()?;
            transcript::duration_ms(Path::new(path))
        });
        let minutes = duration_ms.map_or(0.0, |ms| (ms / 60_000.0).floor());
        if minutes < 1.0 && is_hidden(item, "zero") {
            return None;
        }
        let value = match duration_ms {
            None => "0m".to_owned(),
            Some(_) if minutes < 1.0 => "<1m".to_owned(),
            Some(_) => match ((minutes / 60.0).floor(), minutes % 60.0) {
                (0.0, minutes) => format!("{minutes}m"),
                (hours, 0.0) => format!("{hours}hr"),
                (hours, minutes) => format!("{hours}hr {minutes}m"),
            },
        };
        Some(raw_or_labeled(item, "Session: ", &value))
    }
}

/// Ported from src/widgets/__tests__/SessionClock.test.ts.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::System;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(options: &str, status: &str) -> Option<String> {
        let item = format!(r#"{{"type":"session-clock"{options}}}"#);
        let item = serde_json::from_str(&item).unwrap();
        render_widget(&SessionClock, &item, status, &FakeSystem::new([]))
    }

    const HIDE: &str = r#","metadata":{"hide":"zero"}"#;

    #[test]
    fn renders_the_duration_in_the_status() {
        const MINUTE: u32 = 60_000;
        for (options, ms, expected) in [
            ("", 135 * MINUTE, Some("Session: 2hr 15m")),
            ("", 120 * MINUTE, Some("Session: 2hr")),
            ("", 1500 * MINUTE, Some("Session: 25hr")),
            ("", MINUTE, Some("Session: 1m")),
            ("", MINUTE - 1, Some("Session: <1m")),
            (r#","rawValue":true"#, MINUTE / 2, Some("<1m")),
            (HIDE, MINUTE - 1, None),
            (HIDE, MINUTE, Some("Session: 1m")),
        ] {
            let status = format!(r#"{{"cost":{{"total_duration_ms":{ms}}}}}"#);
            assert_eq!(render(options, &status).as_deref(), expected);
        }
    }

    #[test]
    fn renders_zero_without_a_duration() {
        for status in ["{}", r#"{"cost":{"total_duration_ms":-1}}"#] {
            assert_eq!(render("", status).as_deref(), Some("Session: 0m"));
            assert_eq!(render(HIDE, status), None);
        }
    }

    #[test]
    fn falls_back_on_the_transcript() {
        let system = FakeSystem::new([]);
        let path = system.home_dir().unwrap().join("transcript.jsonl");
        let at = |time: &str| format!(r#"{{"timestamp":"2026-01-01T{time}Z"}}"#);
        let status = serde_json::json!({ "transcript_path": path }).to_string();
        for (end, expected) in [
            ("13:20:00", "Session: 3hr 20m"),
            ("10:00:59", "Session: <1m"),
        ] {
            std::fs::write(&path, format!("{}\n{}", at("10:00:00"), at(end))).unwrap();
            let item = serde_json::from_str(r#"{"type":"session-clock"}"#).unwrap();
            let rendered = render_widget(&SessionClock, &item, &status, &system);
            assert_eq!(rendered.as_deref(), Some(expected));
        }
    }
}
