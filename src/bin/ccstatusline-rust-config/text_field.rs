//! Edits a text or a number of a widget.

use ccstatusline_rust::js;
use iocraft::prelude::*;
use serde_json::Value;
use url::Url;

use crate::item_editor::{self, ItemEditor, NumberPart, Outcome, TextPart, set_own};
use crate::metadata;
use crate::text_input::TextInput;
use crate::widget_options;

const DEFAULT_TIMEOUT: &str = "1000";

pub struct TextField {
    field: Field,
    input: TextInput,
}

enum Field {
    Custom,
    Command,
    /// With the text of the link.
    Url(String),
    /// With the URL of the link.
    Link(String),
    Label {
        default: String,
        is_reset: bool,
    },
    Number(NumberPart),
}

impl TextField {
    pub fn text(text: TextPart, item: &Value) -> Self {
        let own = |key: &str| item[key].as_str().unwrap_or_default().to_owned();
        let metadata = |key| metadata::get(item, key).unwrap_or_default().to_owned();
        let (field, text) = match text {
            TextPart::Custom => (Field::Custom, own("customText")),
            TextPart::Command => (Field::Command, own("commandPath")),
            TextPart::Url => (Field::Url(metadata("text")), metadata("url")),
            TextPart::Link => (Field::Link(metadata("url")), metadata("text")),
            TextPart::Label => {
                let default = widget_options::default_label(item).unwrap_or_default();
                let label = metadata::get(item, "label").unwrap_or(&default).to_owned();
                let is_reset = false;
                (Field::Label { default, is_reset }, label)
            }
        };
        TextField {
            field,
            input: TextInput::new(&text),
        }
    }

    pub fn number(number: NumberPart, item: &Value) -> Self {
        let own = |key: &str, default: &str| match &item[key] {
            Value::Null => default.to_owned(),
            number => number.to_string(),
        };
        let text = match number {
            NumberPart::MaxWidth => own("maxWidth", ""),
            NumberPart::Timeout => own("timeout", DEFAULT_TIMEOUT),
            NumberPart::Segments => {
                let segments = metadata::get(item, "segments");
                segments.unwrap_or_default().to_owned()
            }
            NumberPart::Window => item_editor::window(item).to_string(),
            NumberPart::Limit => item_editor::list_limit(item).to_string(),
        };
        TextField {
            field: Field::Number(number),
            input: TextInput::new(&text),
        }
    }
}

impl ItemEditor for TextField {
    fn press(&mut self, code: KeyCode) -> Outcome {
        match (code, &mut self.field) {
            (KeyCode::Enter, _) => return Outcome::Done,
            (KeyCode::Esc, _) => return Outcome::Cancelled,
            (KeyCode::Tab, Field::Label { is_reset, .. }) => {
                *is_reset = true;
                return Outcome::Done;
            }
            (KeyCode::Char(c), Field::Number(_)) if !c.is_ascii_digit() => {}
            _ => self.input.press(code),
        }
        Outcome::Open
    }

    fn apply(&self, item: &mut Value) {
        let text = self.input.text();
        let set_trimmed = |item: &mut Value, key| match js::trim(&text) {
            "" => metadata::remove(item, &[key]),
            text => metadata::set(item, key, text),
        };
        match self.field {
            Field::Custom => item["customText"] = text.into(),
            Field::Command => item["commandPath"] = text.into(),
            Field::Url(_) => set_trimmed(item, "url"),
            Field::Link(_) => set_trimmed(item, "text"),
            Field::Label { is_reset: true, .. } => metadata::remove(item, &["label"]),
            // Also if it's the default, as that can depend on what else is set.
            // An empty one is none.
            Field::Label { .. } => metadata::set(item, "label", &text),
            Field::Number(number) => apply_number(number, js::parse_int(&text), item),
        }
    }

    fn view(&self) -> AnyElement<'static> {
        const HELP: &str = "←→ move cursor, Ctrl+←→ jump to start/end, Enter save, ESC cancel";
        let or = |text: &str, other: &str| match js::trim(text) {
            "" => other.to_owned(),
            text => text.to_owned(),
        };
        if let Field::Label { default, .. } = &self.field {
            // In quotes, as a label often ends with a space
            let mut contents = vec![MixedTextContent::new("\"")];
            contents.extend(self.input.view());
            contents.push(MixedTextContent::new("\""));
            let default = format!(" (default: {})", Value::from(default.as_str()));
            contents.push(MixedTextContent::new(default).weight(Weight::Light));
            return element! {
                View(flex_direction: FlexDirection::Column) {
                    Text(content: "Label", weight: Weight::Bold)
                    Text(content: HELP.replace("Enter", "Tab reset to default, Enter"), weight: Weight::Light)
                    View(margin_top: 1) {
                        MixedText(contents)
                    }
                }
            }
            .into();
        }

        let mut help = HELP;
        let mut note = None;
        let mut warning = None;
        let prompt = match &self.field {
            Field::Custom | Field::Label { .. } => "Enter custom text: ",
            Field::Command => "Enter command path: ",
            Field::Url(text) => {
                note = Some(format!("Current text: {}", or(text, "(uses URL)")));
                let url = self.input.text();
                let url = js::trim(&url);
                if !url.is_empty() && !is_web_url(url) {
                    warning = Some("URL must begin with http:// or https://");
                }
                "Enter URL (http/https): "
            }
            Field::Link(url) => {
                note = Some(format!("Current URL: {}", or(url, "(none)")));
                "Enter link text (blank uses URL): "
            }
            Field::Number(number) => {
                help = match number {
                    NumberPart::Window => {
                        "0 disables window mode and averages the full session. Press Enter to \
                         save, ESC to cancel."
                    }
                    _ => "Press Enter to save, ESC to cancel",
                };
                match number {
                    NumberPart::MaxWidth => "Enter max width (blank for no limit): ",
                    NumberPart::Timeout => "Enter timeout in milliseconds (default 1000): ",
                    NumberPart::Segments => {
                        "Enter number of segments to display (blank for full path): "
                    }
                    NumberPart::Window => "Enter window in seconds (0-3600): ",
                    NumberPart::Limit => "Enter max skills to show (0 for unlimited): ",
                }
            }
        };
        let mut contents = vec![MixedTextContent::new(prompt)];
        contents.extend(self.input.view());
        element! {
            View(flex_direction: FlexDirection::Column) {
                MixedText(contents)
                #(note.map(|note| element!(Text(content: note, weight: Weight::Light))))
                #(warning.map(|text| element!(Text(content: text, color: Color::Yellow))))
                Text(content: help, weight: Weight::Light)
            }
        }
        .into()
    }

    fn is_previewed(&self) -> bool {
        matches!(self.field, Field::Label { .. })
    }
}

/// Without a number, or with one that sets nothing, goes back to the default.
fn apply_number(number: NumberPart, value: Option<i64>, item: &mut Value) {
    let positive = value.filter(|value| *value > 0);
    match number {
        NumberPart::MaxWidth => set_own(item, "maxWidth", positive.map(Value::from)),
        NumberPart::Timeout => set_own(item, "timeout", positive.map(Value::from)),
        NumberPart::Window => item_editor::set_window(item, value.unwrap_or(0)),
        NumberPart::Segments | NumberPart::Limit => {
            let key = match number {
                NumberPart::Segments => "segments",
                _ => "listLimit",
            };
            let Some(value) = positive else {
                return metadata::remove(item, &[key]);
            };
            metadata::set(item, key, &value.to_string());
            if number == NumberPart::Segments {
                // It would shorten the directory in another way
                metadata::remove(item, &["fishStyle"]);
            }
        }
    }
}

fn is_web_url(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| ["http", "https"].contains(&url.scheme()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The item after the text is replaced and saved.
    fn typed(mut field: TextField, text: &str, mut item: Value) -> Value {
        while !field.input.text().is_empty() {
            field.press(KeyCode::Backspace);
        }
        for c in text.chars() {
            assert_eq!(field.press(KeyCode::Char(c)), Outcome::Open);
        }
        assert_eq!(field.press(KeyCode::Enter), Outcome::Done);
        field.apply(&mut item);
        item
    }

    fn set_text(text: TextPart, value: &str, item: Value) -> Value {
        typed(TextField::text(text, &item), value, item)
    }

    fn set_number(number: NumberPart, value: &str, item: Value) -> Value {
        typed(TextField::number(number, &item), value, item)
    }

    #[test]
    fn sets_texts() {
        assert_eq!(
            set_text(TextPart::Custom, " a b", json!({"customText": "x"})),
            json!({"customText": " a b"})
        );
        assert_eq!(
            set_text(TextPart::Command, "echo", json!({})),
            json!({"commandPath": "echo"})
        );
        let link = json!({"metadata": {"url": "https://a.test"}});
        let labeled = json!({"metadata": {"url": "https://a.test", "text": "A b"}});
        assert_eq!(set_text(TextPart::Link, " A b ", link.clone()), labeled);
        assert_eq!(set_text(TextPart::Link, " ", labeled), link);
        assert_eq!(set_text(TextPart::Url, "", link), json!({}));
    }

    #[test]
    fn sets_and_resets_a_label() {
        let item = json!({"type": "model"});
        let labeled = |label| json!({"type": "model", "metadata": {"label": label}});
        assert_eq!(set_text(TextPart::Label, "M ", item.clone()), labeled("M "));
        assert_eq!(set_text(TextPart::Label, "", item.clone()), labeled(""));
        let mut field = TextField::text(TextPart::Label, &labeled("M "));
        assert!(field.is_previewed());
        let view = field.view().to_string();
        assert!(view.contains("\"M █\" (default: \"Model: \")"), "{view}");
        assert_eq!(field.press(KeyCode::Tab), Outcome::Done);
        let mut reset = labeled("M ");
        field.apply(&mut reset);
        assert_eq!(reset, item);
        let default = TextField::text(TextPart::Label, &item);
        assert_eq!(default.input.text(), "Model: ");
    }

    #[test]
    fn sets_numbers() {
        use NumberPart::*;
        for (number, key) in [(MaxWidth, "maxWidth"), (Timeout, "timeout")] {
            assert_eq!(set_number(number, "2x0", json!({})), json!({key: 20}));
            assert_eq!(set_number(number, "", json!({key: 20})), json!({}));
            assert_eq!(set_number(number, "0", json!({key: 20})), json!({}));
        }
        let metadata = |key: &str, value: &str| json!({"metadata": {key: value}});
        let fish_style = metadata("fishStyle", "true");
        let segments = metadata("segments", "3");
        assert_eq!(set_number(Segments, "03", fish_style.clone()), segments);
        assert_eq!(set_number(Segments, "", segments), json!({}));
        assert_eq!(set_number(Segments, "", fish_style.clone()), fish_style);
        assert_eq!(
            set_number(Limit, "5", json!({})),
            metadata("listLimit", "5")
        );
        assert_eq!(
            set_number(Limit, "0", metadata("listLimit", "5")),
            json!({})
        );
        for (text, seconds) in [("90", "90"), ("", "0"), ("5000", "3600")] {
            let set = set_number(Window, text, json!({}));
            assert_eq!(set, metadata("windowSeconds", seconds));
        }
    }

    #[test]
    fn starts_with_what_is_set() {
        let start = |number, item| TextField::number(number, &item).input.text();
        assert_eq!(start(NumberPart::MaxWidth, json!({})), "");
        assert_eq!(start(NumberPart::MaxWidth, json!({"maxWidth": 8})), "8");
        assert_eq!(start(NumberPart::Timeout, json!({})), "1000");
        assert_eq!(start(NumberPart::Window, json!({})), "0");
        assert_eq!(start(NumberPart::Limit, json!({})), "0");
        let metadata = json!({"metadata": {"segments": "2", "windowSeconds": "9999"}});
        assert_eq!(start(NumberPart::Segments, metadata.clone()), "2");
        assert_eq!(start(NumberPart::Window, metadata), "3600");
    }

    #[test]
    fn warns_of_urls_that_make_no_link() {
        let view = |url: &str| {
            let item = json!({"metadata": {"url": url}});
            TextField::text(TextPart::Url, &item).view().to_string()
        };
        let warning = "URL must begin with http:// or https://";
        assert!(view("ftp://a.test").contains(warning));
        assert!(view("a.test").contains(warning));
        assert!(!view(" https://a.test ").contains(warning));
        assert!(!view("").contains(warning) && view("").contains("Current text: (uses URL)"));
    }
}
