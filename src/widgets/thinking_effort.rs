//! How much Claude thinks before it answers.

use super::{Widget, is_flag_enabled, raw_or_labeled};
use crate::color::{ColorLevel, ansi_code};
use crate::context::Context;
use crate::settings::WidgetItem;
use crate::{claude_settings, transcript};

pub const DEFAULT_COLOR: &str = "magenta";
pub const LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

pub struct ThinkingEffort;

impl Widget for ThinkingEffort {
    fn default_color(&self) -> &'static str {
        DEFAULT_COLOR
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let effort = find_effort(context);
        let level = LEVELS.into_iter().find(|level| effort == *level);
        Some(format(item, &effort, level, context.settings.color_level))
    }

    /// Only the level has its own color.
    fn colors_only_its_runs(&self, item: &WidgetItem) -> bool {
        has_level_colors(item)
    }
}

fn find_effort(context: &Context) -> String {
    let status = context.status;
    let reported = match status.effort_level() {
        Some(None) => return "default".to_owned(),
        Some(Some(level)) => normalize(level),
        None => None,
    };
    let from_transcript = || normalize(&transcript::last_chosen_effort(status.transcript_path()?)?);
    let from_settings = || normalize(&claude_settings::effort_level(context.system)?);
    reported
        .or_else(from_transcript)
        .or_else(from_settings)
        .unwrap_or_else(|| "default".to_owned())
}

/// The effort in lowercase, marked if it isn't a known level. `None` for what
/// doesn't look like one.
fn normalize(effort: &str) -> Option<String> {
    let effort = effort.to_lowercase();
    if LEVELS.contains(&effort.as_str()) {
        return Some(effort);
    }
    let is_letter = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    let looks_right = (2..=20).contains(&effort.len())
        && effort.bytes().all(|byte| is_letter(byte) || byte == b'-')
        && effort.bytes().any(is_letter);
    looks_right.then(|| effort + "?")
}

fn has_level_colors(item: &WidgetItem) -> bool {
    is_flag_enabled(item, "levelColors")
}

/// The effort, colored if it is one of the levels and those have colors.
pub fn format(
    item: &WidgetItem,
    effort: &str,
    level: Option<&str>,
    color_level: ColorLevel,
) -> String {
    let (open, close) = match item.metadata.get("brackets").map(String::as_str) {
        Some("()") => ("(", ")"),
        Some("[]") => ("[", "]"),
        Some("{}") => ("{", "}"),
        Some("<>") => ("<", ">"),
        _ => ("", ""),
    };
    let level = level.filter(|_| has_level_colors(item));
    let code = level.map_or_else(String::new, |level| {
        ansi_code(level_color(item, level, color_level), color_level, false)
    });
    let paint = |text: &str| {
        if text.is_empty() || code.is_empty() {
            text.to_owned()
        } else {
            format!("{code}{text}\x1b[39m")
        }
    };
    let labeled = raw_or_labeled(item, "Thinking: ", &paint(effort));
    if item
        .metadata
        .get("bracketColor")
        .is_some_and(|v| v == "widget")
    {
        format!("{open}{labeled}{close}")
    } else {
        format!("{}{labeled}{}", paint(open), paint(close))
    }
}

pub fn level_color<'a>(item: &'a WidgetItem, level: &str, color_level: ColorLevel) -> &'a str {
    let custom = item.metadata.get(&format!("levelColor.{level}"));
    if let Some(custom) = custom.filter(|color| !color.is_empty()) {
        return custom;
    }
    match level {
        "low" => "brightBlack",
        "medium" => "green",
        "high" => "yellow",
        // The basic colors have no orange
        "xhigh" if color_level.is_basic() => "brightMagenta",
        "xhigh" => "ansi256:208",
        _ => "red",
    }
}

/// Ported from src/widgets/__tests__/ThinkingEffort.test.ts, except the TUI. What
/// the renderer colors is compared with the original in tests/parity.rs.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, TempDir, render_widget};

    fn item(metadata: &[(&str, &str)]) -> WidgetItem {
        let metadata: std::collections::HashMap<_, _> = metadata.iter().copied().collect();
        let item = serde_json::json!({ "type": "thinking-effort", "metadata": metadata });
        serde_json::from_value(item).unwrap()
    }

    /// Renders for a status, the output of a command in the transcript and the
    /// effort in the settings.
    fn render(status: &str, output: &str, setting: &str) -> String {
        let directory = TempDir::new();
        let path = directory.join("transcript.jsonl");
        let content = format!("<local-command-stdout>{output}</local-command-stdout>");
        let record = serde_json::json!({ "message": { "content": content } });
        std::fs::write(&path, record.to_string()).unwrap();
        std::fs::write(directory.join("settings.json"), setting).unwrap();
        let mut system = FakeSystem::new([]);
        system.set_env("CLAUDE_CONFIG_DIR", directory.to_str().unwrap());
        let mut status: serde_json::Value = serde_json::from_str(status).unwrap();
        status["transcript_path"] = path.to_str().unwrap().into();
        render_widget(&ThinkingEffort, &item(&[]), &status.to_string(), &system).unwrap()
    }

    #[test]
    fn looks_in_the_status_the_transcript_and_the_settings() {
        const LOW: &str = "Set effort level to low";
        const MAX: &str = r#"{"effortLevel":"MAX"}"#;
        for (status, output, setting, expected) in [
            (r#"{"effort":{"level":"xhigh"}}"#, LOW, MAX, "xhigh"),
            (
                r#"{"effort":{"level":"Super-Max"}}"#,
                LOW,
                MAX,
                "super-max?",
            ),
            (r#"{"effort":{"level":null}}"#, LOW, MAX, "default"),
            (r#"{"effort":{"level":"!"}}"#, LOW, MAX, "low"),
            (r#"{"effort":{}}"#, LOW, MAX, "low"),
            (r#"{"effort":null}"#, LOW, MAX, "low"),
            ("{}", "Set model to opus", MAX, "max"),
            ("{}", "", r#"{"effortLevel":5}"#, "default"),
            ("{}", "", "{ invalid", "default"),
        ] {
            let text = render(status, output, setting);
            assert_eq!(text, format!("Thinking: {expected}"), "{status} {setting}");
        }
    }

    #[test]
    fn takes_only_what_looks_like_an_effort() {
        assert_eq!(normalize("a1").as_deref(), Some("a1?"));
        assert!(normalize(&"a".repeat(20)).is_some());
        for text in ["", "x", "--", "a b", "é1", &"a".repeat(21)] {
            assert_eq!(normalize(text), None, "{text}");
        }
    }

    #[test]
    fn colors_the_level_and_the_brackets() {
        let render = |metadata: &[(&str, &str)], level, color_level| {
            format(&item(metadata), level, Some(level), color_level)
        };
        let colored = ("levelColors", "true");
        let brackets = ("brackets", "()");
        let level = ColorLevel::Ansi256;
        assert_eq!(render(&[brackets], "high", level), "(Thinking: high)");
        assert_eq!(
            render(&[("brackets", "(]")], "high", level),
            "Thinking: high"
        );
        assert_eq!(
            render(&[colored, brackets], "xhigh", level),
            "\x1b[38;5;208m(\x1b[39mThinking: \x1b[38;5;208mxhigh\x1b[39m\x1b[38;5;208m)\x1b[39m"
        );
        assert_eq!(
            render(
                &[colored, brackets, ("bracketColor", "widget")],
                "xhigh",
                ColorLevel::Ansi16
            ),
            "(Thinking: \x1b[95mxhigh\x1b[39m)"
        );
        assert_eq!(
            render(
                &[colored, ("levelColor.low", "red")],
                "low",
                ColorLevel::Ansi16
            ),
            "Thinking: \x1b[31mlow\x1b[39m"
        );
        assert_eq!(render(&[colored], "max", ColorLevel::None), "Thinking: max");
        let unknown = format(&item(&[colored]), "new?", None, level);
        assert_eq!(unknown, "Thinking: new?");
    }
}
