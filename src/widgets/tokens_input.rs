use super::{Widget, is_hidden, raw_or_labeled};
use crate::context::Context;
use crate::number_format::{NumberFormat, format_tokens};
use crate::settings::WidgetItem;

pub struct TokensInput;

impl Widget for TokensInput {
    fn default_color(&self) -> &'static str {
        "blue"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let tokens = match context.token_totals() {
            Some(totals) => totals.input,
            None => context.status.total_input_tokens()?,
        };
        if tokens == 0.0 && is_hidden(item, "zero") {
            return None;
        }
        let format = NumberFormat::for_tokens(item, context.settings);
        Some(raw_or_labeled(item, "In: ", &format_tokens(tokens, format)))
    }
}

/// Ported from src/widgets/__tests__/TokensWidgets.test.ts. The preview and
/// editor cases there belong to the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, TempDir, render_widget};

    fn render(item: &str, status: &str) -> Option<String> {
        let item = serde_json::from_str(&format!(r#"{{"type":"tokens-input"{item}}}"#)).unwrap();
        render_widget(&TokensInput, &item, status, &FakeSystem::new([]))
    }

    /// Renders with a transcript of that many input tokens and 1111 in the status.
    fn render_transcript(item: &str, tokens: u32) -> Option<String> {
        let directory = TempDir::new();
        let path = directory.join("transcript.jsonl");
        let record = format!(r#"{{"message":{{"usage":{{"input_tokens":{tokens}}}}}}}"#);
        std::fs::write(&path, record).unwrap();
        let status = serde_json::json!({
            "transcript_path": path,
            "context_window": { "total_input_tokens": 1111 },
        });
        render(item, &status.to_string())
    }

    const HIDE_ZERO: &str = r#","metadata":{"hide":"zero"}"#;

    #[test]
    fn prefers_the_transcript_even_when_it_has_no_tokens() {
        assert_eq!(render_transcript("", 9999).as_deref(), Some("In: 10.0k"));
        assert_eq!(render_transcript("", 0).as_deref(), Some("In: 0"));
        assert_eq!(render_transcript(HIDE_ZERO, 0), None);
        assert_eq!(render_transcript(HIDE_ZERO, 1).as_deref(), Some("In: 1"));
    }

    #[test]
    fn falls_back_to_the_status_without_a_transcript() {
        for status in [
            r#"{"context_window":{"total_input_tokens":1111}}"#,
            r#"{"transcript_path":"","context_window":{"total_input_tokens":1111}}"#,
        ] {
            assert_eq!(render("", status).as_deref(), Some("In: 1.1k"));
        }
        let zero = r#"{"context_window":{"total_input_tokens":0}}"#;
        assert_eq!(render("", zero).as_deref(), Some("In: 0"));
        assert_eq!(render(HIDE_ZERO, zero), None);
    }

    #[test]
    fn shows_zero_for_a_missing_transcript() {
        let status =
            r#"{"transcript_path":"/nonexistent","context_window":{"total_input_tokens":1111}}"#;
        assert_eq!(render("", status).as_deref(), Some("In: 0"));
    }

    #[test]
    fn renders_nothing_without_a_count() {
        for status in [
            "{}",
            r#"{"context_window":null}"#,
            r#"{"context_window":{"total_input_tokens":null}}"#,
        ] {
            assert_eq!(render("", status), None);
        }
    }

    #[test]
    fn applies_raw_mode_label_and_format() {
        for (item, expected) in [
            (r#","rawValue":true"#, "1.0k"),
            (r#","metadata":{"label":"T "}"#, "T 1.0k"),
            (r#","metadata":{"label":""}"#, "1.0k"),
            (r#","numberFormat":{"style":"compact"}"#, "In: 1k"),
        ] {
            assert_eq!(render_transcript(item, 1000).as_deref(), Some(expected));
        }
    }
}
