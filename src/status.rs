//! The status JSON Claude Code sends on stdin.

use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use crate::Error;
use crate::js;
use crate::json;

#[derive(Debug, Default, Deserialize)]
pub struct StatusJson {
    #[serde(default, deserialize_with = "non_null")]
    pub model: Option<Model>,
    pub version: Option<String>,
    #[serde(default, deserialize_with = "non_null")]
    cwd: Option<String>,
    #[serde(default, deserialize_with = "nullable_object")]
    workspace: Option<Workspace>,
}

#[derive(Debug, Deserialize)]
struct Workspace {
    #[serde(default, deserialize_with = "non_null")]
    current_dir: Option<String>,
    #[serde(default, deserialize_with = "non_null")]
    project_dir: Option<String>,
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

/// An object or `null`. Serde alone would also read a struct from an array.
fn nullable_object<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Option::<Map<String, Value>>::deserialize(deserializer)?
        .map(|object| serde_json::from_value(Value::Object(object)))
        .transpose()
        .map_err(D::Error::custom)
}

impl StatusJson {
    /// The directory the session is in.
    pub fn working_directory(&self) -> Option<&str> {
        let workspace = self.workspace.as_ref();
        [
            self.cwd.as_deref(),
            workspace.and_then(|workspace| workspace.current_dir.as_deref()),
            workspace.and_then(|workspace| workspace.project_dir.as_deref()),
        ]
        .into_iter()
        .flatten()
        .find(|directory| !js::trim(directory).is_empty())
    }

    pub fn parse(input: &str) -> Result<Self, Error> {
        // Through `Value` so that a repeated key keeps its last value, as
        // JSON.parse does, instead of failing
        let value: Value =
            json::parse(input).map_err(|error| Error::InvalidJson(error.to_string()))?;
        if !value.is_object() {
            return Err(Error::InvalidStatus("expected an object".into()));
        }
        serde_json::from_value(value).map_err(|error| Error::InvalidStatus(error.to_string()))
    }
}

/// Ported from the resolveGitCwd tests in src/utils/__tests__/git.test.ts.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_first_directory_that_is_not_blank() {
        for (status, expected) in [
            (
                r#"{"cwd":"/cwd","workspace":{"current_dir":"/current","project_dir":"/project"}}"#,
                Some("/cwd"),
            ),
            (
                r#"{"workspace":{"current_dir":"/current","project_dir":"/project"}}"#,
                Some("/current"),
            ),
            (
                r#"{"workspace":{"project_dir":"/project"}}"#,
                Some("/project"),
            ),
            (
                r#"{"cwd":"   ","workspace":{"current_dir":"","project_dir":"/project"}}"#,
                Some("/project"),
            ),
            (r#"{"workspace":null}"#, None),
            ("{}", None),
        ] {
            let status = StatusJson::parse(status).unwrap();
            assert_eq!(status.working_directory(), expected);
        }
    }
}
