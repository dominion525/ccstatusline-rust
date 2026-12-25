//! What the status line would look like, for the configuration screen.
//!
//! Widgets render a sample session, which has the values that the original's
//! preview shows. Some of those contradict each other, so the session differs
//! with the widget.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::context::Context;
use crate::git::{CONFLICTS_KEY, Git};
use crate::http::{Request, Response};
use crate::service_status::ServiceStatus;
use crate::session_forecast::Forecast;
use crate::settings::{Settings, WidgetItem};
use crate::status::StatusJson;
use crate::system::{Invocation, RunError, System};
use crate::transcript::{Compactions, TokenMetrics, TokenTotals, Transcript};
use crate::usage::{ExtraUsage, Limit, Limits, SESSION_MS, Usage, WEEK_MS, Window};
use crate::visible_lines;
use crate::widgets::{Widget, is_flag_enabled, usage_bar};

/// 2026-03-12T04:00:00Z, in milliseconds since the Unix epoch.
const NOW_MS: f64 = 1_773_288_000_000.0;

const MINUTE_MS: f64 = 60_000.0;
const HOUR_MS: f64 = 60.0 * MINUTE_MS;

/// The configured lines that have visible text, in a terminal that wide. Runs
/// no program, sends no request and reads nothing of the user's.
pub fn lines(settings: &Settings, columns: usize) -> Vec<String> {
    let status = sample_status("");
    let transcript = Transcript::default();
    let context = Context::preview(&status, settings, &NoSystem, transcript, Some(columns));
    visible_lines(settings, &context)
}

/// The widget's text in its sample session. The states in which it hides don't
/// count there, so that it can be seen, nor do the weekends of the month.
pub fn widget_text(widget: &dyn Widget, item: &WidgetItem, context: &Context) -> Option<String> {
    let mut item = item.clone();
    // This one hides parts of its text
    if !matches!(item.kind.as_str(), "git-review" | "git-pr") {
        item.metadata.remove("hide");
    }
    item.metadata.remove("weekdaysOnly");
    let status = sample_status(&item.kind);
    let mut context = Context::preview(
        &status,
        context.settings,
        &NoSystem,
        sample_transcript(&item.kind),
        context.terminal_columns(),
    );
    context.git = sample_git(&item);
    context.usage = Some(sample_usage(&item));
    context.account_email = Some("you@example.com".into());
    context.service_status = Some(ServiceStatus::sample(NOW_MS));
    widget.preview(&item, &context)
}

fn sample_status(kind: &str) -> StatusJson {
    let now = NOW_MS / 1000.0;
    let usage = |input: u32, read: u32, creation: u32| {
        json!({
            "current_usage": {
                "input_tokens": input,
                "cache_read_input_tokens": read,
                "cache_creation_input_tokens": creation,
            }
        })
    };
    let context_window = match kind {
        "cache-hit-rate" => usage(0, 87, 13),
        "cache-read" | "cache-write" => usage(3750, 12_000, 3000),
        "context-length" => usage(18_600, 0, 0),
        "context-percentage" => json!({"used_percentage": 9.3}),
        // 11.6 % of what fits before a compaction
        "context-percentage-usable" => usage(18_560, 0, 0),
        _ => json!({"context_window_size": 200_000, "used_percentage": 25}),
    };
    let duration_ms = match kind {
        "session-cost-rate" => 1_800_000,
        _ => 8_100_000,
    };
    let prompt_cache = match kind {
        "cache-timer" => json!({"ttl": "5m", "expires_at": now + 292.0}),
        _ => json!({
            "requests": 14,
            "misses": 2,
            "miss_recache_tokens": 310_200,
            "last_miss_at": now - 180.0,
            "last_miss_cause": {"causes": ["tools_changed"], "tools_added": 2},
            "recache_tokens_if_cold": 45_000,
        }),
    };
    let status: Value = json!({
        "session_id": "preview-session-id",
        "cwd": "/Users/example/Documents/Projects/my-project",
        "model": "Claude",
        "version": "1.0.0",
        "output_style": {"name": "default"},
        "effort": {"level": "high"},
        "vim": {"mode": "NORMAL"},
        "fast_mode": true,
        "cost": {
            "total_cost_usd": 2.45,
            "total_duration_ms": duration_ms,
            "total_api_duration_ms": duration_ms,
        },
        "context_window": context_window,
        "prompt_cache": prompt_cache,
        "rate_limits": {
            "spend_limit": {"used_percentage": 40, "used_usd": 314.12, "limit_usd": 500},
        },
        "worktree": {
            "name": "my-feature",
            "branch": "wt-my-feature",
            "original_branch": "main",
        },
    });
    StatusJson::parse(&status.to_string()).expect("a valid sample")
}

fn sample_usage(item: &WidgetItem) -> Usage {
    let shows_bar = usage_bar::is_shown(item);
    let limit = |used_percent, left_ms| Limit {
        used_percent: Some(used_percent),
        resets_at_ms: Some(NOW_MS + left_ms),
    };
    // Halfway, where the cursor is
    let mut limits = Limits::from_fn(|window| match window {
        Window::Session => limit(20.0, SESSION_MS / 2.0),
        Window::Weekly => limit(12.0, WEEK_MS / 2.0),
        Window::Sonnet => limit(8.0, WEEK_MS / 2.0),
        Window::Opus | Window::Fable => limit(4.0, WEEK_MS / 2.0),
    });
    match item.kind.as_str() {
        "block-timer" if shows_bar => limits.session = limit(20.0, 0.261 * SESSION_MS),
        "block-timer" => limits.session = limit(20.0, 75.0 * MINUTE_MS),
        "reset-timer" => limits.session = limit(20.0, 4.5 * HOUR_MS),
        "weekly-reset-timer" if shows_bar => limits.weekly = limit(12.0, 0.9 * WEEK_MS),
        // 2026-03-15T08:30:00Z
        "weekly-reset-timer" if is_flag_enabled(item, "absolute") => {
            limits.weekly = limit(12.0, 76.5 * HOUR_MS);
        }
        "weekly-reset-timer" => limits.weekly = limit(12.0, 36.5 * HOUR_MS),
        // The other half takes as long as the first
        "weekly-limit-timer" => limits.weekly = limit(50.0, WEEK_MS - 37.0 * HOUR_MS),
        "fable-weekly-limit-timer" => limits.fable = limit(50.0, WEEK_MS - 52.0 * HOUR_MS),
        _ => {}
    }
    limits.extra = ExtraUsage {
        is_enabled: Some(true),
        limit_cents: Some(400_000.0),
        used_cents: Some(10_600.0),
        utilization: Some(2.6),
        currency: None,
    };
    Usage {
        limits,
        forecast: Some(Forecast {
            current_percent: 20.0,
            projected_percent: 100.0,
            limit_in_ms: Some(73.0 * MINUTE_MS),
        }),
        spent_today_cents: Some(4610.0),
        ..Usage::default()
    }
}

fn sample_git(item: &WidgetItem) -> Git<'static> {
    let status = match item.kind.as_str() {
        "git-clean-status" => "",
        "git-status" => "M  a\0 M b\0",
        _ => "M  a\0M  b\0M  c\0 M d\0 M e\0?? f\0",
    };
    let is_cut = item.max_width.is_some_and(|columns| columns > 0.0);
    let branch = if is_cut {
        "refs/heads/feature/long-branch-name"
    } else {
        "refs/heads/main"
    };
    let upstream = match item.kind.as_str() {
        "git-upstream-owner" => "https://github.com/upstream-owner/repo.git",
        _ => "https://github.com/upstream-owner/upstream-repo.git",
    };
    let outputs = [
        ("rev-parse --is-inside-work-tree", "true"),
        ("rev-parse --git-dir --git-common-dir", ".git\n.git"),
        ("rev-parse --short HEAD", "a1b2c3d"),
        ("symbolic-ref HEAD", branch),
        ("status --porcelain -z", status),
        (
            "diff --shortstat",
            " 1 file changed, 42 insertions(+), 10 deletions(-)",
        ),
        ("diff --cached --shortstat", ""),
        ("rev-list --left-right --count HEAD...@{upstream}", "2\t3"),
        (CONFLICTS_KEY, "100644 0 1\ta\x00100644 0 1\tb\0"),
        (
            "remote get-url -- origin",
            "https://github.com/owner/repo.git",
        ),
        ("remote get-url -- upstream", upstream),
    ];
    Git::with_outputs(&NoSystem, &outputs)
}

fn sample_transcript(kind: &str) -> Transcript {
    let [input, output, cache_read, cache_creation] = match kind {
        "cache-hit-rate" => [0.0, 0.0, 87.0, 13.0],
        "cache-read" | "cache-write" => [3750.0, 0.0, 12_000.0, 3000.0],
        _ => [15_200.0, 3400.0, 12_000.0, 0.0],
    };
    Transcript {
        tokens: TokenMetrics {
            totals: TokenTotals {
                input,
                output,
                cache_read,
                cache_creation,
            },
            ..TokenMetrics::default()
        },
        compactions: Compactions {
            auto: 1,
            manual: 1,
            unknown: 0,
            reclaimed_tokens: 120_000.0,
        },
        speed: None,
    }
}

/// A system without programs or a network, at a time that stands still.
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
        NOW_MS
    }

    fn home_dir(&self) -> Option<PathBuf> {
        Some("/Users/example".into())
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

    /// The samples are from scripts/record_previews.ts.
    #[test]
    fn shows_what_the_original_does() {
        let cases = include_str!("../tests/fixtures/previews.json");
        let cases: Vec<Value> = serde_json::from_str(cases).unwrap();
        let mut differences = Vec::new();
        for case in &cases {
            let item = &case["item"];
            let settings = json!({"version": 4, "lines": [[item]]}).to_string();
            let settings = Settings::parse(&settings).unwrap();
            let status = sample_status("");
            let transcript = Transcript::default();
            let context = Context::preview(&status, &settings, &NoSystem, transcript, Some(120));
            let text = crate::renderer::widget_texts(&settings.lines[0], &context).remove(0);
            // An empty text shows nothing either
            let expected = case["text"].as_str().filter(|text| !text.is_empty());
            if text.as_deref() != expected {
                differences.push(format!("{item}: {text:?}, not {expected:?}"));
            }
        }
        assert_eq!(cases.len(), 2824);
        assert!(differences.is_empty(), "{}", differences.join("\n"));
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
