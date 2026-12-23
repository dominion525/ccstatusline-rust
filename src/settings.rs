//! ccstatusline's settings.json.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

use crate::Error;
use crate::color::ColorLevel;
use crate::json;
use crate::number_format::{GlobalNumberFormat, NumberFormat};
use crate::widgets;

const CURRENT_VERSION: f64 = 4.0;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    version: Option<f64>,
    pub lines: Vec<Vec<WidgetItem>>,
    #[serde(default)]
    pub color_level: ColorLevel,
    pub default_separator: Option<String>,
    pub default_padding: Option<String>,
    #[serde(default)]
    pub default_padding_side: PaddingSide,
    #[serde(default)]
    pub inherit_separator_colors: bool,
    pub override_background_color: Option<String>,
    pub override_foreground_color: Option<String>,
    #[serde(default)]
    pub global_bold: bool,
    #[serde(default)]
    pub minimalist_mode: bool,
    #[serde(default = "default_git_cache_ttl_seconds")]
    pub git_cache_ttl_seconds: f64,
    #[serde(default)]
    pub number_format: GlobalNumberFormat,
    #[serde(default)]
    powerline: Powerline,
    updatemessage: Option<Value>,
}

fn default_git_cache_ttl_seconds() -> f64 {
    5.0
}

#[derive(Debug, Default, Deserialize)]
struct Powerline {
    #[serde(default)]
    enabled: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaddingSide {
    #[default]
    Both,
    Left,
    Right,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetItem {
    #[serde(rename = "type")]
    pub kind: String,
    pub color: Option<String>,
    pub background_color: Option<String>,
    #[serde(default)]
    pub bold: bool,
    pub dim: Option<Value>,
    pub character: Option<String>,
    #[serde(default)]
    pub raw_value: bool,
    pub merge: Option<Value>,
    pub max_width: Option<f64>,
    pub number_format: Option<NumberFormat>,
    #[serde(default)]
    pub metadata: HashMap<String, String>,
}

impl WidgetItem {
    pub fn is_separator(&self) -> bool {
        self.kind == "separator"
    }

    pub fn is_dim(&self) -> bool {
        self.dim == Some(Value::Bool(true))
    }
}

impl Settings {
    pub fn parse(content: &str) -> Result<Self, Error> {
        let value: Value =
            json::parse(content).map_err(|error| Error::InvalidSettings(error.to_string()))?;
        let settings: Settings = serde_json::from_value(value)
            .map_err(|error| Error::InvalidSettings(error.to_string()))?;
        if !(0.0..=60.0).contains(&settings.git_cache_ttl_seconds) {
            let reason = "gitCacheTtlSeconds must be between 0 and 60";
            return Err(Error::InvalidSettings(reason.into()));
        }
        if let Some(name) = settings.unsupported() {
            return Err(Error::UnsupportedSetting(name));
        }
        let unported = settings.unported_widgets();
        if !unported.is_empty() {
            return Err(Error::UnsupportedWidgets(unported));
        }
        let option = settings.lines.iter().flatten().find_map(|item| {
            let option = widgets::get(&item.kind)?.unsupported_option(item)?;
            Some((item.kind.clone(), option))
        });
        if let Some((kind, option)) = option {
            return Err(Error::UnsupportedOption { kind, option });
        }
        Ok(settings)
    }

    /// The kinds of widget in use that this port doesn't have yet, each once.
    fn unported_widgets(&self) -> Vec<String> {
        let mut kinds: Vec<String> = Vec::new();
        for item in self.lines.iter().flatten() {
            if widgets::is_unported(&item.kind) && !kinds.contains(&item.kind) {
                kinds.push(item.kind.clone());
            }
        }
        kinds
    }

    /// A setting that changes the output in a way this port doesn't implement.
    /// Failing on it beats rendering something the original wouldn't.
    fn unsupported(&self) -> Option<&'static str> {
        let is_gradient =
            |color: &Option<String>| color.as_deref().is_some_and(|c| c.starts_with("gradient:"));
        let items = || self.lines.iter().flatten();

        if self.version != Some(CURRENT_VERSION) {
            Some("version other than 4")
        } else if self.powerline.enabled {
            Some("powerline")
        } else if self.updatemessage.is_some() {
            Some("updatemessage")
        } else if is_gradient(&self.override_foreground_color)
            || is_gradient(&self.override_background_color)
            || items().any(|item| is_gradient(&item.color) || is_gradient(&item.background_color))
        {
            Some("gradient color")
        } else if items().any(|item| item.kind == "flex-separator") {
            Some("flex-separator")
        } else if items().any(|item| !matches!(item.merge, None | Some(Value::Bool(false)))) {
            Some("merge")
        } else if items().any(|item| !matches!(item.dim, None | Some(Value::Bool(_)))) {
            Some("dim: parens")
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(settings: &str) -> Error {
        Settings::parse(settings).expect_err(settings)
    }

    #[test]
    fn rejects_settings_that_would_change_the_output() {
        let cases = [
            (r#"{"lines":[]}"#, "version other than 4"),
            (r#"{"version":3,"lines":[]}"#, "version other than 4"),
            (
                r#"{"version":4,"lines":[],"powerline":{"enabled":true}}"#,
                "powerline",
            ),
            (
                r#"{"version":4,"lines":[],"updatemessage":{}}"#,
                "updatemessage",
            ),
            (
                r#"{"version":4,"lines":[],"overrideForegroundColor":"gradient:a"}"#,
                "gradient color",
            ),
            (
                r#"{"version":4,"lines":[],"overrideBackgroundColor":"gradient:a"}"#,
                "gradient color",
            ),
            (
                r#"{"version":4,"lines":[[{"type":"model","color":"gradient:a"}]]}"#,
                "gradient color",
            ),
            (
                r#"{"version":4,"lines":[[{"type":"flex-separator"}]]}"#,
                "flex-separator",
            ),
            (
                r#"{"version":4,"lines":[[{"type":"model","merge":true}]]}"#,
                "merge",
            ),
            (
                r#"{"version":4,"lines":[[{"type":"model","dim":"parens"}]]}"#,
                "dim: parens",
            ),
        ];
        for (settings, name) in cases {
            assert_eq!(
                error(settings),
                Error::UnsupportedSetting(name),
                "{settings}"
            );
        }
    }

    #[test]
    fn names_every_unported_widget_once() {
        let error = error(
            r#"{"version":4,"lines":[[{"type":"git-changes"},{"type":"model"}],
                [{"type":"git-pr"},{"type":"git-changes"},{"type":"not-a-widget"}]]}"#,
        );
        assert_eq!(
            error.to_string(),
            "Unsupported widgets: git-changes, git-pr"
        );
    }

    #[test]
    fn names_an_unsupported_option_with_its_widget() {
        let error = error(r#"{"version":4,"lines":[[{"type":"git-branch","maxWidth":9}]]}"#);
        assert_eq!(error.to_string(), "Unsupported option: git-branch maxWidth");
    }

    #[test]
    fn accepts_half_of_a_surrogate_pair() {
        let content = r#"{"version":4,"lines":[[{"type":"model","character":"\ud83d"}]]}"#;
        let settings = Settings::parse(content).unwrap();
        assert_eq!(settings.lines[0][0].character.as_deref(), Some("\u{fffd}"));
    }

    #[test]
    fn rejects_malformed_settings() {
        for settings in [
            "{",
            "[]",
            r#"{"version":4}"#,
            r#"{"version":4,"lines":[],"gitCacheTtlSeconds":61}"#,
            r#"{"version":4,"lines":[],"gitCacheTtlSeconds":-1}"#,
        ] {
            assert!(
                matches!(error(settings), Error::InvalidSettings(_)),
                "{settings}"
            );
        }
    }
}
