//! Shows what an import changes before it is applied.

use std::collections::HashMap;

use ccstatusline_rust::settings_file::transfer::{Import, Mode};
use ccstatusline_rust::width;
use iocraft::prelude::*;
use serde_json::{Map, Value};

use crate::menu::{self, Entry, Row};

/// The columns that the commands are indented by.
const INDENT: usize = 4;

/// A narrower terminal can't show the commands in a way that can be read.
const MIN_COLUMNS: usize = 20;

/// The columns and rows of the terminal.
pub type Size = (usize, usize);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Choice {
    Apply(Mode),
    Cancel,
}

pub enum Outcome {
    Stay,
    Close,
    /// With the new settings.
    Apply(Value),
}

/// While it asks whether to add shell commands. It shows all of them first.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Confirming {
    /// Of the terminal that the pages are for.
    size: Size,
    page: usize,
    is_yes: bool,
}

pub struct ImportPreview {
    import: Import,
    /// The last one that was highlighted.
    mode: Mode,
    selected: Choice,
    confirming: Option<Confirming>,
}

impl ImportPreview {
    pub fn new(import: Import) -> Self {
        ImportPreview {
            import,
            mode: Mode::Replace,
            selected: Choice::Apply(Mode::Replace),
            confirming: None,
        }
    }

    /// The settings once the import is applied.
    pub fn applied(&self, settings: &Value) -> Value {
        self.import.applied_to(settings, self.mode)
    }

    /// Whether it needs the whole terminal, to show the commands.
    pub fn is_confirming(&self) -> bool {
        self.confirming.is_some()
    }

    pub fn press(&mut self, code: KeyCode, settings: &Value, size: Size) -> Outcome {
        if let Some(confirming) = self.confirming {
            let applied = self.applied(settings);
            let commands = added_commands(settings, &applied);
            let pages = pages(&commands, size);
            let Some(last) = pages.as_ref().map(|pages| pages.len() - 1) else {
                if code == KeyCode::Esc {
                    self.confirming = None;
                }
                return Outcome::Stay;
            };
            let mut confirming = confirming.at(size, last);
            match code {
                KeyCode::Enter if confirming.is_yes && confirming.page < last => {
                    confirming.page += 1;
                    confirming.is_yes = confirming.page < last;
                }
                KeyCode::Enter if confirming.is_yes => return Outcome::Apply(applied),
                KeyCode::Enter | KeyCode::Esc => {
                    self.confirming = None;
                    return Outcome::Stay;
                }
                _ => {
                    let answers = answers(confirming.page == last);
                    confirming.is_yes = menu::moved(&answers, confirming.is_yes, code);
                }
            }
            self.confirming = Some(confirming);
            return Outcome::Stay;
        }
        match (code, self.selected) {
            (KeyCode::Esc, _) | (KeyCode::Enter, Choice::Cancel) => return Outcome::Close,
            (KeyCode::Enter, Choice::Apply(_)) => {
                let applied = self.applied(settings);
                let commands = added_commands(settings, &applied);
                if commands.is_empty() {
                    return Outcome::Apply(applied);
                }
                let last = pages(&commands, size).map_or(0, |pages| pages.len() - 1);
                self.confirming = Some(Confirming::new(size, last));
            }
            _ => {
                self.selected = menu::moved(&rows(), self.selected, code);
                if let Choice::Apply(mode) = self.selected {
                    self.mode = mode;
                }
            }
        }
        Outcome::Stay
    }

    pub fn view(&self, settings: &Value) -> AnyElement<'static> {
        let applied = self.applied(settings);
        let commands = added_commands(settings, &applied);
        let shown_commands = commands.iter().map(|command| {
            let command = format!("$ {}", escaped(command));
            element!(View(padding_left: INDENT as u16) { Text(content: command) })
        });
        let changes = changes(settings, &applied);
        let count = match changes.len() {
            0 => "No changes".to_owned(),
            1 => "1 change".to_owned(),
            count => format!("{count} changes"),
        };
        let changes = changes.into_iter().map(|change| {
            let contents = vec![
                MixedTextContent::new(format!("{}: ", escaped(&change.name))),
                MixedTextContent::new(change.before).color(Color::Red),
                MixedTextContent::new(" → "),
                MixedTextContent::new(change.after).color(Color::Green),
            ];
            element!(View(padding_left: 2) { MixedText(contents) })
        });
        let warning = (!commands.is_empty()).then(|| {
            let text = "This import adds shell commands that run on every status line render:";
            element! {
                View(margin_top: 1, flex_direction: FlexDirection::Column) {
                    Text(content: text, color: Color::Yellow)
                    #(shown_commands)
                }
            }
        });
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: "Import Preview", weight: Weight::Bold)
                #(changes)
                Text(content: count, weight: Weight::Light)
                #(warning)
                View(margin_top: 1) {
                    #(menu::view(&rows(), self.selected, menu::CHOICE))
                }
            }
        }
        .into()
    }
}

impl ImportPreview {
    /// The question whether to add the commands, for the whole terminal.
    pub fn view_confirming(&self, settings: &Value, size: Size) -> AnyElement<'static> {
        let commands = added_commands(settings, &self.applied(settings));
        let (Some(confirming), Some(pages)) = (self.confirming, pages(&commands, size)) else {
            let text = "The terminal is too small to show the shell commands that this import \
                        adds. Make it larger, or press ESC to go back.";
            return element! {
                View(width: size.0 as u32) {
                    Text(content: text, color: Color::Yellow)
                }
            }
            .into();
        };
        let confirming = confirming.at(size, pages.len() - 1);
        view_page(
            &pages,
            confirming.page,
            confirming.is_yes,
            commands.len(),
            size.0,
        )
    }
}

impl Confirming {
    fn new(size: Size, last_page: usize) -> Self {
        Confirming {
            size,
            page: 0,
            is_yes: last_page > 0,
        }
    }

    /// In a terminal of another size, the pages are others, and it starts again.
    fn at(self, size: Size, last_page: usize) -> Self {
        match self.size == size {
            true => self,
            false => Confirming::new(size, last_page),
        }
    }
}

fn view_page(
    pages: &[Vec<String>],
    page: usize,
    is_yes: bool,
    command_count: usize,
    columns: usize,
) -> AnyElement<'static> {
    let count = match command_count {
        1 => "a shell command".to_owned(),
        count => format!("{count} shell commands"),
    };
    let part = match pages.len() {
        1 => "shown above".to_owned(),
        count => format!("part {} of {count} above", page + 1),
    };
    let question = format!(
        "Apply this import? It adds {count}, {part}, that will run on every status line render."
    );
    let rows = pages[page].iter().map(|row| {
        element! {
            View(padding_left: INDENT as u16) {
                Text(content: row.clone())
            }
        }
    });
    element! {
        View(flex_direction: FlexDirection::Column, width: columns as u32) {
            Text(content: "Import Preview", weight: Weight::Bold)
            #(rows)
            Text(content: question, color: Color::Yellow)
            View(margin_top: 1) {
                #(menu::view(&answers(page + 1 == pages.len()), is_yes, menu::ANSWER))
            }
        }
    }
    .into()
}

fn rows() -> Vec<Row<Choice>> {
    vec![
        Some(
            Entry::new(Choice::Apply(Mode::Replace), "Replace All")
                .described("Overwrite all settings with the imported config"),
        ),
        Some(
            Entry::new(Choice::Apply(Mode::Merge), "Merge")
                .described("Overlay imported settings on top of current settings"),
        ),
        None,
        Some(Entry::new(Choice::Cancel, "Cancel")),
    ]
}

fn answers(are_all_shown: bool) -> Vec<Row<bool>> {
    let yes = match are_all_shown {
        true => Entry::new(true, "Apply and run these commands")
            .described("Import the settings, including the commands above"),
        false => Entry::new(true, "Show the next part")
            .described("All commands have to be shown before they can be applied"),
    };
    let no = Entry::new(false, "Cancel").described("Go back to the preview without importing");
    vec![Some(no), Some(yes)]
}

/// The rows of the commands, as many at once as fit with the question. `None` if
/// nothing does.
fn pages(commands: &[String], (columns, rows): Size) -> Option<Vec<Vec<String>>> {
    if columns < MIN_COLUMNS {
        return None;
    }
    let command_rows: Vec<_> = commands
        .iter()
        .flat_map(|command| wrapped(command, columns - INDENT))
        .collect();
    // As if each row had a page, so that the numbers in the question are the longest
    let most = vec![vec![]; command_rows.len() + 1];
    let other_rows = [
        (0, false),
        (0, true),
        (most.len() - 1, false),
        (most.len() - 1, true),
    ]
    .map(|(page, is_yes)| {
        let mut view = view_page(&most, page, is_yes, commands.len(), columns);
        view.render(Some(columns)).height()
    });
    let free = rows.checked_sub(other_rows.into_iter().max()?)?;
    (free > 0).then(|| command_rows.chunks(free).map(<[_]>::to_vec).collect())
}

/// Broken only where a row is full, so that nothing is left out between rows.
fn wrapped(command: &str, columns: usize) -> Vec<String> {
    let text = escaped(command);
    let mut rest = text.as_str();
    let mut row = "$ ".to_owned();
    let mut free = columns - row.len();
    let mut rows = Vec::new();
    let mut widths = HashMap::new();
    while !rest.is_empty() {
        let (cluster, after) = width::split_cluster(rest);
        let taken = *widths.entry(cluster).or_insert_with(|| {
            // As the screen draws it, if that is more
            let (drawn, _) = element!(Text(content: cluster)).measure(None);
            width::cluster_width(cluster).max(drawn)
        });
        if taken > free {
            rows.push(std::mem::replace(&mut row, "  ".into()));
            free = columns - row.len();
        }
        row.push_str(cluster);
        free = free.saturating_sub(taken);
        rest = after;
    }
    rows.push(row);
    rows
}

/// The shell commands that only the new settings run.
fn added_commands(before: &Value, after: &Value) -> Vec<String> {
    let before = commands(before);
    let mut added: Vec<String> = Vec::new();
    for command in commands(after) {
        if !before.contains(&command) && !added.iter().any(|other| other == command) {
            added.push(command.to_owned());
        }
    }
    added
}

fn commands(settings: &Value) -> Vec<&str> {
    let items = lines(settings).iter().filter_map(Value::as_array).flatten();
    let items = items.filter(|item| item["type"] == "custom-command");
    let commands = items.filter_map(|item| item["commandPath"].as_str());
    commands.filter(|command| !command.is_empty()).collect()
}

fn lines(settings: &Value) -> &[Value] {
    settings["lines"].as_array().map_or(&[], Vec::as_slice)
}

struct Change {
    name: String,
    before: String,
    after: String,
}

impl Change {
    fn new(name: String, before: Option<&Value>, after: Option<&Value>) -> Self {
        Change {
            name,
            before: shown(before),
            after: shown(after),
        }
    }
}

fn changes(before: &Value, after: &Value) -> Vec<Change> {
    let none = Map::new();
    let members = |settings: &Value| {
        let mut members = settings.as_object().unwrap_or(&none).clone();
        // The lines are compared by their widgets. The others aren't imported
        for name in ["lines", "version", "installation", "updatemessage"] {
            members.shift_remove(name);
        }
        members
    };
    let mut changes = Vec::new();
    add_changes("", &members(before), &members(after), &mut changes);
    add_line_changes(lines(before), lines(after), &mut changes);
    changes
}

fn add_changes(
    prefix: &str,
    before: &Map<String, Value>,
    after: &Map<String, Value>,
    changes: &mut Vec<Change>,
) {
    for (key, before, after) in different_members(before, after) {
        let name = format!("{prefix}{key}");
        match (before, after) {
            (Some(Value::Object(before)), Some(Value::Object(after))) => {
                add_changes(&format!("{name}."), before, after, changes);
            }
            _ => changes.push(Change::new(name, before, after)),
        }
    }
}

type Member<'a> = (&'a String, Option<&'a Value>, Option<&'a Value>);

fn different_members<'a>(
    before: &'a Map<String, Value>,
    after: &'a Map<String, Value>,
) -> impl Iterator<Item = Member<'a>> {
    let added = after.keys().filter(|key| !before.contains_key(*key));
    let members = before.keys().chain(added);
    let members = members.map(|key| (key, before.get(key), after.get(key)));
    members.filter(|(_, before, after)| before != after)
}

fn add_line_changes(before: &[Value], after: &[Value], changes: &mut Vec<Change>) {
    let items = |lines: &[Value], line: usize| -> Vec<Value> {
        let items = lines.get(line).and_then(Value::as_array);
        items.cloned().unwrap_or_default()
    };
    let kind = |item: &Value| item["type"].as_str().unwrap_or("unknown").to_owned();
    for line in 0..before.len().max(after.len()) {
        let (before, after) = (items(before, line), items(after, line));
        let number = line + 1;
        for index in 0..before.len().max(after.len()) {
            match (before.get(index), after.get(index)) {
                (Some(Value::Object(old)), Some(Value::Object(new))) => {
                    let kind = kind(&before[index]);
                    let members = different_members(old, new);
                    changes.extend(members.filter(|(key, ..)| *key != "id").map(
                        |(key, before, after)| {
                            Change::new(format!("{kind} (line {number}) {key}"), before, after)
                        },
                    ));
                }
                (None, Some(item)) => {
                    let name = format!("line {number} +{}", kind(item));
                    changes.push(Change::new(name, None, Some(&"[added]".into())));
                }
                (Some(item), None) => {
                    let name = format!("line {number} -{}", kind(item));
                    changes.push(Change::new(name, Some(&"[removed]".into()), None));
                }
                _ => {}
            }
        }
    }
}

fn shown(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "none".into(),
        Some(Value::String(text)) if text.is_empty() => "(empty)".into(),
        Some(Value::String(text)) => escaped(text),
        Some(value) => escaped(&value.to_string()),
    }
}

/// So that a file can't hide anything, or send codes to the terminal.
fn escaped(text: &str) -> String {
    let mut escaped = String::new();
    for c in text.chars() {
        match is_hidden(c) {
            true => escaped += &format!("\\u{:04x}", u32::from(c)),
            false => escaped.push(c),
        }
    }
    escaped
}

/// Whether the character isn't seen, or changes the order in which others are.
fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{17b4}'
                | '\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

/// The cases of src/tui/components/__tests__/ImportPreviewDialog.test.ts, and more.
#[cfg(test)]
mod tests {
    use super::*;
    use KeyCode::*;
    use serde_json::json;

    const SIZE: Size = (80, 24);

    fn open(name: &str, settings: &Value) -> ImportPreview {
        let name = format!("ccstatusline-rust-import-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, settings.to_string()).unwrap();
        let import = Import::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        ImportPreview::new(import)
    }

    fn command(command: &str) -> Value {
        json!({"id": "c", "type": "custom-command", "commandPath": command})
    }

    #[test]
    fn shows_the_changes_of_the_highlighted_mode() {
        let import = json!({"version": 4, "globalBold": true, "defaultSeparator": " | "});
        let mut screen = open("modes", &import);
        let settings = json!({"defaultPaddingSide": "left", "globalBold": false});
        let view = screen.view(&settings).to_string();
        assert!(
            view.contains("  defaultPaddingSide: left → both\n"),
            "{view}"
        );
        screen.press(Down, &settings, SIZE);
        let view = screen.view(&settings).to_string();
        let rows = "Import Preview\n  globalBold: false → true\n  defaultSeparator: none →  |\n2 changes\n";
        assert!(view.starts_with(rows), "{view}");
        // Stays while Cancel is highlighted
        screen.press(Down, &settings, SIZE);
        assert_eq!(screen.view(&settings).to_string().find("both"), None);
        assert!(matches!(
            screen.press(Enter, &settings, SIZE),
            Outcome::Close
        ));
    }

    #[test]
    fn names_the_changes_of_widgets() {
        let before = json!({
            "lines": [[{"id": "1", "type": "model", "bold": true}, {"type": "version"}], []],
            "powerline": {"enabled": false, "theme": "nord"}
        });
        let after = json!({
            "lines": [[{"id": "2", "type": "model", "color": "red"}], [{"type": "git\u{1b}"}]],
            "powerline": {"enabled": true, "theme": "nord"}
        });
        let changes = changes(&before, &after).into_iter();
        let changes = changes.map(|change| {
            let name = escaped(&change.name);
            format!("{name}: {} → {}", change.before, change.after)
        });
        let expected = [
            "powerline.enabled: false → true",
            "model (line 1) bold: true → none",
            "model (line 1) color: none → red",
            "line 1 -version: [removed] → none",
            "line 2 +git\\u001b: none → [added]",
        ];
        assert_eq!(changes.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn shows_all_commands_before_it_applies_them() {
        let long = [
            "x".repeat(3000),
            "全角の文字".repeat(300),
            format!("a{}; b", " ".repeat(500)),
        ];
        let items: Vec<_> = (0..30)
            .map(|index| command(&format!("echo {index}")))
            .collect();
        let lines = json!([long.clone().map(|text| command(&text)), items]);
        let settings = json!({});
        for size in [(80, 24), (100, 45), (40, 16)] {
            let mut screen = open("pages", &json!({"version": 4, "lines": lines}));
            screen.press(Enter, &settings, size);
            let applied = screen.applied(&settings);
            let pages = pages(&added_commands(&settings, &applied), size).unwrap();
            // Nothing is left out
            let rows: String = pages.concat().iter().map(|row| &row[2..]).collect();
            for text in &long {
                assert!(rows.contains(text.as_str()));
            }
            assert!(rows.ends_with("echo 29") && pages.len() > 1);
            for (page, rows) in pages.iter().enumerate() {
                let drawn = screen.view_confirming(&settings, size).render(Some(size.0));
                assert!(drawn.height() <= size.1, "{size:?}");
                let shown = drawn.to_string();
                for row in rows {
                    assert!(shown.contains(row.trim_end()), "{size:?} {row}");
                }
                assert_eq!(screen.confirming.unwrap().page, page);
                if page + 1 < pages.len() {
                    assert!(matches!(
                        screen.press(Enter, &settings, size),
                        Outcome::Stay
                    ));
                }
            }
            // It has to be chosen
            assert!(!screen.confirming.unwrap().is_yes);
            // Another size starts again
            let mut resized = Confirming::new(size, 1).at((90, 30), 1);
            assert_eq!((resized.page, resized.size), (0, (90, 30)));
            resized.page = 1;
            assert_eq!(resized.at((90, 30), 1), resized);
            screen.press(Down, &settings, size);
            assert!(matches!(
                screen.press(Enter, &settings, size),
                Outcome::Apply(_)
            ));
        }
    }

    /// A row can end right at the edge.
    #[test]
    fn fits_in_terminals_of_any_width() {
        let settings = json!({});
        for columns in 20..=120 {
            let size = (columns, 24);
            let text = "x".repeat(columns * 2) + &"全角".repeat(columns / 2);
            let import = json!({"version": 4, "lines": [[command(&text)]]});
            let mut screen = open("width", &import);
            screen.press(Enter, &settings, size);
            let drawn = screen
                .view_confirming(&settings, size)
                .render(Some(columns));
            assert!(drawn.height() <= size.1, "{columns}");
            let shown = drawn.to_string();
            for row in &pages(&[text], size).unwrap()[0] {
                assert!(shown.contains(row.as_str()), "{columns}: {row}");
            }
        }
    }

    #[test]
    fn applies_no_commands_that_do_not_fit() {
        let settings = json!({});
        let import = json!({"version": 4, "lines": [[command("date")]]});
        for size in [(80, 7), (19, 40), (0, 0)] {
            let mut screen = open("small", &import);
            for code in [Enter, Down, Enter, Down, Enter] {
                assert!(matches!(screen.press(code, &settings, size), Outcome::Stay));
            }
            let view = screen.view_confirming(&settings, size).to_string();
            assert!(size.0 == 0 || view.starts_with("The terminal"), "{view}");
            screen.press(Esc, &settings, size);
            assert!(!screen.is_confirming());
        }
    }

    #[test]
    fn shows_hidden_characters() {
        let text = "a\u{202e}b\u{200b}\u{2066}\u{feff}\u{e0041}\u{9b}";
        let expected = r"a\u202eb\u200b\u2066\ufeff\ue0041\u009b";
        assert_eq!(escaped(text), expected);
        assert_eq!(escaped("plain ✓ 日本語"), "plain ✓ 日本語");
    }

    #[test]
    fn applies_harmless_settings_at_once() {
        let mut screen = open("harmless", &json!({"version": 4, "globalBold": true}));
        let settings = json!({"colorLevel": 3});
        screen.press(Down, &settings, SIZE);
        let Outcome::Apply(applied) = screen.press(Enter, &settings, SIZE) else {
            panic!("not applied");
        };
        assert_eq!(applied, json!({"colorLevel": 3, "globalBold": true}));
        assert!(matches!(screen.press(Esc, &settings, SIZE), Outcome::Close));
    }

    #[test]
    fn asks_before_it_adds_commands() {
        let lines = json!([[
            command("date"),
            command("a\u{1b}[2J"),
            command("a\u{1b}[2J")
        ]]);
        let mut screen = open("commands", &json!({"version": 4, "lines": lines}));
        let settings = json!({"lines": [[command("date")]]});
        screen.press(Down, &settings, SIZE);
        let view = screen.view(&settings).to_string();
        assert!(view.contains("render:\n    $ a\\u001b[2J\n\n"), "{view}");
        assert!(matches!(
            screen.press(Enter, &settings, SIZE),
            Outcome::Stay
        ));
        let view = screen.view_confirming(&settings, SIZE).to_string();
        assert!(view.contains("    $ a\\u001b[2J\nApply this import? It adds a shell command"));
        // Both lead back to the same choice
        for code in [Enter, Esc] {
            assert!(matches!(screen.press(code, &settings, SIZE), Outcome::Stay));
            assert_eq!(screen.confirming, None);
            assert_eq!(screen.selected, Choice::Apply(Mode::Merge));
            screen.press(Enter, &settings, SIZE);
        }
        screen.press(Down, &settings, SIZE);
        assert!(matches!(
            screen.press(Enter, &settings, SIZE),
            Outcome::Apply(_)
        ));
        // One that it has already
        let settings = json!({"lines": lines});
        let mut screen = open("known", &json!({"version": 4, "lines": lines}));
        assert!(matches!(
            screen.press(Enter, &settings, SIZE),
            Outcome::Apply(_)
        ));
    }
}
