//! The skills a session used. Claude Code's hooks report them, and a log keeps
//! them for the status line. This port shares the logs with the original.

use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

use serde::Serialize;
use serde_json::Value;

use crate::system::System;
use crate::{js, json, node};

/// A log's entry, in the original's order.
#[derive(Serialize)]
struct Entry<'a> {
    timestamp: String,
    session_id: &'a str,
    skill: &'a str,
    source: &'a str,
}

const BEFORE_TOOL: &str = "PreToolUse";
const PROMPT: &str = "UserPromptSubmit";

/// Whether the input is meant for a hook, though the program wasn't started as
/// one. That happens when the status line's command is wrapped in another, which
/// gets the option instead.
pub fn is_hook_input(input: &str) -> bool {
    // Spares parsing the status twice
    if !input.contains("hook_event_name") && !input.contains("\\u") {
        return false;
    }
    let Ok(input) = json::parse(input) else {
        return false;
    };
    let text = |key| input.get(key).and_then(Value::as_str);
    matches!(text("hook_event_name"), Some(BEFORE_TOOL | PROMPT))
        && text("session_id").is_some_and(|id| !id.is_empty())
}

/// Logs the skill that a hook's input tells of, if any. Claude Code waits for
/// its hooks and shows what they print, so a failure is ignored.
pub fn record(input: &str, system: &dyn System) {
    if let Ok(input) = json::parse(input) {
        let _ = append(&input, system);
    }
}

fn append(input: &Value, system: &dyn System) -> io::Result<()> {
    let text = |key| input.get(key).and_then(Value::as_str);
    let event = text("hook_event_name");
    let skill = match event {
        Some(BEFORE_TOOL) if text("tool_name") == Some("Skill") => input
            .get("tool_input")
            .and_then(|tool_input| tool_input.get("skill")?.as_str())
            .filter(|skill| !skill.is_empty()),
        Some(PROMPT) => text("prompt").and_then(slash_command),
        _ => None,
    };
    let (Some(source), Some(skill), Some(session_id)) = (event, skill, text("session_id")) else {
        return Ok(());
    };
    let Some(path) = log_path(session_id, system) else {
        return Ok(());
    };
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let entry = Entry {
        timestamp: js::to_iso_string(system.now_ms()),
        session_id,
        skill,
        source,
    };
    // Written at once, so that sessions of the same id don't mix their lines
    let line = serde_json::to_string(&entry)? + "\n";
    let mut log = fs::File::options().append(true).create(true).open(path)?;
    log.write_all(line.as_bytes())
}

/// The name of the command that a prompt starts with.
fn slash_command(prompt: &str) -> Option<&str> {
    let command = prompt.strip_prefix('/')?;
    let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-');
    let end = command.find(|c| !is_name(c)).unwrap_or(command.len());
    let (name, rest) = command.split_at(end);
    let is_whole = rest.is_empty() || rest.starts_with(js::is_whitespace);
    (is_whole && !name.is_empty()).then_some(name)
}

/// The session's log. `None` for an id that could lead to another directory.
fn log_path(session_id: &str, system: &dyn System) -> Option<PathBuf> {
    let is_safe = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
    if session_id.is_empty() || !session_id.bytes().all(is_safe) {
        return None;
    }
    let directory = system.cache_dir()?.join("skills");
    Some(directory.join(format!("skills-{session_id}.jsonl")))
}

/// The skills the session used, from the first to the last.
pub fn used(session_id: &str, system: &dyn System) -> Vec<String> {
    let log = log_path(session_id, system).and_then(|path| node::read_text(&path));
    let log = log.unwrap_or_default();
    log.split('\n')
        .filter_map(|line| {
            let entry = json::parse(js::trim(line)).ok()?;
            entry.get("session_id")?.as_str()?;
            Some(entry.get("skill")?.as_str()?.to_owned())
        })
        .collect()
}

/// The cases of src/utils/__tests__/{hook-handler,skills}.test.ts and
/// src/__tests__/ccstatusline-hook-dispatch.test.ts.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::FakeSystem;

    fn recorded(inputs: &[&str]) -> Vec<String> {
        let system = FakeSystem::new([]);
        for input in inputs {
            record(input, &system);
        }
        used("s", &system)
    }

    #[test]
    fn records_skills_and_slash_commands() {
        let skills = recorded(&[
            r#"{"session_id":"s","hook_event_name":"PreToolUse","tool_name":"Skill","tool_input":{"skill":"commit"}}"#,
            r#"{"session_id":"s","hook_event_name":"UserPromptSubmit","prompt":"/plugin:review-pr 42"}"#,
        ]);
        assert_eq!(skills, ["commit", "plugin:review-pr"]);
    }

    #[test]
    fn writes_the_log_as_the_original_does() {
        let system = FakeSystem::new([]);
        let input = r#"{"session_id":"s","hook_event_name":"UserPromptSubmit","prompt":"/x"}"#;
        record(input, &system);
        let path = system.cache_dir().unwrap().join("skills/skills-s.jsonl");
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            "{\"timestamp\":\"1970-01-01T00:00:01.000Z\",\"session_id\":\"s\",\"skill\":\"x\",\"source\":\"UserPromptSubmit\"}\n"
        );
    }

    #[test]
    fn records_nothing_else() {
        let system = FakeSystem::new([]);
        for input in [
            "",
            "{ invalid",
            "null",
            r#"{"hook_event_name":"UserPromptSubmit","prompt":"/x"}"#,
            r#"{"session_id":"s","hook_event_name":"PreToolUse","tool_name":"Bash"}"#,
            r#"{"session_id":"s","hook_event_name":"PreToolUse","tool_name":"Skill"}"#,
            r#"{"session_id":"s","hook_event_name":"UserPromptSubmit","prompt":"x /y"}"#,
            r#"{"session_id":"../../escape","hook_event_name":"UserPromptSubmit","prompt":"/x"}"#,
        ] {
            record(input, &system);
        }
        assert!(!system.cache_dir().unwrap().exists());
    }

    #[test]
    fn finds_the_command_of_a_prompt() {
        for (prompt, expected) in [
            ("/a_b:c-1", Some("a_b:c-1")),
            ("/x\ny", Some("x")),
            ("/x/y", None),
            ("/", None),
            ("/ x", None),
            (" /x", None),
        ] {
            assert_eq!(slash_command(prompt), expected, "{prompt:?}");
        }
    }

    #[test]
    fn tells_a_hook_input_from_a_status() {
        for (input, expected) in [
            (r#"{"hook_event_name":"PreToolUse","session_id":"s"}"#, true),
            (
                r#"{"hook_event_name":"UserPromptSubmit","session_id":"s"}"#,
                true,
            ),
            (r#"{"hook_event_name":"Status","session_id":"s"}"#, false),
            (r#"{"hook_event_name":"PreToolUse","session_id":""}"#, false),
            (r#"{"hook_event_name":"PreToolUse"}"#, false),
            (r#"{"session_id":"s"}"#, false),
            ("hook_event_name", false),
        ] {
            assert_eq!(is_hook_input(input), expected, "{input}");
        }
    }

    #[test]
    fn skips_broken_lines() {
        let system = FakeSystem::new([]);
        let directory = system.cache_dir().unwrap().join("skills");
        fs::create_dir_all(&directory).unwrap();
        let log = "\n{ x\n{\"skill\":\"a\",\"session_id\":\"s\"}\r\nnull\n{\"skill\":\"b\"}\n{\"skill\":5,\"session_id\":\"s\"}\n{\"skill\":\"c\",\"session_id\":\"s\"}";
        fs::write(directory.join("skills-s.jsonl"), log).unwrap();
        assert_eq!(used("s", &system), ["a", "c"]);
        assert!(used("other", &system).is_empty());
        assert!(used("x/../skills-s", &system).is_empty());
    }
}
