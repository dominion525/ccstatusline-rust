use super::{Widget, is_hidden, raw_or_labeled};
use crate::context::Context;
use crate::number_format::{NumberFormat, format_tokens};
use crate::settings::WidgetItem;
use crate::status::StatusJson;
use crate::transcript::TokenTotals;

/// One of the session's token counts.
pub struct TokenCount {
    color: &'static str,
    label: &'static str,
    /// From the transcript.
    total: fn(&TokenTotals) -> f64,
    /// From the status, when it names no transcript.
    fallback: fn(&StatusJson) -> Option<f64>,
}

pub static INPUT: TokenCount = TokenCount {
    color: "blue",
    label: "In: ",
    total: |totals| totals.input,
    fallback: StatusJson::total_input_tokens,
};

pub static OUTPUT: TokenCount = TokenCount {
    color: "white",
    label: "Out: ",
    total: |totals| totals.output,
    fallback: StatusJson::total_output_tokens,
};

pub static CACHED: TokenCount = TokenCount {
    color: "cyan",
    label: "Cached: ",
    total: TokenTotals::cached,
    fallback: |_| None,
};

pub static TOTAL: TokenCount = TokenCount {
    color: "cyan",
    label: "Total: ",
    total: |totals| totals.input + totals.output + totals.cached(),
    fallback: |_| None,
};

impl Widget for TokenCount {
    fn default_color(&self) -> &'static str {
        self.color
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let tokens = match context.token_metrics() {
            Some(metrics) => (self.total)(&metrics.totals),
            None => (self.fallback)(context.status)?,
        };
        if tokens == 0.0 && is_hidden(item, "zero") {
            return None;
        }
        let format = NumberFormat::for_tokens(item, context.settings);
        Some(raw_or_labeled(
            item,
            self.label,
            &format_tokens(tokens, format),
        ))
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
        render_widget(&INPUT, &item, status, &FakeSystem::new([]))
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

    /// What each widget renders for the item's options.
    fn render_all(options: &str, status: &str) -> [Option<String>; 4] {
        let item = serde_json::from_str(&format!(r#"{{"type":"tokens"{options}}}"#)).unwrap();
        [&INPUT, &OUTPUT, &CACHED, &TOTAL]
            .map(|widget| render_widget(widget, &item, status, &FakeSystem::new([])))
    }

    #[test]
    fn renders_every_count() {
        let directory = TempDir::new();
        let path = directory.join("transcript.jsonl");
        let status = serde_json::json!({
            "transcript_path": path,
            "context_window": { "total_input_tokens": 1111, "total_output_tokens": 2222 },
        })
        .to_string();
        let texts = |texts: [&str; 4]| texts.map(|text| Some(text.to_owned()));

        let record = r#"{"message":{"usage":{"input_tokens":1200,"output_tokens":3400,"cache_read_input_tokens":500,"cache_creation_input_tokens":60}}}"#;
        std::fs::write(&path, record).unwrap();
        assert_eq!(
            render_all("", &status),
            texts(["In: 1.2k", "Out: 3.4k", "Cached: 560", "Total: 5.2k"])
        );
        assert_eq!(
            render_all(r#","rawValue":true"#, &status),
            texts(["1.2k", "3.4k", "560", "5.2k"])
        );

        std::fs::write(&path, "").unwrap();
        assert_eq!(
            render_all("", &status),
            texts(["In: 0", "Out: 0", "Cached: 0", "Total: 0"])
        );
        assert_eq!(render_all(HIDE_ZERO, &status), [None, None, None, None]);
    }

    #[test]
    fn finds_only_input_and_output_in_the_status() {
        let status = r#"{"context_window":{"total_input_tokens":1111,"total_output_tokens":2222}}"#;
        let expected = [
            Some("In: 1.1k".into()),
            Some("Out: 2.2k".into()),
            None,
            None,
        ];
        assert_eq!(render_all("", status), expected);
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
