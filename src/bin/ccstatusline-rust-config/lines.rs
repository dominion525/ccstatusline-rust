//! The screen with the lines of the status line.

use iocraft::prelude::*;
use serde_json::{Value, json};

use crate::dialog;
use crate::menu::{self, Entry, Row};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Choice {
    Line(usize),
    Back,
}

#[derive(Debug, PartialEq)]
enum Mode {
    Choosing,
    /// The arrow keys move the highlighted line.
    Moving,
    /// It asks whether to delete the highlighted line.
    Deleting {
        is_yes: bool,
    },
}

/// What the editor does after a key.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Stay,
    Close,
    /// Shows the widgets of that line.
    Open(usize),
}

pub struct LineList {
    selected: Choice,
    mode: Mode,
}

impl LineList {
    /// With that line highlighted, or the last one if there are fewer.
    pub fn new(line: usize, settings: &Value) -> Self {
        let last = lines(settings).len().saturating_sub(1);
        LineList {
            selected: Choice::Line(line.min(last)),
            mode: Mode::Choosing,
        }
    }

    /// The highlighted line.
    pub fn line(&self) -> Option<usize> {
        match self.selected {
            Choice::Line(line) => Some(line),
            Choice::Back => None,
        }
    }

    pub fn press(&mut self, code: KeyCode, settings: &mut Value) -> Outcome {
        let Some(lines) = settings["lines"].as_array_mut() else {
            return Outcome::Close;
        };
        match (&mut self.mode, self.selected) {
            (Mode::Deleting { is_yes }, Choice::Line(line)) => {
                if let Some(is_yes) = dialog::answer(is_yes, code) {
                    if is_yes {
                        lines.remove(line);
                        self.selected = Choice::Line(line.saturating_sub(1));
                    }
                    self.mode = Mode::Choosing;
                }
            }
            (Mode::Moving, Choice::Line(line)) => match code {
                KeyCode::Enter | KeyCode::Esc => self.mode = Mode::Choosing,
                _ => {
                    let target = menu::moved(&line_rows(lines), line, code);
                    let moved = lines.remove(line);
                    lines.insert(target, moved);
                    self.selected = Choice::Line(target);
                }
            },
            (_, Choice::Back) if code == KeyCode::Enter => return Outcome::Close,
            _ => match (code, self.line()) {
                (KeyCode::Esc, _) => return Outcome::Close,
                (KeyCode::Enter, Some(line)) => return Outcome::Open(line),
                (KeyCode::Char('a'), _) => {
                    lines.push(json!([]));
                    self.selected = Choice::Line(lines.len() - 1);
                }
                (KeyCode::Char('d'), Some(_)) if lines.len() > 1 => {
                    self.mode = Mode::Deleting { is_yes: true };
                }
                (KeyCode::Char('m'), Some(_)) if lines.len() > 1 => self.mode = Mode::Moving,
                _ => self.selected = menu::moved(&rows(lines), self.selected, code),
            },
        }
        Outcome::Stay
    }

    pub fn view(&self, settings: &Value) -> AnyElement<'static> {
        let lines = lines(settings);
        if let (Mode::Deleting { is_yes }, Some(line)) = (&self.mode, self.line()) {
            let detail = widget_count(&lines[line]);
            return element! {
                View(flex_direction: FlexDirection::Column) {
                    MixedText(contents: vec![
                        MixedTextContent::new(label(line)).weight(Weight::Bold),
                        MixedTextContent::new(format!(" {detail}")).weight(Weight::Light),
                    ])
                    View(margin_top: 1) {
                        Text(content: "Are you sure you want to delete line?", weight: Weight::Bold)
                    }
                    View(margin_top: 1) {
                        #(dialog::view_answers(*is_yes))
                    }
                }
            }
            .into();
        }
        let is_moving = self.mode == Mode::Moving;
        let mut title =
            vec![MixedTextContent::new("Select Line to Edit Items").weight(Weight::Bold)];
        if is_moving {
            title.push(MixedTextContent::new(" [MOVE MODE]").color(Color::Blue));
        }
        let help = match lines.len() {
            _ if is_moving => "↑↓ to move line, ESC or Enter to exit move mode",
            0 | 1 => "(a) to append new line, ESC to go back",
            _ => "(a) to append new line, (d) to delete line, (m) to move line, ESC to go back",
        };
        let list = match self.selected {
            Choice::Line(line) if is_moving => menu::view(&line_rows(lines), line, menu::MOVING),
            _ => menu::view(&rows(lines), self.selected, menu::CHOICE),
        };
        element! {
            View(flex_direction: FlexDirection::Column) {
                MixedText(contents: title)
                Text(content: "Choose which status line to configure", weight: Weight::Light)
                Text(content: help, weight: Weight::Light)
                View(margin_top: 1) {
                    #(list)
                }
            }
        }
        .into()
    }
}

fn lines(settings: &Value) -> &[Value] {
    settings["lines"].as_array().map_or(&[], Vec::as_slice)
}

fn rows(lines: &[Value]) -> Vec<Row<Choice>> {
    let entries = line_entries(lines, Choice::Line).map(Some);
    entries
        .chain([None, Some(Entry::new(Choice::Back, "← Back"))])
        .collect()
}

/// Without a way back.
fn line_rows(lines: &[Value]) -> Vec<Row<usize>> {
    line_entries(lines, |line| line).map(Some).collect()
}

fn line_entries<T>(lines: &[Value], value: fn(usize) -> T) -> impl Iterator<Item = Entry<T>> {
    lines.iter().enumerate().map(move |(index, line)| {
        Entry::new(value(index), label(index)).with_detail(widget_count(line))
    })
}

fn label(line: usize) -> String {
    format!("☰ Line {}", line + 1)
}

fn widget_count(line: &Value) -> String {
    match line.as_array().map_or(0, Vec::len) {
        0 => "(empty)".into(),
        1 => "(1 widget)".into(),
        count => format!("({count} widgets)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTER: KeyCode = KeyCode::Enter;
    const ESC: KeyCode = KeyCode::Esc;
    const DOWN: KeyCode = KeyCode::Down;
    const UP: KeyCode = KeyCode::Up;
    const APPEND: KeyCode = KeyCode::Char('a');
    const DELETE: KeyCode = KeyCode::Char('d');
    const MOVE: KeyCode = KeyCode::Char('m');

    /// A line with a widget of each of these types.
    fn settings(lines: &[&[&str]]) -> Value {
        let line = |kinds: &&[&str]| -> Value {
            kinds.iter().map(|kind| json!({ "type": kind })).collect()
        };
        json!({ "lines": lines.iter().map(line).collect::<Value>() })
    }

    /// What is highlighted, and the first widgets of the lines.
    fn pressed(line: usize, lines: &[&[&str]], keys: &[KeyCode]) -> (Option<usize>, String) {
        let mut settings = settings(lines);
        let mut screen = LineList::new(line, &settings);
        for key in keys {
            assert_eq!(screen.press(*key, &mut settings), Outcome::Stay, "{key:?}");
        }
        assert_eq!(screen.mode, Mode::Choosing);
        let lines = settings["lines"].as_array().unwrap().iter();
        let kinds: Vec<_> = lines
            .map(|line| line[0]["type"].as_str().unwrap_or("-"))
            .collect();
        (screen.line(), kinds.join(" "))
    }

    const ABC: &[&[&str]] = &[&["a", "x"], &["b"], &["c"]];

    #[test]
    fn appends_a_line() {
        assert_eq!(pressed(0, ABC, &[APPEND]), (Some(3), "a b c -".into()));
        // Also from Back
        assert_eq!(pressed(0, ABC, &[UP, APPEND]), (Some(3), "a b c -".into()));
    }

    #[test]
    fn deletes_a_line_after_a_yes() {
        assert_eq!(pressed(2, ABC, &[DELETE, ENTER]), (Some(1), "a b".into()));
        assert_eq!(pressed(0, ABC, &[DELETE, ENTER]), (Some(0), "b c".into()));
        let unchanged = (Some(1), "a b c".to_owned());
        assert_eq!(pressed(1, ABC, &[DELETE, DOWN, ENTER]), unchanged);
        assert_eq!(pressed(1, ABC, &[DELETE, ESC]), unchanged);
    }

    #[test]
    fn keeps_the_last_line_and_the_way_back() {
        let one: &[&[&str]] = &[&["a"]];
        assert_eq!(pressed(0, one, &[DELETE]), (Some(0), "a".into()));
        assert_eq!(pressed(0, one, &[MOVE, DOWN]), (None, "a".into()));
        assert_eq!(pressed(0, ABC, &[UP, DELETE, MOVE]), (None, "a b c".into()));
    }

    #[test]
    fn moves_a_line_around_the_ends() {
        let moved = |keys: &[KeyCode]| pressed(0, ABC, &[&[MOVE], keys, &[ENTER]].concat());
        assert_eq!(moved(&[DOWN]), (Some(1), "b a c".into()));
        assert_eq!(moved(&[UP]), (Some(2), "b c a".into()));
        assert_eq!(moved(&[UP, DOWN]), (Some(0), "a b c".into()));
        assert_eq!(moved(&[APPEND, DELETE]), (Some(0), "a b c".into()));
    }

    #[test]
    fn closes_with_escape_or_back() {
        let mut settings = settings(ABC);
        let mut screen = LineList::new(0, &settings);
        assert_eq!(screen.press(ENTER, &mut settings), Outcome::Open(0));
        assert_eq!(screen.press(ESC, &mut settings), Outcome::Close);
        let mut screen = LineList::new(9, &settings);
        assert_eq!(screen.line(), Some(2));
        assert_eq!(screen.press(DOWN, &mut settings), Outcome::Stay);
        assert_eq!(screen.press(ENTER, &mut settings), Outcome::Close);
    }

    #[test]
    fn shows_how_many_widgets_there_are() {
        let mut settings = settings(&[&["a", "x"], &["b"], &[]]);
        let mut screen = LineList::new(1, &settings);
        let view = screen.view(&settings).to_string();
        let list =
            "   ☰ Line 1 (2 widgets)\n▶  ☰ Line 2 (1 widget)\n   ☰ Line 3 (empty)\n\n   ← Back\n";
        assert!(view.ends_with(list), "{view}");
        screen.press(MOVE, &mut settings);
        let view = screen.view(&settings).to_string();
        assert!(view.starts_with("Select Line to Edit Items [MOVE MODE]\n"));
        assert!(view.ends_with("◆  ☰ Line 2 (1 widget)\n   ☰ Line 3 (empty)\n"));
    }
}
