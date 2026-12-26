//! The skills the session used.

use super::{Widget, is_hidden};
use crate::context::Context;
use crate::settings::WidgetItem;
use crate::{js, skills};

pub struct Skills;

impl Widget for Skills {
    fn default_color(&self) -> &'static str {
        "magenta"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let session_id = context.status.session_id.as_deref();
        let used = session_id.map_or_else(Vec::new, |id| skills::used(id, context.system));
        render(item, &used)
    }

    fn preview(&self, item: &WidgetItem, _context: &Context) -> Option<String> {
        let used = ["review-pr", "commit", "review-pr", "review-pr", "commit"];
        render(item, &used.map(str::to_owned))
    }
}

fn render(item: &WidgetItem, used: &[String]) -> Option<String> {
    let mode = item.metadata.get("mode").map(String::as_str);
    let (label, text) = match mode {
        Some("count") => (
            "Skills: ",
            (!used.is_empty()).then(|| used.len().to_string()),
        ),
        Some("list") => ("Skills: ", list(used, limit(item))),
        _ => (
            "Skill: ",
            used.last().filter(|skill| !skill.is_empty()).cloned(),
        ),
    };
    if text.is_none() && is_hidden(item, "empty") {
        return None;
    }
    let none = if mode == Some("count") { "0" } else { "none" };
    let text = text.unwrap_or_else(|| none.to_owned());
    // The original doesn't let this label be replaced
    Some(if item.raw_value {
        text
    } else {
        format!("{label}{text}")
    })
}

/// How many skills to list, if there is a limit.
fn limit(item: &WidgetItem) -> Option<usize> {
    let limit = js::parse_int(item.metadata.get("listLimit")?)?;
    usize::try_from(limit).ok().filter(|limit| *limit > 0)
}

/// Each skill once, from the one used last.
fn list(used: &[String], limit: Option<usize>) -> Option<String> {
    let mut unique: Vec<&str> = Vec::new();
    for skill in used.iter().rev() {
        if !skill.is_empty() && !unique.contains(&skill.as_str()) {
            unique.push(skill);
        }
    }
    unique.truncate(limit.unwrap_or(usize::MAX));
    (!unique.is_empty()).then(|| unique.join(", "))
}

/// Ported from src/widgets/__tests__/Skills.test.ts, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;

    fn text(options: &str, used: &[&str]) -> Option<String> {
        let item = serde_json::from_str(&format!(r#"{{"type":"skills"{options}}}"#)).unwrap();
        let used: Vec<_> = used.iter().map(|skill| (*skill).to_owned()).collect();
        render(&item, &used)
    }

    #[test]
    fn renders_the_last_the_count_and_the_list() {
        for (metadata, expected, raw, empty) in [
            ("", "Skill: a", "a", "Skill: none"),
            (r#""mode":"count""#, "Skills: 3", "3", "Skills: 0"),
            (r#""mode":"list""#, "Skills: a, b", "a, b", "Skills: none"),
            (
                r#""mode":"list","listLimit":"1""#,
                "Skills: a",
                "a",
                "Skills: none",
            ),
            (
                r#""mode":"list","listLimit":"-1""#,
                "Skills: a, b",
                "a, b",
                "Skills: none",
            ),
        ] {
            const USED: &[&str] = &["a", "b", "a"];
            let options = format!(r#","metadata":{{{metadata}}}"#);
            assert_eq!(text(&options, USED).as_deref(), Some(expected));
            assert_eq!(text(&options, &[]).as_deref(), Some(empty));
            let raw_options = format!(r#"{options},"rawValue":true"#);
            assert_eq!(text(&raw_options, USED).as_deref(), Some(raw));
            let hide = if metadata.is_empty() { "" } else { "," };
            let hiding = format!(r#","metadata":{{{metadata}{hide}"hide":"empty"}}"#);
            assert_eq!(text(&hiding, &[]), None);
            assert_eq!(text(&hiding, USED).as_deref(), Some(expected));
        }
    }
}
