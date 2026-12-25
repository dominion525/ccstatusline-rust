//! The session's name in the transcript.

use std::fs::File;
use std::io;
use std::path::Path;

use serde_json::Value;

use super::{ESCAPE, find_last, parse_line};

/// The name the user gave the session last, or else Claude Code's own title for
/// it.
pub fn session_title(path: &Path) -> Option<String> {
    find_title(File::open(path).ok()?).ok()?
}

fn find_title(file: impl io::Read + io::Seek) -> io::Result<Option<String>> {
    let mut automatic = None;
    let chosen = find_last(file, &["custom-title", "ai-title", ESCAPE], |line| {
        let record = parse_line(line)?;
        let title = |key| {
            let title = record.get(key).and_then(Value::as_str)?;
            (!title.is_empty()).then(|| title.to_owned())
        };
        match record.get("type")?.as_str()? {
            "custom-title" => return title("customTitle"),
            "ai-title" if automatic.is_none() => automatic = title("aiTitle"),
            _ => {}
        }
        None
    })?;
    Ok(chosen.or(automatic))
}

/// The cases of src/utils/__tests__/jsonl-session.test.ts and
/// src/widgets/__tests__/SessionName.test.ts for what is here.
#[cfg(test)]
mod tests {
    use super::*;

    fn find(lines: &[&str]) -> Option<String> {
        find_title(io::Cursor::new(lines.join("\n"))).unwrap()
    }

    #[test]
    fn prefers_the_last_name_of_the_user() {
        const FIRST: &str = r#"{"type":"custom-title","customTitle":"first"}"#;
        const SECOND: &str = r#"{"type":"custom-title","customTitle":"second"}"#;
        const EMPTY: &str = r#"{"type":"custom-title","customTitle":""}"#;
        const AUTOMATIC: &str = r#"{"type":"ai-title","aiTitle":"automatic"}"#;
        const NEWER: &str = r#"{"type":"ai-title","aiTitle":"newer"}"#;
        for (lines, expected) in [
            (&[FIRST, SECOND][..], Some("second")),
            (&[FIRST, EMPTY, "{ invalid"], Some("first")),
            (&[FIRST, AUTOMATIC], Some("first")),
            (&[AUTOMATIC, NEWER], Some("newer")),
            (&[r#"{"type":"custom-title","customTitle":5}"#], None),
            (&[r#"{"type":"user","customTitle":"custom-title"}"#], None),
            (&[], None),
        ] {
            assert_eq!(find(lines).as_deref(), expected, "{lines:?}");
        }
        assert_eq!(session_title(Path::new("/nonexistent")), None);
    }
}
