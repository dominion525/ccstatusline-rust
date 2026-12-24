//! The pull request, or merge request on GitLab, of the branch that is checked
//! out. Kept in the cache files the original uses.

use std::path::PathBuf;

use serde_json::Value;

use crate::context::Context;
use crate::js;
use crate::json;
use crate::node;

#[derive(Debug, PartialEq)]
pub struct Review {
    pub number: f64,
    pub url: String,
    pub title: String,
    pub state: String,
    pub review_decision: String,
    /// `None` in files of older versions.
    forge: Option<Forge>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Forge {
    GitHub,
    GitLab,
}

impl Review {
    pub fn parse(value: &Value) -> Option<Self> {
        let text = |key| value.get(key).and_then(Value::as_str);
        let owned = |key| text(key).unwrap_or_default().to_owned();
        Some(Review {
            number: value.get("number")?.as_f64()?,
            url: text("url")?.to_owned(),
            title: owned("title"),
            state: owned("state"),
            review_decision: owned("reviewDecision"),
            // Named after the forge's command line tool
            forge: match text("provider") {
                Some("gh") => Some(Forge::GitHub),
                Some("glab") => Some(Forge::GitLab),
                _ => None,
            },
        })
    }

    /// Whether it is a merge request.
    pub fn is_on_gitlab(&self) -> bool {
        self.forge.map_or_else(
            || {
                let url = self.url.to_lowercase();
                url.contains("/-/merge_requests/") || url.contains("gitlab")
            },
            |forge| forge == Forge::GitLab,
        )
    }
}

/// What an earlier lookup found. `None` when it found nothing, or without one.
pub fn cached(context: &Context) -> Option<Review> {
    let content = node::read_text(&cache_path(context)?)?;
    parse_cache(js::trim(&content))?
}

/// The file depends on the branch, or on the commit when none is checked out.
fn cache_path(context: &Context) -> Option<PathBuf> {
    let current = std::env::current_dir();
    let cwd = match context.cwd {
        Some(cwd) => cwd.to_owned(),
        None => current.ok()?.to_string_lossy().into_owned(),
    };
    let git = &context.git;
    let checked_out = (git
        .current_branch()
        .map(|branch| format!("branch:{branch}")))
    .or_else(|| git.short_sha().map(|sha| format!("head:{sha}")))
    .unwrap_or_else(|| "unknown".to_owned());
    let hash = node::sha256_hex(&format!("{cwd}\0{checked_out}"), 16);
    let directory = context.system.cache_dir()?.join("git-review");
    Some(directory.join(format!("git-review-{hash}.json")))
}

/// `None` when the file is malformed, `Some(None)` when it says that there is no
/// review.
fn parse_cache(content: &str) -> Option<Option<Review>> {
    // Up to version 2.2.24, an empty file said so
    if content.is_empty() {
        return Some(None);
    }
    let cache = json::parse(content).ok()?;
    let is_current = cache["version"].as_f64() == Some(1.0) && cache["checksQueried"].is_boolean();
    if is_current && let Some(data) = cache.get("data") {
        if data.is_null() {
            return Some(None);
        }
        if let Some(review) = Review::parse(data) {
            return Some(Some(review));
        }
    }
    // Then, the review was the whole file
    Review::parse(&cache).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_each_version_wrote() {
        let review = r#"{"number":7,"url":"u"}"#;
        let is_review = |content: &str| parse_cache(content).map(|found| found.is_some());
        for content in [
            review,
            &format!(r#"{{"version":1,"checksQueried":false,"data":{review}}}"#),
        ] {
            assert_eq!(is_review(content), Some(true), "{content}");
        }
        for content in ["", r#"{"version":1,"checksQueried":true,"data":null}"#] {
            assert_eq!(is_review(content), Some(false), "{content}");
        }
        for content in [
            "{",
            "null",
            "[]",
            r#"{"number":"7","url":"u"}"#,
            r#"{"number":7}"#,
            r#"{"version":1,"checksQueried":true}"#,
            r#"{"version":2,"checksQueried":true,"data":null}"#,
            r#"{"version":1,"data":null}"#,
        ] {
            assert_eq!(is_review(content), None, "{content}");
        }
    }

    #[test]
    fn tells_merge_requests_by_the_forge_and_else_by_the_url() {
        for (url, provider, expected) in [
            ("https://github.com/o/r/pull/1", "null", false),
            ("https://GitLab.com/o/r/1", "null", true),
            ("https://code.example/o/r/-/merge_requests/1", "null", true),
            ("https://code.example/o/r/1", r#""glab""#, true),
            ("https://gitlab.example/o/r/1", r#""gh""#, false),
        ] {
            let review = format!(r#"{{"number":1,"url":"{url}","provider":{provider}}}"#);
            let review = Review::parse(&json::parse(&review).unwrap()).unwrap();
            assert_eq!(review.is_on_gitlab(), expected, "{url} {provider}");
        }
    }
}
