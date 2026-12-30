//! Rust port of ccstatusline (https://github.com/sirmalloc/ccstatusline).

mod blocks;
mod cache_file;
pub mod claude_hooks;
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
pub mod gradient;
pub mod http;
mod hyperlink;
pub mod installation;
pub mod jj;
pub mod js;
pub mod json;
pub mod latest_version;
mod memory;
mod migrations;
pub mod node;
pub mod number_format;
mod powerline;
pub mod preview;
pub mod renderer;
mod repository_file;
mod service_status;
mod session_forecast;
pub mod settings;
pub mod settings_file;
pub mod skills;
pub mod status;
pub mod system;
pub mod terminal;
mod terminal_width;
#[cfg(test)]
mod test_support;
pub mod time_zone;
pub mod transcript;
pub mod usage;
mod usage_account;
pub mod usage_api;
pub mod usage_cache;
pub mod widgets;
pub mod width;
#[cfg(windows)]
pub mod windows;

use std::fmt;
use std::io;
use std::path::Path;

use color::Style;
use context::Context;
pub use powerline::themes;
use powerline::{Position, Powerline};
use settings::Settings;
use settings_file::{Loaded, Update};
use status::StatusJson;
use system::RealSystem;

/// The version of this port, and the release of ccstatusline that it follows.
pub const VERSION: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    " (compatible with ccstatusline 2.2.34)"
);

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    NoInput,
    InvalidJson(String),
    InvalidStatus(String),
    InvalidSettings(String),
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
            Error::UnsupportedOption { kind, option } => {
                write!(f, "Unsupported option: {kind} {option}")
            }
            Error::UnsupportedConfigDir => {
                write!(
                    f,
                    "Unsupported: this path of Claude Code's config directory"
                )
            }
        }
    }
}

/// What to print, and what to do after that.
pub struct Rendered {
    pub text: String,
    update: Option<Update>,
}

impl Rendered {
    /// Saves that the message about an update was shown, if there is one. As the
    /// original does with each save, this also brings the hooks up to date.
    pub fn finish(&self, settings_path: &Path) -> io::Result<()> {
        match &self.update {
            Some(update) => {
                if update.count_down(settings_path)? {
                    claude_hooks::sync(update.settings(), settings_path, &RealSystem);
                }
                Ok(())
            }
            None => Ok(()),
        }
    }
}

/// Renders the status line for Claude Code's status JSON, one output line per
/// configured line that has visible text.
pub fn render(input: &str, settings_path: &Path) -> Result<Rendered, Error> {
    if js::trim(input).is_empty() {
        return Err(Error::NoInput);
    }
    let status = StatusJson::parse(input)?;
    let Loaded {
        settings,
        is_fallback,
        update,
    } = settings_file::load(settings_path)?;
    let context = Context::new(&status, &settings, &RealSystem)?;

    let mut warning = is_fallback.then(|| {
        let red = Style {
            foreground: Some("red"),
            ..Style::default()
        };
        color::apply("⚠ invalid config", red, settings.color_level)
    });
    let mut output = String::new();
    for line in visible_lines(&settings, &context) {
        // The leading reset overrides Claude Code's dim styling
        output.push_str("\x1b[0m");
        if let Some(warning) = warning.take() {
            output.push_str(&terminal::replace_spaces(&(warning + " | ")));
        }
        output.push_str(&terminal::replace_spaces(&line));
        output.push('\n');
    }
    // No line to put it on
    if let Some(warning) = warning {
        output = format!("\x1b[0m{}\n", terminal::replace_spaces(&warning));
    }
    if let Some(update) = &update {
        output.push_str(&terminal::sanitize(&update.message));
        output.push('\n');
    }
    Ok(Rendered {
        text: output,
        update,
    })
}

/// The configured lines that have visible text.
fn visible_lines(settings: &Settings, context: &Context) -> Vec<String> {
    let lines = settings.lines.iter();
    let texts: Vec<_> = lines
        .map(|items| renderer::widget_texts(items, context))
        .collect();
    let columns = context.terminal_columns();
    let powerline = settings
        .powerline
        .enabled
        .then(|| Powerline::new(settings, &texts, columns));

    let mut visible = Vec::new();
    let mut position = Position::default();
    for (index, items) in settings.lines.iter().enumerate() {
        let (rendered, next_position) = match &powerline {
            Some(powerline) => powerline.render_line(index, position),
            None => (
                renderer::render_line(items, &texts[index], settings, columns),
                position,
            ),
        };
        // Widgets are sanitized already; this is for separators and settings
        let rendered = terminal::sanitize(&rendered);
        if terminal::has_visible_text(&rendered) {
            position = next_position;
            visible.push(rendered.into_owned());
        }
    }
    visible
}
