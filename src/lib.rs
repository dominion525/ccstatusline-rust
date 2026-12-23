//! Rust port of ccstatusline (https://github.com/sirmalloc/ccstatusline).

pub mod color;
pub mod js;
pub mod renderer;
pub mod settings;
pub mod status;
pub mod widgets;

use std::fmt;

use settings::Settings;
use status::StatusJson;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    NoInput,
    InvalidJson(String),
    InvalidStatus(String),
    InvalidSettings(String),
    UnsupportedSetting(&'static str),
    UnsupportedWidgets(Vec<String>),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoInput => write!(f, "No input received"),
            Error::InvalidJson(reason) => write!(f, "Error parsing JSON: {reason}"),
            Error::InvalidStatus(reason) => write!(f, "Invalid status JSON format: {reason}"),
            Error::InvalidSettings(reason) => write!(f, "Invalid settings.json: {reason}"),
            Error::UnsupportedSetting(name) => write!(f, "Unsupported setting: {name}"),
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

    let mut output = String::new();
    for line in &settings.lines {
        let rendered = renderer::render_line(line, &settings, &status);
        if js::trim(&color::strip_sgr(&rendered)).is_empty() {
            continue;
        }
        // The leading reset overrides Claude Code's dim styling, and no-break
        // spaces keep editors such as VS Code from trimming the line.
        output.push_str("\x1b[0m");
        output.push_str(&rendered.replace(' ', "\u{a0}"));
        output.push('\n');
    }
    Ok(output)
}
