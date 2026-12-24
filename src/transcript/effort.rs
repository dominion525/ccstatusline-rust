//! What the transcript tells of the thinking effort.

use std::fs::File;
use std::io;
use std::path::Path;

use serde_json::Value;

use super::{ESCAPE, ReverseLines, has_any};
use crate::{js, json, terminal};

/// How the outputs of `/effort` and `/model` start.
const SET_EFFORT: &str = "<local-command-stdout>Set effort level to ";
const SET_MODEL: &str = "<local-command-stdout>Set model to ";

/// The effort that the user chose last with `/effort` or `/model`, as Claude Code
/// wrote it. `None` as well if a model was chosen last without one.
pub fn last_chosen_effort(path: &Path) -> Option<String> {
    find_last_choice(File::open(path).ok()?).ok()?
}

fn find_last_choice(file: impl io::Read + io::Seek) -> io::Result<Option<String>> {
    let is_relevant = has_any(&["Set effort level to ", "Set model to ", ESCAPE]);
    let mut lines = ReverseLines::new(file)?;
    while let Some(line) = lines.next()? {
        if !is_relevant(&line) {
            continue;
        }
        let Ok(record) = json::parse(js::trim(&String::from_utf8_lossy(&line))) else {
            continue;
        };
        let content = record.get("message").and_then(|m| m.get("content"));
        if let Some(choice) = content.and_then(Value::as_str).and_then(parse_choice) {
            return Ok(choice);
        }
    }
    Ok(None)
}

/// The effort in a command's output; `Some(None)` if it chose a model without one.
fn parse_choice(output: &str) -> Option<Option<String>> {
    if !output.contains(SET_EFFORT) && !output.contains(SET_MODEL) {
        return None;
    }
    let output = terminal::strip_sequences(output);
    let output = js::trim(&output);
    if let Some(rest) = output.strip_prefix(SET_EFFORT) {
        return leading_word(rest).map(|effort| Some(effort.to_owned()));
    }
    let model = output.strip_prefix(SET_MODEL)?;
    Some(effort_of_model(model).map(str::to_owned))
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-'
}

/// `^[a-zA-Z0-9-]+\b`
fn leading_word(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    let is_word = |index: usize| {
        let byte = bytes.get(index);
        byte.is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    };
    let length = bytes.iter().take_while(|byte| is_name_byte(**byte)).count();
    let end = (1..=length)
        .rev()
        .find(|end| is_word(end - 1) != is_word(*end))?;
    Some(&text[..end])
}

/// The effort in `<model> with <effort> effort` and the closing tag.
fn effort_of_model(text: &str) -> Option<&str> {
    let text = strip_suffix(text, " effort</local-command-stdout>")?;
    let bytes = text.as_bytes().iter().rev();
    let length = bytes.take_while(|byte| is_name_byte(**byte)).count();
    let (before, effort) = text.split_at(text.len() - length);
    // The model may be missing, which leaves no space of its own
    let follows_with = strip_suffix(before, " with ").is_some() || before == "with ";
    (follows_with && !effort.is_empty()).then_some(effort)
}

fn strip_suffix<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let start = text.len().checked_sub(suffix.len())?;
    let found = text.get(start..)?;
    found.eq_ignore_ascii_case(suffix).then(|| &text[..start])
}

/// The transcript cases of src/widgets/__tests__/ThinkingEffort.test.ts.
#[cfg(test)]
mod tests {
    use super::*;

    fn find(outputs: &[&str]) -> Option<String> {
        let lines = outputs.iter().map(|output| {
            let content = format!("<local-command-stdout>{output}</local-command-stdout>");
            serde_json::json!({ "message": { "content": content } }).to_string() + "\n"
        });
        find_last_choice(io::Cursor::new(lines.collect::<String>())).unwrap()
    }

    #[test]
    fn finds_the_effort_of_a_command() {
        for (output, expected) in [
            (
                "Set model to \u{1b}[1mopus (default)\u{1b}[22m with \u{1b}[1mhigh\u{1b}[22m effort",
                Some("high"),
            ),
            ("Set model to opus with xHigh effort", Some("xHigh")),
            ("Set model to with max effort", Some("max")),
            ("Set model to opus", None),
            ("Set model to opus with  effort", None),
            ("Set effort level to low", Some("low")),
            ("Set effort level to max (this session only)", Some("max")),
            ("Set effort level to super-max: x", Some("super-max")),
            ("Set effort level to high-", Some("high")),
            ("Set effort level to high_x", None),
            ("Set effort level to a-b_c", Some("a-")),
            ("Set effort level to !", None),
            ("Something else with high effort", None),
        ] {
            assert_eq!(find(&[output]).as_deref(), expected, "{output}");
        }
    }

    #[test]
    fn prefers_the_last_command() {
        let effort = "Set effort level to low";
        let model = "Set model to opus with high effort";
        assert_eq!(find(&[model, effort]).as_deref(), Some("low"));
        assert_eq!(find(&[effort, model]).as_deref(), Some("high"));
        assert_eq!(find(&[effort, "Set model to opus"]), None);
        // This one says nothing
        let unknown = "Set effort level to !";
        assert_eq!(find(&[effort, unknown]).as_deref(), Some("low"));
    }

    #[test]
    fn needs_a_transcript() {
        assert_eq!(last_chosen_effort(Path::new("/nonexistent")), None);
    }
}
