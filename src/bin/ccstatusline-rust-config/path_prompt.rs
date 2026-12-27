//! Asks for the file to export the settings to, or to import some from.

use std::path::{Path, PathBuf};

use ccstatusline_rust::node;
use iocraft::prelude::*;

use crate::text_input::TextInput;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Purpose {
    Export,
    Import,
}

pub enum Outcome {
    Stay,
    Close,
    Chosen(PathBuf),
}

pub struct PathPrompt {
    pub purpose: Purpose,
    input: TextInput,
    home: PathBuf,
}

impl PathPrompt {
    pub fn new(purpose: Purpose, home: PathBuf) -> Self {
        let path = match purpose {
            Purpose::Export => home.join("ccstatusline-config.json"),
            Purpose::Import => PathBuf::new(),
        };
        PathPrompt {
            purpose,
            input: TextInput::new(&path.to_string_lossy()),
            home,
        }
    }

    pub fn press(&mut self, code: KeyCode) -> Outcome {
        match code {
            KeyCode::Esc => return Outcome::Close,
            KeyCode::Enter if self.input.text().is_empty() => {}
            KeyCode::Enter => return Outcome::Chosen(absolute(&self.input.text(), &self.home)),
            _ => self.input.press(code),
        }
        Outcome::Stay
    }

    pub fn view(&self) -> AnyElement<'static> {
        let (title, prompt) = match self.purpose {
            Purpose::Export => (
                "Export Config",
                "Enter the file path to export your configuration to:",
            ),
            Purpose::Import => (
                "Import Config",
                "Enter the file path to import configuration from:",
            ),
        };
        let mut contents = vec![MixedTextContent::new("Path: ")];
        contents.extend(self.input.view());
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: title, weight: Weight::Bold)
                Text(content: prompt, weight: Weight::Light)
                View(margin_top: 1) {
                    MixedText(contents)
                }
                View(margin_top: 1) {
                    Text(content: "Enter to confirm, Escape to cancel", weight: Weight::Light)
                }
            }
        }
        .into()
    }
}

/// A `~` is the home directory. Windows separates names with `\` too.
fn absolute(path: &str, home: &Path) -> PathBuf {
    let in_home = match path {
        "~" => Some(""),
        path => path
            .strip_prefix('~')
            .and_then(|path| path.strip_prefix(std::path::is_separator)),
    };
    match in_home {
        Some(path) => node::resolve(home, path),
        None => node::resolve(&std::env::current_dir().unwrap_or_default(), path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_paths_absolute() {
        let path = |path| absolute(path, Path::new("/home/me"));
        assert_eq!(path("~"), Path::new("/home/me"));
        assert_eq!(path("~/a/../b.json"), Path::new("/home/me/b.json"));
        if cfg!(windows) {
            assert_eq!(path(r"~\a\b.json"), Path::new("/home/me/a/b.json"));
        }
        let current = std::env::current_dir().unwrap();
        let root = current.ancestors().last().unwrap();
        assert_eq!(path("/x/b.json"), root.join("x/b.json"));
        assert_eq!(path("~b/c.json"), current.join("~b/c.json"));
    }

    #[test]
    fn asks_for_a_path() {
        let mut prompt = PathPrompt::new(Purpose::Import, "/home/me".into());
        assert!(matches!(prompt.press(KeyCode::Enter), Outcome::Stay));
        for c in "~/a".chars() {
            prompt.press(KeyCode::Char(c));
        }
        assert!(prompt.view().to_string().contains("\nPath: ~/a█\n"));
        let chosen = prompt.press(KeyCode::Enter);
        assert!(matches!(chosen, Outcome::Chosen(path) if path == Path::new("/home/me/a")));
        assert!(matches!(prompt.press(KeyCode::Esc), Outcome::Close));
    }
}
