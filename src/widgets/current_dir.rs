//! The directory the session is in.

use std::path::Path;

use super::{Widget, is_flag_enabled, raw_or_labeled, symbol_prefix};
use crate::context::Context;
use crate::settings::WidgetItem;
use crate::{hyperlink, js, width};

const SEPARATORS: [char; 2] = ['/', '\\'];

pub struct CurrentWorkingDir;

impl Widget for CurrentWorkingDir {
    fn default_color(&self) -> &'static str {
        "blue"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let cwd = context
            .status
            .cwd
            .as_deref()
            .filter(|cwd| !cwd.is_empty())?;
        let home = context.system.home_dir().unwrap_or_default();
        let path = shorten(item, cwd, &home);
        let path = raw_or_labeled(item, "cwd: ", &path);
        let text = symbol_prefix(item, "") + &path;
        let url = match item.metadata.get("linkTo").map(String::as_str) {
            Some("file") => hyperlink::file_url(cwd),
            Some(editor @ ("vscode" | "cursor" | "zed")) if is_absolute(cwd) => {
                Some(hyperlink::editor_url(editor, cwd))
            }
            _ => None,
        };
        Some(match url {
            Some(url) => hyperlink::render(&url, &text),
            None => text,
        })
    }
}

fn shorten(item: &WidgetItem, path: &str, home: &Path) -> String {
    if is_flag_enabled(item, "fishStyle") {
        return shorten_names(&with_tilde(path, home), separator(path));
    }
    let path = if is_flag_enabled(item, "abbreviateHome") {
        with_tilde(path, home)
    } else {
        path.to_owned()
    };
    let segments = item.metadata.get("segments").map(String::as_str);
    match segments.and_then(js::parse_int).map(usize::try_from) {
        Some(Ok(count @ 1..)) => keep_last_segments(path, count),
        _ => path,
    }
}

fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || hyperlink::is_drive_path(path) || hyperlink::is_share(path)
}

/// Writes the home directory as `~`.
fn with_tilde(path: &str, home: &Path) -> String {
    let home = home.to_str().filter(|home| !home.is_empty());
    match home.and_then(|home| path.strip_prefix(home)) {
        Some(rest) if rest.is_empty() || rest.starts_with(SEPARATORS) => format!("~{rest}"),
        _ => path.to_owned(),
    }
}

/// The separator that the path uses.
fn separator(path: &str) -> &'static str {
    if path.contains('\\') && !path.contains('/') {
        "\\"
    } else {
        "/"
    }
}

fn names(path: &str) -> Vec<&str> {
    let names = path.split(SEPARATORS);
    names.filter(|name| !name.is_empty()).collect()
}

fn keep_last_segments(path: String, count: usize) -> String {
    let separator = separator(&path);
    let mut names = names(&path);
    // It stands for a whole path, so it doesn't count
    let mut start = String::new();
    if names.first() == Some(&"~") {
        names.remove(0);
        start = format!("~{separator}");
    }
    if names.len() <= count {
        return path;
    }
    let kept = names[names.len() - count..].join(separator);
    format!("{start}...{separator}{kept}")
}

/// Shortens all names but the first and the last to a letter, as the fish shell
/// does.
fn shorten_names(path: &str, separator: &str) -> String {
    let names = names(path);
    let shorten = |(index, name): (usize, &&str)| {
        if index == 0 || index == names.len() - 1 {
            return (*name).to_owned();
        }
        let (first, rest) = width::split_grapheme(name);
        let (second, _) = width::split_grapheme(rest);
        // The dot of a hidden directory says little by itself
        let second = if first == "." { second } else { "" };
        format!("{first}{second}")
    };
    let shortened: Vec<_> = names.iter().enumerate().map(shorten).collect();
    let root = path.len() - path.trim_start_matches(SEPARATORS).len();
    path[..root].to_owned() + &shortened.join(separator)
}

/// Ported from src/widgets/__tests__/CurrentWorkingDir.test.ts, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn shortened(metadata: &str, path: &str) -> String {
        let item = format!(r#"{{"type":"current-working-dir","metadata":{{{metadata}}}}}"#);
        let item = serde_json::from_str(&item).unwrap();
        shorten(&item, path, Path::new("/Users/al"))
    }

    #[test]
    fn writes_the_home_directory_as_a_tilde() {
        for (path, expected) in [
            ("/Users/al", "~"),
            ("/Users/al/a/b", "~/a/b"),
            ("/Users/alex/a", "/Users/alex/a"),
            ("/var/log", "/var/log"),
        ] {
            assert_eq!(shortened(r#""abbreviateHome":"true""#, path), expected);
            assert_eq!(shortened("", path), path);
        }
    }

    #[test]
    fn keeps_the_last_segments() {
        for (segments, path, expected) in [
            ("2", "/a/b/c", ".../b/c"),
            ("3", "/a/b/c", "/a/b/c"),
            ("1", "/Users/al/b/c", "~/.../c"),
            ("2", "/Users/al/b/c", "~/b/c"),
            ("1", r"C:\a\b", r"...\b"),
            ("0", "/a/b/c", "/a/b/c"),
            ("-1", "/a/b/c", "/a/b/c"),
            ("x", "/a/b/c", "/a/b/c"),
        ] {
            let metadata = format!(r#""abbreviateHome":"true","segments":"{segments}""#);
            assert_eq!(shortened(&metadata, path), expected, "{segments} {path}");
        }
    }

    #[test]
    fn shortens_names_as_fish_does() {
        for (path, expected) in [
            ("/Users/al/Documents/Projects/app", "~/D/P/app"),
            ("/Users/al", "~"),
            (r"/Users/al\Documents\app", "~/D/app"),
            ("/Users/alex/project", "/Users/a/project"),
            ("/", "/"),
            ("/var/.config/.x/./app", "/var/.c/.x/./app"),
            (
                "/a/e\u{301}te\u{301}/👩‍💻x/🇯🇵🇺🇸/ガス/각도/z",
                "/a/e\u{301}/👩‍💻/🇯🇵/ガ/각/z",
            ),
            (r"C:\Users\bob\app", r"C:\U\b\app"),
            (r"\\server\share\dir\app", r"\\server\s\d\app"),
        ] {
            let metadata = r#""fishStyle":"true","segments":"1""#;
            assert_eq!(shortened(metadata, path), expected);
        }
    }

    #[test]
    fn links_the_whole_path() {
        let render = |options: &str, cwd: &str| {
            let item = format!(r#"{{"type":"current-working-dir","rawValue":true{options}}}"#);
            let status = serde_json::json!({ "cwd": cwd }).to_string();
            let item = serde_json::from_str(&item).unwrap();
            render_widget(&CurrentWorkingDir, &item, &status, &FakeSystem::new([]))
        };
        let link = |url: &str, text: &str| Some(format!("\x1b]8;;{url}\x1b\\{text}\x1b]8;;\x1b\\"));
        assert_eq!(
            render(r#","metadata":{"linkTo":"file","segments":"1"}"#, "/a b/c"),
            link("file:///a%20b/c", ".../c")
        );
        assert_eq!(
            render(r#","metadata":{"linkTo":"zed"},"character":"D""#, "/a"),
            link("zed://file/a", "D /a")
        );
        for (editor, path) in [("zed", "a/b"), ("file", "a/b"), ("other", "/a")] {
            let options = format!(r#","metadata":{{"linkTo":"{editor}"}}"#);
            assert_eq!(render(&options, path).as_deref(), Some(path));
        }
        assert_eq!(render("", ""), None);
    }
}
