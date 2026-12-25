//! What the status line would look like, for the configuration screen.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::context::Context;
use crate::http::{Request, Response};
use crate::settings::Settings;
use crate::status::StatusJson;
use crate::system::{Invocation, RunError, System};
use crate::visible_lines;

/// A session with the original's sample values, for the widgets that show what
/// the status has.
const STATUS: &str = r#"{
    "model": {"id": "claude", "display_name": "Claude"},
    "version": "1.0.0",
    "output_style": {"name": "default"},
    "cost": {"total_cost_usd": 2.45, "total_duration_ms": 8100000},
    "context_window": {"context_window_size": 200000, "used_percentage": 25}
}"#;

/// The configured lines that have visible text, in a terminal that wide. Runs
/// no program, sends no request and reads nothing of the user's.
pub fn lines(settings: &Settings, columns: usize) -> Vec<String> {
    let status = StatusJson::parse(STATUS).expect("a valid sample");
    let context = Context::preview(&status, settings, &NoSystem, columns);
    visible_lines(settings, &context)
}

/// A system without programs, a network or a home directory.
struct NoSystem;

impl System for NoSystem {
    fn run_bytes(&self, _invocation: &Invocation) -> Result<Vec<u8>, RunError> {
        Err(RunError::Failed)
    }

    fn start_self(&self, _args: &[&str]) -> bool {
        false
    }

    fn http_get(&self, _request: &Request) -> Option<Response> {
        None
    }

    fn now_ms(&self) -> f64 {
        let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH);
        since_epoch.map_or(0.0, |time| time.as_millis() as f64)
    }

    fn home_dir(&self) -> Option<PathBuf> {
        None
    }

    fn username(&self) -> Option<String> {
        None
    }

    fn is_macos(&self) -> bool {
        false
    }

    fn env(&self, _name: &str) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::strip_sequences;

    fn preview(lines: &str, columns: usize) -> Vec<String> {
        let settings = format!(r#"{{"version":4,"lines":{lines}}}"#);
        let settings = Settings::parse(&settings).unwrap();
        let lines = super::lines(&settings, columns);
        lines.iter().map(|line| strip_sequences(line)).collect()
    }

    #[test]
    fn shows_samples_on_the_lines_with_text() {
        let lines = r#"[
            [{"type":"model"},{"type":"separator"},{"type":"version"}],
            [],
            [{"type":"session-cost"},{"type":"separator"},{"type":"session-clock"}],
            [{"type":"terminal-width"}]
        ]"#;
        assert_eq!(
            preview(lines, 80),
            [
                "Model: Claude | v1.0.0",
                "Cost: $2.45 | Session: 2hr 15m",
                "Term: 80",
            ]
        );
    }

    #[test]
    fn names_commands_instead_of_running_them() {
        let command = |options: &str| {
            let lines = format!(r#"[[{{"type":"custom-command"{options}}}]]"#);
            preview(&lines, 80).concat()
        };
        assert_eq!(command(""), "[No command]");
        assert_eq!(command(r#","commandPath":"echo hi""#), "[cmd: echo hi]");
        assert_eq!(
            command(r#","commandPath":"0123456789abcdefghijk""#),
            "[cmd: 0123456789abcdefghij...]"
        );
    }

    #[test]
    fn fits_the_terminal() {
        let lines = r#"[[{"type":"custom-text","customText":"0123456789abcdef"}]]"#;
        assert_eq!(preview(lines, 16).concat(), "01234567...");
    }
}
