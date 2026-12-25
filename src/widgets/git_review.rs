use super::{Widget, is_hidden};
use crate::context::Context;
use crate::git_remote::Remote;
use crate::git_review::{self, Review};
use crate::hyperlink;
use crate::js;
use crate::settings::WidgetItem;
use crate::width;

const MAX_TITLE_WIDTH: usize = 30;

/// Shows the pull or merge request of the branch.
pub struct GitReview;

impl Widget for GitReview {
    fn default_color(&self) -> &'static str {
        "cyan"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let (review, missing_state) = if context.git.is_inside_work_tree() {
            (git_review::find(context), "no-data")
        } else {
            (None, "no-git")
        };
        match review {
            Some(review) => Some(describe(item, &review)),
            None if is_hidden(item, missing_state) => None,
            None => {
                let is_on_gitlab =
                    Remote::origin(&context.git).is_some_and(|origin| origin.is_on_gitlab());
                Some(format!("(no {})", noun(is_on_gitlab)))
            }
        }
    }

    fn preview(&self, item: &WidgetItem, _context: &Context) -> Option<String> {
        Some(describe(item, &Review::sample()))
    }
}

fn noun(is_on_gitlab: bool) -> &'static str {
    if is_on_gitlab { "MR" } else { "PR" }
}

fn describe(item: &WidgetItem, review: &Review) -> String {
    let mut name = format!("#{}", js::number_to_string(review.number));
    if !item.raw_value {
        name = format!("{} {name}", noun(review.is_on_gitlab()));
    }
    let mut parts = vec![hyperlink::render(&review.url, &name)];
    if !is_hidden(item, "status") {
        parts.push(status(review).to_owned());
    }
    if !is_hidden(item, "title") {
        parts.push(shorten(&review.title));
    }
    parts.retain(|part| !part.is_empty());
    parts.join(" ")
}

fn status(review: &Review) -> &str {
    match (review.state.as_str(), review.review_decision.as_str()) {
        (state @ ("MERGED" | "CLOSED"), _) => state,
        (_, "APPROVED") => "APPROVED",
        (_, "CHANGES_REQUESTED") => "CHANGES_REQ",
        (state, _) => state,
    }
}

fn shorten(title: &str) -> String {
    if width::of(title) <= MAX_TITLE_WIDTH {
        return title.to_owned();
    }
    width::cut(title, MAX_TITLE_WIDTH - 1) + "…"
}

/// Ported from src/widgets/__tests__/GitPr.test.ts, except the TUI. More is
/// compared with the original in tests/parity.rs.
#[cfg(test)]
mod tests {
    use super::*;

    fn describe_with(state: &str, decision: &str, title: &str, hide: &str) -> String {
        let review = format!(
            r#"{{"number":42,"url":"u","state":"{state}","reviewDecision":"{decision}","title":"{title}"}}"#
        );
        let item = WidgetItem {
            metadata: [("hide".to_owned(), hide.to_owned())].into(),
            ..Default::default()
        };
        let link = hyperlink::render("u", "PR #42");
        let review = git_review::Review::parse(&crate::json::parse(&review).unwrap()).unwrap();
        describe(&item, &review).replace(&link, "PR #42")
    }

    #[test]
    fn shows_the_status() {
        for (state, decision, expected) in [
            ("OPEN", "", "PR #42 OPEN"),
            ("OPEN", "REVIEW_REQUIRED", "PR #42 OPEN"),
            ("OPEN", "APPROVED", "PR #42 APPROVED"),
            ("OPEN", "CHANGES_REQUESTED", "PR #42 CHANGES_REQ"),
            ("MERGED", "APPROVED", "PR #42 MERGED"),
            ("CLOSED", "CHANGES_REQUESTED", "PR #42 CLOSED"),
            ("LOCKED", "", "PR #42 LOCKED"),
            ("", "", "PR #42"),
        ] {
            assert_eq!(describe_with(state, decision, "", ""), expected);
        }
    }

    #[test]
    fn hides_parts() {
        for (hide, expected) in [
            ("", "PR #42 OPEN Title"),
            ("status", "PR #42 Title"),
            ("title", "PR #42 OPEN"),
            ("status,title", "PR #42"),
        ] {
            assert_eq!(describe_with("OPEN", "", "Title", hide), expected);
        }
    }

    #[test]
    fn shortens_long_titles_by_whole_characters() {
        let fits = "x".repeat(30);
        assert_eq!(shorten(&fits), fits);
        assert_eq!(shorten(&"x".repeat(31)), format!("{}…", "x".repeat(29)));
        assert_eq!(shorten(&"あ".repeat(16)), format!("{}…", "あ".repeat(14)));
    }
}
