//! The status JSON Claude Code sends on stdin.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::Error;

#[derive(Debug, Default, Deserialize)]
pub struct StatusJson {
    #[serde(default, deserialize_with = "non_null")]
    pub model: Option<Model>,
    pub version: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Model {
    Name(String),
    Details {
        #[serde(default, deserialize_with = "non_null")]
        id: Option<String>,
        #[serde(default, deserialize_with = "non_null")]
        display_name: Option<String>,
    },
}

/// An optional field that may be absent but not `null`, as the original's
/// schema has it.
fn non_null<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

impl StatusJson {
    pub fn parse(input: &str) -> Result<Self, Error> {
        // Through `Value` so that a repeated key keeps its last value, as
        // JSON.parse does, instead of failing
        let value: Value =
            serde_json::from_str(input).map_err(|error| Error::InvalidJson(error.to_string()))?;
        if !value.is_object() {
            return Err(Error::InvalidStatus("expected an object".into()));
        }
        serde_json::from_value(value).map_err(|error| Error::InvalidStatus(error.to_string()))
    }
}
