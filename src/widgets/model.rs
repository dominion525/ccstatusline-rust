use super::{Widget, raw_or_labeled};
use crate::context::Context;
use crate::js;
use crate::settings::WidgetItem;
use crate::status;

pub struct Model;

impl Widget for Model {
    fn default_color(&self) -> &'static str {
        "cyan"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let name = match context.status.model.as_ref()? {
            status::Model::Name(name) => name,
            status::Model::Details { id, display_name } => display_name.as_ref().or(id.as_ref())?,
        };
        if name.is_empty() {
            return None;
        }
        Some(raw_or_labeled(item, "Model: ", strip_parenthetical(name)))
    }
}

/// Drops a trailing parenthetical: `name.replace(/\s*\(.*\)$/, '')`.
fn strip_parenthetical(name: &str) -> &str {
    if !name.ends_with(')') {
        return name;
    }
    let last_line = name
        .char_indices()
        .rfind(|(_, c)| js::is_line_terminator(*c))
        .map_or(0, |(index, c)| index + c.len_utf8());
    match name[last_line..].find('(') {
        Some(open) => name[..last_line + open].trim_end_matches(js::is_whitespace),
        None => name,
    }
}

/// Ported from src/widgets/__tests__/Model.test.ts, except the TUI preview.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn render_item(item: &WidgetItem, status: &str) -> Option<String> {
        render_widget(&Model, item, status, &FakeSystem::new([]))
    }

    fn render(raw_value: bool, status: &str) -> Option<String> {
        let item = WidgetItem {
            kind: "model".into(),
            raw_value,
            ..Default::default()
        };
        render_item(&item, status)
    }

    #[test]
    fn strips_parenthetical_suffix_from_display_name() {
        let status =
            r#"{"model":{"id":"claude-opus-4-6[1m]","display_name":"Opus 4.6 (1M context)"}}"#;
        assert_eq!(render(true, status).as_deref(), Some("Opus 4.6"));
    }

    #[test]
    fn strips_parenthetical_from_sonnet_display_name() {
        let status =
            r#"{"model":{"id":"claude-sonnet-4-6","display_name":"Sonnet 4.6 (200K context)"}}"#;
        assert_eq!(render(true, status).as_deref(), Some("Sonnet 4.6"));
    }

    #[test]
    fn leaves_name_unchanged_when_no_parenthetical() {
        let status = r#"{"model":{"id":"claude-sonnet-4-6","display_name":"Sonnet 4.6"}}"#;
        assert_eq!(render(true, status).as_deref(), Some("Sonnet 4.6"));
    }

    #[test]
    fn handles_model_as_string() {
        let status = r#"{"model":"Claude Opus 4.6 (1M context)"}"#;
        assert_eq!(render(true, status).as_deref(), Some("Claude Opus 4.6"));
    }

    #[test]
    fn includes_prefix_when_raw_value_is_false() {
        let status =
            r#"{"model":{"id":"claude-opus-4-6[1m]","display_name":"Opus 4.6 (1M context)"}}"#;
        assert_eq!(render(false, status).as_deref(), Some("Model: Opus 4.6"));
    }

    // Also covers the original's "context.data is absent": the status is
    // always present here
    #[test]
    fn returns_none_when_model_is_absent() {
        assert_eq!(render(false, "{}"), None);
    }

    #[test]
    fn uses_the_label_override_in_place_of_the_default_label() {
        let item = WidgetItem {
            kind: "model".into(),
            metadata: [("label".into(), "M ".into())].into(),
            ..Default::default()
        };
        let status = r#"{"model":{"display_name":"Opus 4.6"}}"#;
        assert_eq!(render_item(&item, status).as_deref(), Some("M Opus 4.6"));
    }

    #[test]
    fn falls_back_to_model_id_when_display_name_is_absent() {
        let status = r#"{"model":{"id":"claude-opus-4-6[1m]"}}"#;
        assert_eq!(render(true, status).as_deref(), Some("claude-opus-4-6[1m]"));
    }
}
