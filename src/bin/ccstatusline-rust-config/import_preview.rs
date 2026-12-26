//! Shows what an import changes before it is applied.

use ccstatusline_rust::settings_file::transfer::{Import, Mode};
use iocraft::prelude::*;
use serde_json::{Map, Value};

use crate::menu::{self, Entry, Row};

/// What fits below the preview in a small terminal.
const MAX_PAGE_CHARACTERS: usize = 240;
const MAX_PAGE_PIECES: usize = 3;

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
#[derive(Debug, PartialEq)]
struct Confirming {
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

    pub fn press(&mut self, code: KeyCode, settings: &Value) -> Outcome {
        if let Some(Confirming { page, is_yes }) = &mut self.confirming {
            let applied = self.import.applied_to(settings, self.mode);
            let last = pages(&added_commands(settings, &applied)).len() - 1;
            match code {
                KeyCode::Enter if *is_yes && *page < last => {
                    *page += 1;
                    *is_yes = *page < last;
                }
                KeyCode::Enter if *is_yes => return Outcome::Apply(applied),
                KeyCode::Enter | KeyCode::Esc => self.confirming = None,
                _ => *is_yes = menu::moved(&answers(*page == last), *is_yes, code),
            }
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
                self.confirming = Some(Confirming {
                    page: 0,
                    is_yes: pages(&commands).len() > 1,
                });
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
            element!(View(padding_left: 4) { Text(content: command) })
        });
        if let Some(Confirming { page, is_yes }) = self.confirming {
            let pages = pages(&commands);
            let count = match commands.len() {
                1 => "a shell command".to_owned(),
                count => format!("{count} shell commands"),
            };
            let part = match pages.len() {
                1 => "shown above".to_owned(),
                count => format!("part {} of {count} above", page + 1),
            };
            let question = format!(
                "Apply this import? It adds {count}, {part}, that will run on every status line \
                 render."
            );
            let shown_commands = pages[page]
                .iter()
                .map(|piece| element!(View(padding_left: 4) { Text(content: piece.clone()) }));
            let answers = answers(page + 1 == pages.len());
            return element! {
                View(flex_direction: FlexDirection::Column) {
                    Text(content: "Import Preview", weight: Weight::Bold)
                    #(shown_commands)
                    Text(content: question, color: Color::Yellow)
                    View(margin_top: 1) {
                        #(menu::view(&answers, is_yes, menu::ANSWER))
                    }
                }
            }
            .into();
        }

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

/// The commands in pieces that can be seen at once. A long one goes on in the next.
fn pages(commands: &[String]) -> Vec<Vec<String>> {
    let mut pages: Vec<Vec<String>> = Vec::new();
    let mut free = 0;
    for command in commands {
        let command: Vec<_> = format!("$ {}", escaped(command)).chars().collect();
        for piece in command.chunks(MAX_PAGE_CHARACTERS) {
            match pages.last_mut() {
                Some(page) if piece.len() <= free && page.len() < MAX_PAGE_PIECES => {
                    page.push(piece.iter().collect());
                }
                _ => {
                    free = MAX_PAGE_CHARACTERS;
                    pages.push(vec![piece.iter().collect()]);
                }
            }
            free -= piece.len();
        }
    }
    pages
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
        screen.press(Down, &settings);
        let view = screen.view(&settings).to_string();
        let rows = "Import Preview\n  globalBold: false → true\n  defaultSeparator: none →  |\n2 changes\n";
        assert!(view.starts_with(rows), "{view}");
        // Stays while Cancel is highlighted
        screen.press(Down, &settings);
        assert_eq!(screen.view(&settings).to_string().find("both"), None);
        assert!(matches!(screen.press(Enter, &settings), Outcome::Close));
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
        let long = "x".repeat(MAX_PAGE_CHARACTERS);
        let items = ["a", &long, "b", "c", "d", "e"].map(command);
        let lines = json!([items]);
        let mut screen = open("pages", &json!({"version": 4, "lines": lines}));
        let settings = json!({});
        let applied = screen.applied(&settings);
        let pages = pages(&added_commands(&settings, &applied));
        let expected = [
            vec!["$ a".to_owned()],
            vec![format!("$ {}", &long[2..])],
            vec!["xx".into(), "$ b".into(), "$ c".into()],
            vec!["$ d".into(), "$ e".into()],
        ];
        assert_eq!(pages, expected);
        screen.press(Enter, &settings);
        for part in 1..4 {
            let view = screen.view(&settings).to_string();
            assert!(view.contains(&format!("part {part} of 4 above")), "{view}");
            assert!(view.contains("Show the next part"));
            assert!(matches!(screen.press(Enter, &settings), Outcome::Stay));
        }
        // It has to be chosen
        let last = Confirming {
            page: 3,
            is_yes: false,
        };
        assert_eq!(screen.confirming, Some(last));
        screen.press(Down, &settings);
        assert!(matches!(screen.press(Enter, &settings), Outcome::Apply(_)));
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
        screen.press(Down, &settings);
        let Outcome::Apply(applied) = screen.press(Enter, &settings) else {
            panic!("not applied");
        };
        assert_eq!(applied, json!({"colorLevel": 3, "globalBold": true}));
        assert!(matches!(screen.press(Esc, &settings), Outcome::Close));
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
        screen.press(Down, &settings);
        let view = screen.view(&settings).to_string();
        assert!(view.contains("render:\n    $ a\\u001b[2J\n\n"), "{view}");
        assert!(matches!(screen.press(Enter, &settings), Outcome::Stay));
        let view = screen.view(&settings).to_string();
        assert!(view.contains("    $ a\\u001b[2J\nApply this import? It adds a shell command"));
        // Both lead back to the same choice
        for code in [Enter, Esc] {
            assert!(matches!(screen.press(code, &settings), Outcome::Stay));
            assert_eq!(screen.confirming, None);
            assert_eq!(screen.selected, Choice::Apply(Mode::Merge));
            screen.press(Enter, &settings);
        }
        screen.press(Down, &settings);
        assert!(matches!(screen.press(Enter, &settings), Outcome::Apply(_)));
        // One that it has already
        let settings = json!({"lines": lines});
        let mut screen = open("known", &json!({"version": 4, "lines": lines}));
        assert!(matches!(screen.press(Enter, &settings), Outcome::Apply(_)));
    }
}
