use super::Widget;
use crate::context::Context;
use crate::settings::WidgetItem;

pub struct Version;

impl Widget for Version {
    fn default_color(&self) -> &'static str {
        "brightBlack"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let version = context
            .status
            .version
            .as_deref()
            .filter(|version| !version.is_empty())?;
        Some(if item.raw_value {
            version.to_owned()
        } else {
            format!("v{version}")
        })
    }
}

/// The original has no tests for this widget.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(raw_value: bool, status: &str) -> Option<String> {
        let item = WidgetItem {
            kind: "version".into(),
            raw_value,
            ..Default::default()
        };
        render_widget(&Version, &item, status, &FakeSystem::new([]))
    }

    #[test]
    fn prefixes_the_version_unless_raw() {
        assert_eq!(
            render(false, r#"{"version":"2.1.80"}"#).as_deref(),
            Some("v2.1.80")
        );
        assert_eq!(
            render(true, r#"{"version":"2.1.80"}"#).as_deref(),
            Some("2.1.80")
        );
    }

    #[test]
    fn renders_nothing_without_a_version() {
        for status in ["{}", r#"{"version":null}"#, r#"{"version":""}"#] {
            assert_eq!(render(false, status), None);
        }
    }
}
