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
    pub cwd: Option<String>,
    #[serde(default, deserialize_with = "nullable_object")]
    workspace: Option<Workspace>,
    #[serde(default, deserialize_with = "non_null")]
    pub transcript_path: Option<String>,
    #[serde(default, deserialize_with = "nullable_object")]
    pub context_window: Option<ContextWindow>,
    #[serde(default, deserialize_with = "nullable_object")]
    rate_limits: Option<RateLimits>,
    #[serde(default, deserialize_with = "nullable_object")]
    cost: Option<Cost>,
    #[serde(default, deserialize_with = "nullable_object")]
    pub worktree: Option<Worktree>,
    #[serde(default, deserialize_with = "non_null")]
    pub session_id: Option<String>,
    #[serde(default, deserialize_with = "nullable_object")]
    output_style: Option<OutputStyle>,
    #[serde(default, deserialize_with = "nullable_object")]
    vim: Option<Vim>,
    #[serde(default, deserialize_with = "tolerant")]
    pub fast_mode: Option<bool>,
    #[serde(default, deserialize_with = "tolerant_object")]
    pub prompt_cache: Option<PromptCache>,
    #[serde(default, deserialize_with = "nullable_object")]
    effort: Option<Effort>,
    /// As it arrived.
    #[serde(skip)]
    source: String,
}

#[derive(Debug, Deserialize)]
struct Effort {
    /// `Some(None)` for `null`, which isn't the same as no level.
    #[serde(default, deserialize_with = "non_null")]
    level: Option<Option<String>>,
}

/// What Claude Code says of the main conversation's prompt cache. The original
/// ignores any of it that has an unknown form, instead of the whole status.
#[derive(Debug, Deserialize)]
pub struct PromptCache {
    /// Whether it still holds the conversation.
    #[serde(default, deserialize_with = "tolerant")]
    pub warm: Option<bool>,
    /// Whether the session used it at all.
    #[serde(default, deserialize_with = "tolerant")]
    pub caching_observed: Option<bool>,
    /// `5m` or `1h`.
    #[serde(default, deserialize_with = "tolerant")]
    pub ttl: Option<String>,
    /// In seconds since the Unix epoch.
    #[serde(default, deserialize_with = "tolerant_number")]
    pub expires_at: Option<f64>,
    /// What the next request writes to it if it has expired by then.
    #[serde(default, deserialize_with = "tolerant_number")]
    pub recache_tokens_if_cold: Option<f64>,
    #[serde(default, deserialize_with = "tolerant_number")]
    pub requests: Option<f64>,
    #[serde(default, deserialize_with = "tolerant_number")]
    pub misses: Option<f64>,
    /// What the misses wrote to the cache.
    #[serde(default, deserialize_with = "tolerant_number")]
    pub miss_recache_tokens: Option<f64>,
    /// In seconds since the Unix epoch.
    #[serde(default, deserialize_with = "tolerant_number")]
    pub last_miss_at: Option<f64>,
    #[serde(default, deserialize_with = "tolerant_object")]
    pub last_miss_cause: Option<MissCause>,
}

/// The likely causes of a cache miss, and by how much some things changed.
#[derive(Debug, Deserialize)]
pub struct MissCause {
    #[serde(default, deserialize_with = "tolerant")]
    pub causes: Vec<String>,
    #[serde(default, deserialize_with = "tolerant_number")]
    pub tools_added: Option<f64>,
    #[serde(default, deserialize_with = "tolerant_number")]
    pub tools_removed: Option<f64>,
    #[serde(default, deserialize_with = "tolerant_number")]
    pub system_char_delta: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct Cost {
    #[serde(default, deserialize_with = "non_null")]
    total_cost_usd: Option<CoercedNumber>,
    #[serde(default, deserialize_with = "non_null")]
    total_duration_ms: Option<CoercedNumber>,
    #[serde(default, deserialize_with = "non_null")]
    total_api_duration_ms: Option<CoercedNumber>,
    #[serde(default, deserialize_with = "non_null", rename = "total_lines_added")]
    _total_lines_added: Option<CoercedNumber>,
    #[serde(default, deserialize_with = "non_null", rename = "total_lines_removed")]
    _total_lines_removed: Option<CoercedNumber>,
}

#[derive(Debug, Deserialize)]
struct OutputStyle {
    #[serde(default, deserialize_with = "non_null")]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Vim {
    #[serde(default, deserialize_with = "non_null")]
    mode: Option<String>,
}

/// The worktree Claude Code made for the session.
#[derive(Debug, Deserialize)]
pub struct Worktree {
    #[serde(default, deserialize_with = "non_null")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "non_null", rename = "path")]
    _path: Option<String>,
    #[serde(default, deserialize_with = "non_null")]
    pub branch: Option<String>,
    #[serde(default, deserialize_with = "non_null", rename = "original_cwd")]
    _original_cwd: Option<String>,
    /// The branch the session was on before.
    #[serde(default, deserialize_with = "non_null")]
    pub original_branch: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RateLimits {
    #[serde(default, deserialize_with = "non_null_object")]
    five_hour: Option<RateLimit>,
    #[serde(default, deserialize_with = "non_null_object")]
    seven_day: Option<RateLimit>,
    #[serde(default, deserialize_with = "nullable_object")]
    seven_day_sonnet: Option<RateLimit>,
    #[serde(default, deserialize_with = "nullable_object")]
    seven_day_opus: Option<RateLimit>,
    #[serde(default, deserialize_with = "nullable_object")]
    spend_limit: Option<SpendLimit>,
}

#[derive(Debug, Deserialize)]
pub struct SpendLimit {
    used_percentage: Option<CoercedNumber>,
    used_usd: Option<CoercedNumber>,
    limit_usd: Option<CoercedNumber>,
    // Not used, but the original rejects a wrong type
    #[serde(rename = "resets_at")]
    _resets_at: Option<CoercedNumber>,
    #[serde(rename = "period")]
    _period: Option<String>,
}

impl SpendLimit {
    pub fn used_percentage(&self) -> Option<f64> {
        self.used_percentage.map(|CoercedNumber(percent)| percent)
    }

    pub fn used_usd(&self) -> Option<f64> {
        self.used_usd.map(|CoercedNumber(dollars)| dollars)
    }

    pub fn limit_usd(&self) -> Option<f64> {
        self.limit_usd.map(|CoercedNumber(dollars)| dollars)
    }
}

#[derive(Debug, Deserialize)]
pub struct RateLimit {
    used_percentage: Option<CoercedNumber>,
    resets_at: Option<CoercedNumber>,
}

impl RateLimit {
    pub fn used_percentage(&self) -> Option<f64> {
        self.used_percentage.map(|CoercedNumber(percent)| percent)
    }

    /// In seconds since the Unix epoch.
    pub fn resets_at(&self) -> Option<f64> {
        self.resets_at.map(|CoercedNumber(seconds)| seconds)
    }
}

#[derive(Debug, Deserialize)]
pub struct ContextWindow {
    context_window_size: Option<CoercedNumber>,
    total_input_tokens: Option<CoercedNumber>,
    total_output_tokens: Option<CoercedNumber>,
    current_usage: Option<CurrentUsage>,
    used_percentage: Option<CoercedNumber>,
    #[serde(rename = "remaining_percentage")]
    _remaining_percentage: Option<CoercedNumber>,
}

/// The tokens of the last response, which are what the context holds.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum CurrentUsage {
    Total(CoercedNumber),
    Counts {
        #[serde(default, deserialize_with = "non_null")]
        input_tokens: Option<CoercedNumber>,
        #[serde(default, deserialize_with = "non_null", rename = "output_tokens")]
        _output_tokens: Option<CoercedNumber>,
        #[serde(default, deserialize_with = "non_null")]
        cache_creation_input_tokens: Option<CoercedNumber>,
        #[serde(default, deserialize_with = "non_null")]
        cache_read_input_tokens: Option<CoercedNumber>,
    },
}

/// The tokens of a prompt, by how the cache served them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PromptTokens {
    /// Neither read from the cache nor written to it.
    pub input: f64,
    pub cache_read: f64,
    pub cache_creation: f64,
}

impl ContextWindow {
    pub fn size(&self) -> Option<f64> {
        let CoercedNumber(size) = self.context_window_size?;
        (size > 0.0).then_some(size)
    }

    fn prompt_tokens(&self) -> Option<PromptTokens> {
        let Some(CurrentUsage::Counts {
            input_tokens,
            cache_creation_input_tokens,
            cache_read_input_tokens,
            ..
        }) = &self.current_usage
        else {
            return None;
        };
        let count =
            |tokens: &Option<CoercedNumber>| tokens.map_or(0.0, CoercedNumber::at_least_zero);
        Some(PromptTokens {
            input: count(input_tokens),
            cache_read: count(cache_read_input_tokens),
            cache_creation: count(cache_creation_input_tokens),
        })
    }

    /// The tokens in the context. Output only gets there with the next request.
    pub fn used_tokens(&self) -> Option<f64> {
        if let Some(tokens) = self.prompt_tokens() {
            return Some(tokens.input + tokens.cache_creation + tokens.cache_read);
        }
        match &self.current_usage {
            Some(CurrentUsage::Total(tokens)) => Some(tokens.at_least_zero()),
            _ => Some(self.used_percentage?.at_least_zero() / 100.0 * self.size()?),
        }
    }

    /// The percentage of the window that the context fills, from 0 to 100.
    pub fn used_percent(&self) -> Option<f64> {
        let percent = match self.used_percentage {
            Some(percent) => percent.at_least_zero(),
            None => self.used_tokens()? / self.size()? * 100.0,
        };
        Some(percent.min(100.0))
    }
}

/// A number, or a string that JavaScript converts to a finite one.
#[derive(Debug, Clone, Copy)]
struct CoercedNumber(f64);

impl CoercedNumber {
    /// The number, or 0 for a negative one.
    fn at_least_zero(self) -> f64 {
        self.0.max(0.0)
    }
}

impl<'de> Deserialize<'de> for CoercedNumber {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        value
            .as_f64()
            .or_else(|| js::parse_number(value.as_str()?).filter(|number| number.is_finite()))
            .map(CoercedNumber)
            .ok_or_else(|| D::Error::custom("expected a number"))
    }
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

fn non_null_object<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    json::object(deserializer).map(Some)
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

/// The default for a value of another type.
fn tolerant<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

fn tolerant_number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
    let number: Option<CoercedNumber> = tolerant(deserializer)?;
    Ok(number.map(|CoercedNumber(number)| number))
}

fn tolerant_object<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let value = Value::deserialize(deserializer)?;
    Ok(nullable_object(value).unwrap_or_default())
}

impl StatusJson {
    /// The thinking effort, if the status has it; `Some(None)` for the default.
    pub fn effort_level(&self) -> Option<Option<&str>> {
        let level = self.effort.as_ref()?.level.as_ref()?;
        Some(level.as_deref())
    }

    /// The tokens of the last response's prompt.
    pub fn prompt_tokens(&self) -> Option<PromptTokens> {
        self.context_window.as_ref()?.prompt_tokens()
    }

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

    /// The directory whose settings Claude Code uses.
    pub fn settings_directory(&self) -> Option<&str> {
        let workspace = self.workspace.as_ref();
        [
            workspace.and_then(|workspace| workspace.project_dir.as_deref()),
            self.cwd.as_deref(),
            workspace.and_then(|workspace| workspace.current_dir.as_deref()),
        ]
        .into_iter()
        .flatten()
        .find(|directory| !js::trim(directory).is_empty())
    }

    /// The input tokens Claude Code itself counts for the session.
    pub fn total_input_tokens(&self) -> Option<f64> {
        let tokens = self.context_window.as_ref()?.total_input_tokens?;
        Some(tokens.at_least_zero())
    }

    /// The output tokens Claude Code itself counts for the session.
    pub fn total_output_tokens(&self) -> Option<f64> {
        let tokens = self.context_window.as_ref()?.total_output_tokens?;
        Some(tokens.at_least_zero())
    }

    /// What the session cost so far, in US dollars.
    pub fn total_cost(&self) -> Option<f64> {
        let CoercedNumber(dollars) = self.cost.as_ref()?.total_cost_usd?;
        Some(dollars)
    }

    /// How long the session has lasted.
    pub fn total_duration_ms(&self) -> Option<f64> {
        let CoercedNumber(ms) = self.cost.as_ref()?.total_duration_ms?;
        (ms >= 0.0).then_some(ms)
    }

    /// How long Claude spent working in the session.
    pub fn api_duration_ms(&self) -> Option<f64> {
        let CoercedNumber(ms) = self.cost.as_ref()?.total_api_duration_ms?;
        Some(ms)
    }

    /// The name of the output style, unless it is empty.
    pub fn output_style(&self) -> Option<&str> {
        let name = self.output_style.as_ref()?.name.as_deref()?;
        (!name.is_empty()).then_some(name)
    }

    pub fn vim_mode(&self) -> Option<&str> {
        self.vim.as_ref()?.mode.as_deref()
    }

    pub fn session_limit(&self) -> Option<&RateLimit> {
        self.rate_limits.as_ref()?.five_hour.as_ref()
    }

    pub fn weekly_limit(&self) -> Option<&RateLimit> {
        self.rate_limits.as_ref()?.seven_day.as_ref()
    }

    pub fn sonnet_limit(&self) -> Option<&RateLimit> {
        self.rate_limits.as_ref()?.seven_day_sonnet.as_ref()
    }

    pub fn opus_limit(&self) -> Option<&RateLimit> {
        self.rate_limits.as_ref()?.seven_day_opus.as_ref()
    }

    pub fn spend_limit(&self) -> Option<&SpendLimit> {
        self.rate_limits.as_ref()?.spend_limit.as_ref()
    }

    pub fn parse(input: &str) -> Result<Self, Error> {
        // Through `Value` so that a repeated key keeps its last value, as
        // JSON.parse does, instead of failing
        let value: Value =
            json::parse(input).map_err(|error| Error::InvalidJson(error.to_string()))?;
        if !value.is_object() {
            return Err(Error::InvalidStatus("expected an object".into()));
        }
        let status: StatusJson = serde_json::from_value(value)
            .map_err(|error| Error::InvalidStatus(error.to_string()))?;
        Ok(StatusJson {
            source: input.to_owned(),
            ..status
        })
    }

    /// The JSON as it arrived, with the terminal's width if that is known.
    pub fn with_terminal_width(&self, columns: Option<usize>) -> String {
        let width = columns.map(|columns| ("terminal_width", columns.to_string()));
        json::stringify_again(&self.source, width).unwrap_or_default()
    }
}

/// Ported from the resolveGitCwd tests in src/utils/__tests__/git.test.ts.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_token_counts_as_numbers_or_numeric_strings() {
        for (tokens, expected) in [
            ("12", Some(12.0)),
            ("-1", Some(0.0)),
            ("null", None),
            (r#"" 0x10 ""#, Some(16.0)),
        ] {
            let status = format!(r#"{{"context_window":{{"total_input_tokens":{tokens}}}}}"#);
            let status = StatusJson::parse(&status).unwrap();
            assert_eq!(status.total_input_tokens(), expected, "{tokens}");
        }
        for tokens in [r#""""#, r#""x""#, r#""Infinity""#, "true", "{}"] {
            let status = format!(r#"{{"context_window":{{"total_input_tokens":{tokens}}}}}"#);
            assert!(StatusJson::parse(&status).is_err(), "{tokens}");
        }
    }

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
