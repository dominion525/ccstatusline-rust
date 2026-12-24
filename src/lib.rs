//! Rust port of ccstatusline (https://github.com/sirmalloc/ccstatusline).

mod blocks;
mod cache_file;
pub mod claude_settings;
pub mod color;
pub mod context;
mod context_window;
pub mod credentials;
mod custom_command;
mod daily_spend;
pub mod git;
mod git_remote;
pub mod git_review;
mod gradient;
pub mod http;
mod hyperlink;
pub mod jj;
pub mod js;
pub mod json;
mod memory;
pub mod node;
pub mod number_format;
mod powerline;
pub mod renderer;
mod repository_file;
mod service_status;
mod session_forecast;
pub mod settings;
pub mod skills;
pub mod status;
pub mod system;
pub mod terminal;
mod terminal_width;
#[cfg(test)]
mod test_support;
pub mod transcript;
pub mod usage;
mod usage_account;
pub mod usage_api;
pub mod usage_cache;
pub mod widgets;
mod width;

use std::fmt;

use context::Context;
use powerline::{Position, Powerline};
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

    let lines = settings.lines.iter();
    let texts: Vec<_> = lines
        .map(|items| renderer::widget_texts(items, &settings, &context))
        .collect();
    let columns = context.terminal_columns();
    let powerline = settings
        .powerline
        .enabled
        .then(|| Powerline::new(&settings, &texts, columns));

    let mut output = String::new();
    let mut position = Position::default();
    for (index, items) in settings.lines.iter().enumerate() {
        let (rendered, next_position) = match &powerline {
            Some(powerline) => powerline.render_line(index, position),
            None => (
                renderer::render_line(items, &texts[index], &settings, columns),
                position,
            ),
        };
        // Widgets are sanitized already; this is for separators and settings
        let rendered = terminal::sanitize(&rendered);
        if !terminal::has_visible_text(&rendered) {
            continue;
        }
        position = next_position;
        // The leading reset overrides Claude Code's dim styling
        output.push_str("\x1b[0m");
        output.push_str(&terminal::replace_spaces(&rendered));
        output.push('\n');
    }
    Ok(output)
}
