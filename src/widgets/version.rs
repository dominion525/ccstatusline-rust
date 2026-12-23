use super::Widget;
use crate::settings::WidgetItem;
use crate::status::StatusJson;

pub struct Version;

impl Widget for Version {
    fn default_color(&self) -> &'static str {
        "brightBlack"
    }

    fn render(&self, item: &WidgetItem, status: &StatusJson) -> Option<String> {
        let version = status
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

    fn render(raw_value: bool, status: &str) -> Option<String> {
        let item = WidgetItem {
            kind: "version".into(),
            raw_value,
            ..Default::default()
        };
        Version.render(&item, &StatusJson::parse(status).unwrap())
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
