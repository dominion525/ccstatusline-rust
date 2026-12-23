//! Rust port of ccstatusline (https://github.com/sirmalloc/ccstatusline).

pub mod color;
pub mod context;
pub mod credentials;
pub mod git;
pub mod jj;
pub mod js;
pub mod json;
pub mod node;
pub mod number_format;
pub mod renderer;
pub mod settings;
pub mod status;
pub mod system;
pub mod terminal;
#[cfg(test)]
mod test_support;
pub mod transcript;
pub mod usage;
pub mod usage_cache;
pub mod widgets;

use std::fmt;

use context::Context;
use settings::Settings;
use status::StatusJson;
use system::RealSystem;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    NoInput,
    InvalidJson(String),
    InvalidStatus(String),
    InvalidSettings(String),
    UnsupportedSetting(&'static str),
    UnsupportedWidgets(Vec<String>),
    UnsupportedOption { kind: String, option: &'static str },
    UnsupportedUsageApi,
    UnsupportedConfigDir,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoInput => write!(f, "No input received"),
            Error::InvalidJson(reason) => write!(f, "Error parsing JSON: {reason}"),
            Error::InvalidStatus(reason) => write!(f, "Invalid status JSON format: {reason}"),
            Error::InvalidSettings(reason) => write!(f, "Invalid settings.json: {reason}"),
            Error::UnsupportedSetting(name) => write!(f, "Unsupported setting: {name}"),
            Error::UnsupportedOption { kind, option } => {
                write!(f, "Unsupported option: {kind} {option}")
            }
            Error::UnsupportedUsageApi => write!(f, "Unsupported: asking the usage API"),
            Error::UnsupportedConfigDir => {
                write!(
                    f,
                    "Unsupported: this path of Claude Code's config directory"
                )
            }
            Error::UnsupportedWidgets(kinds) => {
                write!(f, "Unsupported widgets: {}", kinds.join(", "))
            }
        }
    }
}

/// Renders the status line for Claude Code's status JSON, one output line per
/// configured line that has visible text.
pub fn render(input: &str, settings: &str) -> Result<String, Error> {
    if js::trim(input).is_empty() {
        return Err(Error::NoInput);
    }
    let status = StatusJson::parse(input)?;
    let settings = Settings::parse(settings)?;
    let context = Context::new(&status, &settings, &RealSystem)?;

    let mut output = String::new();
    for line in &settings.lines {
        let rendered = renderer::render_line(line, &settings, &context);
        // Widgets are sanitized already; this is for separators and settings
        let rendered = terminal::sanitize(&rendered);
        if !terminal::has_visible_text(&rendered) {
            continue;
        }
        // The leading reset overrides Claude Code's dim styling
        output.push_str("\x1b[0m");
        output.push_str(&terminal::replace_spaces(&rendered));
        output.push('\n');
    }
    Ok(output)
}
