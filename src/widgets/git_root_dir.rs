use super::{Widget, apply_max_width, is_flag_enabled, is_hidden, last_name};
use crate::context::Context;
use crate::hyperlink;
use crate::settings::WidgetItem;

/// Shows the name of the work tree's top directory.
pub struct GitRootDir;

impl Widget for GitRootDir {
    fn default_color(&self) -> &'static str {
        "cyan"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let is_inside = context.git.is_inside_work_tree();
        let root = is_inside.then(|| context.git.top_level());
        let Some(root) = root.flatten() else {
            return (!is_hidden(item, "no-git")).then(|| "no git".to_owned());
        };
        Some(text(item, &root, last_name(&root)))
    }

    fn preview(&self, item: &WidgetItem, _context: &Context) -> Option<String> {
        let is_cut = item.max_width.is_some_and(|columns| columns > 0.0);
        let name = if is_cut {
            "my-long-repository-name"
        } else {
            "my-repo"
        };
        // The original's link doesn't follow the name
        Some(text(item, "/Users/example/my-repo", name))
    }
}

fn text(item: &WidgetItem, root: &str, name: &str) -> String {
    let name = apply_max_width(item, name);
    match editor(item) {
        Some(editor) => hyperlink::render(&hyperlink::editor_url(editor, root), &name),
        None => name,
    }
}

/// The editor to open the directory in.
fn editor(item: &WidgetItem) -> Option<&str> {
    let editor = item.metadata.get("linkToIDE").map(String::as_str);
    editor
        .filter(|editor| ["vscode", "cursor", "zed"].contains(editor))
        // The option's older form
        .or_else(|| is_flag_enabled(item, "linkToCursor").then_some("cursor"))
}

/// Ported from src/widgets/__tests__/GitRootDir.test.ts, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(options: &str, outputs: &[Option<&str>]) -> Option<String> {
        let item = serde_json::from_str(&format!(r#"{{"type":"git-root-dir"{options}}}"#));
        let system = match *outputs {
            [inside] => FakeSystem::new([inside]),
            [inside, root] => FakeSystem::new([inside, root]),
            _ => unreachable!(),
        };
        render_widget(&GitRootDir, &item.unwrap(), "{}", &system)
    }

    fn render_root(options: &str, root: &str) -> String {
        render(options, &[Some("true\n"), Some(root)]).unwrap()
    }

    #[test]
    fn renders_the_last_name_of_the_path() {
        for (root, expected) in [
            ("/some/path/my-repo\n", "my-repo"),
            ("/some/path/my-repo/", "my-repo"),
            ("/", "/"),
            ("//", "//"),
            ("C:/", "C:"),
            (r"C:\Work\my-repo\/", "my-repo"),
        ] {
            assert_eq!(render_root("", root), expected);
        }
    }

    #[test]
    fn links_to_an_editor() {
        for (metadata, scheme) in [
            (r#"{"linkToIDE":"vscode"}"#, Some("vscode")),
            (r#"{"linkToIDE":"zed","linkToCursor":"true"}"#, Some("zed")),
            (r#"{"linkToCursor":"true"}"#, Some("cursor")),
            (
                r#"{"linkToIDE":"vim","linkToCursor":"true"}"#,
                Some("cursor"),
            ),
            (r#"{"linkToIDE":"vim"}"#, None),
        ] {
            let shown = render_root(&format!(r#","metadata":{metadata}"#), "/me/my repo#1");
            let expected = scheme.map_or("my repo#1".to_owned(), |scheme| {
                format!("\x1b]8;;{scheme}://file/me/my%20repo%231\x1b\\my repo#1\x1b]8;;\x1b\\")
            });
            assert_eq!(shown, expected, "{metadata}");
        }
    }

    #[test]
    fn limits_the_width_of_the_name_but_not_of_the_link() {
        let root = "/x/my-very-long-repo-name";
        for (width, expected) in [
            ("10", "my-very..."),
            ("10.5", "my-very..."),
            ("2", ".."),
            ("100", "my-very-long-repo-name"),
            ("0", "my-very-long-repo-name"),
            ("-1", "my-very-long-repo-name"),
        ] {
            assert_eq!(
                render_root(&format!(r#","maxWidth":{width}"#), root),
                expected
            );
        }
        let options = r#","maxWidth":10,"metadata":{"linkToIDE":"vscode"}"#;
        assert_eq!(
            render_root(options, root),
            format!("\x1b]8;;vscode://file{root}\x1b\\my-very...\x1b]8;;\x1b\\")
        );
    }

    #[test]
    fn renders_or_hides_no_git() {
        let hide = r#","metadata":{"hide":"no-git"}"#;
        for outputs in [&[Some("false\n")][..], &[None], &[Some("true\n"), None]] {
            assert_eq!(render("", outputs).as_deref(), Some("no git"));
            assert_eq!(render(hide, outputs), None);
        }
    }
}
