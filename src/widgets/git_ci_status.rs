use super::{Widget, is_hidden, render_in_work_tree};
use crate::context::Context;
use crate::git_review::{Checks, Review};
use crate::js;
use crate::settings::WidgetItem;

/// Shows how the checks of the branch's pull request are doing.
pub struct GitCiStatus;

impl Widget for GitCiStatus {
    fn default_color(&self) -> &'static str {
        "green"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        render_in_work_tree(item, context, || {
            match context.review().and_then(|review| review.checks.as_ref()) {
                Some(checks) => Some(text(item, checks)),
                None => (!is_hidden(item, "no-data")).then(|| "-".to_owned()),
            }
        })
    }

    fn preview(&self, item: &WidgetItem, _context: &Context) -> Option<String> {
        Some(text(item, Review::sample().checks.as_ref()?))
    }
}

fn text(item: &WidgetItem, checks: &Checks) -> String {
    if item.raw_value {
        checks.state.clone()
    } else {
        describe(checks)
    }
}

fn describe(checks: &Checks) -> String {
    let counts = [
        ("✗", checks.failing),
        ("●", checks.pending),
        ("✓", checks.success),
    ];
    let parts: Vec<_> = (counts.iter())
        .filter(|(_, count)| *count > 0.0)
        .map(|(symbol, count)| format!("{symbol}{}", js::number_to_string(*count)))
        .collect();
    if !parts.is_empty() {
        return parts.join(" ");
    }
    // All of them were skipped
    let symbol = match checks.state.as_str() {
        "failing" => "✗",
        "pending" => "●",
        _ => "✓",
    };
    format!("{symbol}0")
}

/// Ported from src/widgets/__tests__/GitCiStatus.test.ts, except the TUI. More is
/// compared with the original in tests/parity.rs.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_each_result() {
        for (state, failing, pending, success, expected) in [
            ("failing", 1.0, 1.0, 5.0, "✗1 ●1 ✓5"),
            ("failing", 2.0, 0.0, 0.0, "✗2"),
            ("pending", 0.0, 3.0, 1.0, "●3 ✓1"),
            ("passing", 0.0, 0.0, 7.0, "✓7"),
            ("passing", 0.0, 0.0, 0.0, "✓0"),
        ] {
            let checks = Checks {
                state: state.to_owned(),
                failing,
                pending,
                success,
            };
            assert_eq!(describe(&checks), expected);
        }
    }
}
