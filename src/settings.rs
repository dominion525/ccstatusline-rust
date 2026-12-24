//! ccstatusline's settings.json.

use std::collections::HashMap;

use serde::{Deserialize, Deserializer, de};
use serde_json::Value;

use crate::Error;
use crate::color::ColorLevel;
use crate::js;
use crate::number_format::{GlobalNumberFormat, NumberFormat};
use crate::widgets;

const CURRENT_VERSION: f64 = 4.0;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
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
    pub custom_command_cache_ttl_seconds: f64,
    #[serde(default)]
    pub number_format: GlobalNumberFormat,
    #[serde(default)]
    pub powerline: PowerlineConfig,
    updatemessage: Option<Value>,
}

pub fn default_git_cache_ttl_seconds() -> f64 {
    5.0
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PowerlineConfig {
    pub enabled: bool,
    /// Used in turn, as are the caps.
    pub separators: Vec<String>,
    /// For the separator at the same position.
    pub separator_invert_background: Vec<bool>,
    pub start_caps: Vec<String>,
    pub end_caps: Vec<String>,
    pub theme: Option<String>,
    pub auto_align: bool,
    pub continue_theme_across_lines: bool,
}

impl Default for PowerlineConfig {
    fn default() -> Self {
        PowerlineConfig {
            enabled: false,
            separators: vec!["\u{e0b0}".into()],
            separator_invert_background: vec![false],
            start_caps: Vec::new(),
            end_caps: Vec::new(),
            theme: None,
            auto_align: false,
            continue_theme_across_lines: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Dim {
    #[default]
    No,
    All,
    Parentheses,
}

impl<'de> Deserialize<'de> for Dim {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Value::deserialize(deserializer)? {
            Value::Bool(false) => Ok(Dim::No),
            Value::Bool(true) => Ok(Dim::All),
            Value::String(value) if value == "parens" => Ok(Dim::Parentheses),
            other => Err(de::Error::custom(format!("invalid dim {other}"))),
        }
    }
}

/// Whether a widget is joined to the one after it, without a separator.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Merge {
    #[default]
    No,
    WithPadding,
    WithoutPadding,
}

impl<'de> Deserialize<'de> for Merge {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Value::deserialize(deserializer)? {
            Value::Bool(false) => Ok(Merge::No),
            Value::Bool(true) => Ok(Merge::WithPadding),
            Value::String(value) if value == "no-padding" => Ok(Merge::WithoutPadding),
            other => Err(de::Error::custom(format!("invalid merge {other}"))),
        }
    }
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
    #[serde(default)]
    pub dim: Dim,
    pub character: Option<String>,
    pub custom_text: Option<String>,
    pub custom_symbol: Option<String>,
    pub command_path: Option<String>,
    /// In milliseconds.
    pub timeout: Option<f64>,
    #[serde(default)]
    pub preserve_colors: bool,
    #[serde(default)]
    pub raw_value: bool,
    #[serde(default)]
    pub merge: Merge,
    #[serde(default)]
    pub exclude_from_auto_align: bool,
    pub max_width: Option<f64>,
    pub number_format: Option<NumberFormat>,
    #[serde(default)]
    pub metadata: HashMap<String, String>,
}

impl WidgetItem {
    pub fn is_separator(&self) -> bool {
        self.kind == "separator"
    }

    /// Fills the terminal's width with space.
    pub fn is_flex_separator(&self) -> bool {
        self.kind == "flex-separator"
    }
}

impl Settings {
    /// For settings that passed the checks in settings_file.rs.
    pub fn from_value(settings: Value) -> Result<Self, Error> {
        let settings: Settings = serde_json::from_value(settings)
            .map_err(|error| Error::InvalidSettings(error.to_string()))?;
        if settings.has_update_message() {
            return Err(Error::UnsupportedSetting("updatemessage"));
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

    /// Reads settings that may leave out what the original demands, such as IDs.
    #[cfg(test)]
    pub fn parse(content: &str) -> Result<Self, Error> {
        let settings = crate::json::parse(content);
        Self::from_value(settings.map_err(|error| Error::InvalidSettings(error.to_string()))?)
    }

    /// Fails for an older version, which this port can't convert. Failing beats
    /// rendering something the original wouldn't.
    pub fn check_version(settings: &Value) -> Result<(), Error> {
        let is_older = settings.as_object().is_some_and(|members| {
            let version = members.get("version");
            version.is_none_or(|version| version.as_f64().is_some_and(|v| v < CURRENT_VERSION))
        });
        if is_older {
            return Err(Error::UnsupportedSetting("version other than 4"));
        }
        Ok(())
    }

    /// Whether the original would show a message below the status line.
    fn has_update_message(&self) -> bool {
        self.updatemessage.as_ref().is_some_and(|update| {
            let has_text =
                (update["message"].as_str()).is_some_and(|text| !js::trim(text).is_empty());
            has_text
                && update["remaining"]
                    .as_f64()
                    .is_some_and(|count| count > 0.0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(settings: &str) -> Error {
        Settings::parse(settings).expect_err(settings)
    }

    #[test]
    fn rejects_older_versions() {
        let check =
            |settings: &str| Settings::check_version(&serde_json::from_str(settings).unwrap());
        for settings in [r#"{"lines":[]}"#, r#"{"version":3,"lines":[]}"#] {
            let error = Error::UnsupportedSetting("version other than 4");
            assert_eq!(check(settings), Err(error), "{settings}");
        }
        for settings in [
            r#"{"version":4}"#,
            r#"{"version":5}"#,
            r#"{"version":"3"}"#,
            "[]",
        ] {
            assert_eq!(check(settings), Ok(()), "{settings}");
        }
    }

    #[test]
    fn rejects_an_update_message_that_would_show() {
        let settings = |update| format!(r#"{{"lines":[],"updatemessage":{update}}}"#);
        assert_eq!(
            error(&settings(r#"{"message":"x","remaining":1}"#)),
            Error::UnsupportedSetting("updatemessage")
        );
        for update in [
            "{}",
            r#"{"message":"x"}"#,
            r#"{"message":"x","remaining":0}"#,
            r#"{"message":" ","remaining":1}"#,
            r#"{"message":null,"remaining":1}"#,
        ] {
            assert!(Settings::parse(&settings(update)).is_ok(), "{update}");
        }
    }

    #[test]
    fn names_an_unsupported_option_with_its_widget() {
        let error = error(
            r#"{"version":4,"lines":[[{"type":"reset-timer","metadata":{"absolute":"true","timezone":"Asia/Tokyo"}}]]}"#,
        );
        assert_eq!(
            error.to_string(),
            "Unsupported option: reset-timer timezone"
        );
    }

    #[test]
    fn accepts_half_of_a_surrogate_pair() {
        let content = r#"{"version":4,"lines":[[{"type":"model","character":"\ud83d"}]]}"#;
        let settings = Settings::parse(content).unwrap();
        assert_eq!(settings.lines[0][0].character.as_deref(), Some("\u{fffd}"));
    }
}
