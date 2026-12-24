//! What the transcript tells of the prompt cache's age.

use std::fs::File;
use std::io;
use std::path::Path;

use serde_json::Value;

use super::{ESCAPE, ReverseLines, has_any, is_truthy};
use crate::{js, json};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CacheUse {
    /// A request is on its way, which refreshes the cache.
    InFlight,
    /// When the last response that used the cache was written, in milliseconds
    /// since the Unix epoch.
    LastAt(f64),
}

/// The main conversation's last use of the prompt cache. `None` if there was
/// none or the transcript can't be read.
pub fn last_cache_use(path: &Path) -> Option<CacheUse> {
    find_last_use(File::open(path).ok()?).ok()?
}

fn find_last_use(file: impl io::Read + io::Seek) -> io::Result<Option<CacheUse>> {
    let is_relevant = has_any(&["\"assistant\"", "\"user\"", ESCAPE]);
    let mut lines = ReverseLines::new(file)?;
    // Once the last turn is known to be over, older prompts were answered too
    let mut is_turn_over = false;
    while let Some(line) = lines.next()? {
        if !is_relevant(&line) {
            continue;
        }
        let Ok(record) = json::parse(js::trim(&String::from_utf8_lossy(&line))) else {
            continue;
        };
        // Subagents have a cache of their own
        if record.get("isSidechain") == Some(&Value::Bool(true)) {
            continue;
        }
        match record.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                is_turn_over = true;
                if let Some(at_ms) = cache_used_at_ms(&record) {
                    return Ok(Some(CacheUse::LastAt(at_ms)));
                }
            }
            Some("user") if sends_nothing(&record) => is_turn_over = true,
            Some("user") if !is_turn_over => return Ok(Some(CacheUse::InFlight)),
            _ => {}
        }
    }
    Ok(None)
}

/// When a response was written, if it used the cache. One that doesn't tell
/// its usage counts as having used it.
fn cache_used_at_ms(response: &Value) -> Option<f64> {
    if response.get("isApiErrorMessage") == Some(&Value::Bool(true)) {
        return None;
    }
    let usage = response
        .get("message")
        .and_then(|message| message.get("usage"));
    if let Some(usage) = usage.filter(|usage| is_truthy(usage)) {
        let count = |key| usage.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        if count("cache_read_input_tokens") + count("cache_creation_input_tokens") <= 0.0 {
            return None;
        }
    }
    js::parse_date(response.get("timestamp")?.as_str()?)
}

/// How the user records start that Claude Code writes for an interruption or a
/// command it answers itself.
const LOCAL_PREFIXES: [&str; 5] = [
    "[Request interrupted by user",
    "<command-name>",
    "<local-command-stdout>",
    "<local-command-stderr>",
    "<local-command-caveat>",
];

/// Whether a user record belongs to no request.
fn sends_nothing(record: &Value) -> bool {
    let text = match record
        .get("message")
        .and_then(|message| message.get("content"))
    {
        Some(Value::String(text)) => Some(text.as_str()),
        Some(Value::Array(blocks)) => match blocks.as_slice() {
            [block] if block.get("type").is_some_and(|kind| kind == "text") => {
                block.get("text").and_then(Value::as_str)
            }
            _ => None,
        },
        _ => None,
    };
    text.is_some_and(|text| {
        let text = text.trim_start_matches(js::is_whitespace);
        LOCAL_PREFIXES.iter().any(|prefix| text.starts_with(prefix))
    })
}

/// The transcript cases of src/widgets/__tests__/CacheTimer.test.ts.
#[cfg(test)]
mod tests {
    use super::*;

    fn last_use(records: &[&str]) -> Option<CacheUse> {
        find_last_use(io::Cursor::new(records.join("\n"))).unwrap()
    }

    /// A record written at that second, with more fields as JSON.
    fn record(kind: &str, second: u32, fields: &str) -> String {
        format!(r#"{{"type":"{kind}","timestamp":"1970-01-01T00:00:{second:02}Z"{fields}}}"#)
    }

    fn prompt(text: &str) -> String {
        record("user", 9, &format!(r#","message":{{"content":"{text}"}}"#))
    }

    const USER: &str = r#"{"type":"user"}"#;
    const AT_1: Option<CacheUse> = Some(CacheUse::LastAt(1000.0));

    #[test]
    fn finds_the_last_response_or_the_request_after_it() {
        let response = record("assistant", 1, "");
        assert_eq!(last_use(&[]), None);
        assert_eq!(last_use(&["x"]), None);
        assert_eq!(last_use(&[&response]), AT_1);
        assert_eq!(last_use(&[USER, &response]), AT_1);
        assert_eq!(last_use(&[&response, USER]), Some(CacheUse::InFlight));
    }

    #[test]
    fn skips_what_did_not_use_the_cache() {
        let response = record("assistant", 1, "");
        let unused =
            r#","message":{"usage":{"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}"#;
        for other in [
            record("user", 9, r#","isSidechain":true"#),
            record("assistant", 9, r#","isSidechain":true"#),
        ] {
            assert_eq!(last_use(&[&response, &other]), AT_1, "{other}");
            assert_eq!(last_use(&[&other]), None, "{other}");
        }
        for other in [
            record("assistant", 9, r#","isApiErrorMessage":true"#),
            record("assistant", 9, unused),
            r#"{"type":"assistant","timestamp":"not-a-date"}"#.to_owned(),
        ] {
            assert_eq!(last_use(&[&response, USER, &other]), AT_1, "{other}");
            assert_eq!(last_use(&[USER, &other]), None, "{other}");
        }
        for key in ["cache_read_input_tokens", "cache_creation_input_tokens"] {
            let used = format!(r#","message":{{"usage":{{"{key}":5}}}}"#);
            assert_eq!(last_use(&[&record("assistant", 1, &used)]), AT_1);
        }
    }

    #[test]
    fn skips_user_records_without_a_request() {
        let response = record("assistant", 1, "");
        let block = r#","message":{"content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}"#;
        for local in [
            prompt("[Request interrupted by user]"),
            record("user", 9, block),
            prompt("<local-command-caveat>Caveat"),
            prompt(" \\n<command-name>/cost</command-name>"),
            prompt("<local-command-stdout>output"),
        ] {
            assert_eq!(last_use(&[&response, USER, &local]), AT_1, "{local}");
            assert_eq!(last_use(&[USER, &local]), None, "{local}");
            let in_flight = last_use(&[&response, &local, USER]);
            assert_eq!(in_flight, Some(CacheUse::InFlight), "{local}");
        }
        let command = prompt("<command-message>review</command-message>");
        assert_eq!(last_use(&[&response, &command]), Some(CacheUse::InFlight));
    }

    #[test]
    fn finds_records_of_any_length() {
        let long = "x".repeat(2 * 1024 * 1024);
        let content = format!(r#","content":"{long}""#);
        let response = record("assistant", 1, &content);
        assert_eq!(last_use(&[&response]), AT_1);
        let in_flight = last_use(&[&response, &record("user", 2, &content)]);
        assert_eq!(in_flight, Some(CacheUse::InFlight));
        assert_eq!(last_use(&[&long]), None);
    }
}
