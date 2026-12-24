//! Widgets that show what the user wrote into the settings.

use url::Url;

use super::Widget;
use crate::context::Context;
use crate::settings::WidgetItem;
use crate::{hyperlink, js};

pub enum Custom {
    Text,
    Symbol,
}

impl Widget for Custom {
    fn default_color(&self) -> &'static str {
        "white"
    }

    fn render(&self, item: &WidgetItem, _context: &Context) -> Option<String> {
        match self {
            Custom::Text => item.custom_text.clone(),
            Custom::Symbol => item.custom_symbol.clone(),
        }
    }

    fn is_decorative(&self) -> bool {
        true
    }
}

pub struct Link;

impl Widget for Link {
    fn default_color(&self) -> &'static str {
        "cyan"
    }

    fn render(&self, item: &WidgetItem, _context: &Context) -> Option<String> {
        let option = |key| {
            let value = item.metadata.get(key).map(|value| js::trim(value));
            value.filter(|value| !value.is_empty())
        };
        let url = option("url");
        let label = option("text").or(url).unwrap_or("no url");
        let text = if item.raw_value {
            label.to_owned()
        } else {
            format!("🔗 {label}")
        };
        let parsed = url.and_then(|url| Url::parse(url).ok());
        Some(match (url, parsed) {
            (Some(url), Some(parsed)) if ["http", "https"].contains(&parsed.scheme()) => {
                // The parsed form encodes what a link can't carry as it is
                let url = if hyperlink::is_safe(url) {
                    url
                } else {
                    parsed.as_str()
                };
                hyperlink::render(url, &text)
            }
            _ => text,
        })
    }
}

/// Ported from src/widgets/__tests__/Link.test.ts, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(widget: &dyn Widget, item: &str) -> Option<String> {
        let item = serde_json::from_str(&format!(r#"{{"type":"x",{item}}}"#)).unwrap();
        render_widget(widget, &item, "{}", &FakeSystem::new([]))
    }

    #[test]
    fn shows_the_users_text() {
        let item = r#""customText":"a b","customSymbol":"*""#;
        assert_eq!(render(&Custom::Text, item).as_deref(), Some("a b"));
        assert_eq!(render(&Custom::Symbol, item).as_deref(), Some("*"));
        assert_eq!(render(&Custom::Text, r#""rawValue":true"#), None);
    }

    #[test]
    fn links_web_pages_only() {
        let link = |url: &str, text: &str| format!("\x1b]8;;{url}\x1b\\{text}\x1b]8;;\x1b\\");
        for (item, expected) in [
            (
                r#""metadata":{"url":" https://a.b/c ","text":" Docs "}"#,
                link("https://a.b/c", "🔗 Docs"),
            ),
            (
                r#""rawValue":true,"metadata":{"url":"http://a.b","text":" "}"#,
                link("http://a.b", "http://a.b"),
            ),
            (
                r#""metadata":{"url":"https://a.b/c d","text":"x"}"#,
                link("https://a.b/c%20d", "🔗 x"),
            ),
            (r#""metadata":{"url":"file:///a"}"#, "🔗 file:///a".into()),
            (r#""metadata":{"url":"a.b"}"#, "🔗 a.b".into()),
            (r#""metadata":{"text":"x"}"#, "🔗 x".into()),
            (r#""metadata":{}"#, "🔗 no url".into()),
        ] {
            assert_eq!(render(&Link, item), Some(expected), "{item}");
        }
    }
}
