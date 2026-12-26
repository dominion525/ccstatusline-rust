//! The screen with the widgets of a line.

use std::hash::{BuildHasher, Hasher, RandomState};

use iocraft::prelude::*;
use serde_json::{Map, Value, json};

use crate::catalog;
use crate::dialog;
use crate::item_editor::{self, ItemEditor};
use crate::menu;
use crate::metadata;
use crate::picker::{Outcome, Picker, Purpose};
use crate::widget_options::{self, Effect};

/// What Space goes through for a separator.
const SEPARATORS: [&str; 4] = ["|", "-", ",", " "];

/// For new widgets with Powerline.
const BACKGROUNDS: [&str; 15] = [
    "bgRed",
    "bgGreen",
    "bgYellow",
    "bgBlue",
    "bgMagenta",
    "bgCyan",
    "bgWhite",
    "bgBrightBlack",
    "bgBrightRed",
    "bgBrightGreen",
    "bgBrightYellow",
    "bgBrightBlue",
    "bgBrightMagenta",
    "bgBrightCyan",
    "bgBrightWhite",
];

pub struct ItemList {
    line: usize,
    selected: usize,
    mode: Mode,
}

enum Mode {
    Choosing,
    /// The arrow keys move the highlighted item.
    Moving,
    /// It asks whether to remove all items.
    Clearing {
        is_yes: bool,
    },
    Picking {
        picker: Picker,
        /// What a new item has besides its type. Made up once, so that it is
        /// what the preview showed.
        new_item: Value,
    },
    Editing(Box<dyn ItemEditor>),
}

impl ItemList {
    pub fn new(line: usize) -> Self {
        ItemList {
            line,
            selected: 0,
            mode: Mode::Choosing,
        }
    }

    /// Whether the screen stays open.
    pub fn press(&mut self, code: KeyCode, settings: &mut Value) -> bool {
        match &mut self.mode {
            Mode::Choosing => return self.press_while_choosing(code, settings),
            Mode::Moving => match code {
                KeyCode::Enter | KeyCode::Esc => self.mode = Mode::Choosing,
                _ => {
                    let items = items_mut(settings, self.line);
                    let target = neighbor(items.len(), self.selected, code);
                    let moved = items.remove(self.selected);
                    items.insert(target, moved);
                    self.selected = target;
                }
            },
            Mode::Clearing { is_yes } => {
                if let Some(is_yes) = dialog::answer(is_yes, code) {
                    if is_yes {
                        items_mut(settings, self.line).clear();
                        self.selected = 0;
                    }
                    self.mode = Mode::Choosing;
                }
            }
            Mode::Picking { picker, new_item } => match picker.press(code) {
                Outcome::Open => {}
                Outcome::Cancelled => self.mode = Mode::Choosing,
                Outcome::Picked(kind) => {
                    let items = items_mut(settings, self.line);
                    self.selected = place(items, picker.purpose, self.selected, kind, new_item);
                    self.mode = Mode::Choosing;
                }
            },
            Mode::Editing(editor) => {
                let outcome = editor.press(code);
                if outcome == item_editor::Outcome::Done {
                    editor.apply(&mut items_mut(settings, self.line)[self.selected]);
                }
                if outcome != item_editor::Outcome::Open {
                    self.mode = Mode::Choosing;
                }
            }
        }
        true
    }

    fn press_while_choosing(&mut self, code: KeyCode, settings: &mut Value) -> bool {
        match code {
            KeyCode::Esc => return false,
            KeyCode::Char('a') => self.pick(Purpose::Add, settings),
            KeyCode::Char('i') => self.pick(Purpose::Insert, settings),
            _ => {}
        }
        let selected = self.selected;
        let options = Options::of(settings, self.line, selected);
        let clone_background = new_background(settings, self.line, selected + 1);
        let items = items_mut(settings, self.line);
        let count = items.len();
        let Some(item) = items.get_mut(selected).and_then(Value::as_object_mut) else {
            return true;
        };
        match code {
            KeyCode::Up | KeyCode::Down => self.selected = neighbor(count, selected, code),
            KeyCode::Left | KeyCode::Right => self.pick(Purpose::Change, settings),
            KeyCode::Enter => self.mode = Mode::Moving,
            KeyCode::Char('d') => {
                items.remove(selected);
                self.selected = selected.min(items.len().saturating_sub(1));
            }
            KeyCode::Char('k') => {
                let mut clone = item.clone();
                clone.insert("id".into(), new_id().into());
                if let Some(background) = clone_background {
                    clone.insert("backgroundColor".into(), background.into());
                }
                items.insert(selected + 1, clone.into());
                self.selected = selected + 1;
            }
            KeyCode::Char('c') => self.mode = Mode::Clearing { is_yes: true },
            KeyCode::Char(' ') if options.is_separator => {
                let current = SEPARATORS.iter().position(|text| *text == separator(item));
                let next = current.map_or(0, |index| index + 1) % SEPARATORS.len();
                item.insert("character".into(), SEPARATORS[next].into());
            }
            KeyCode::Char('r') if options.has_raw_value => {
                let is_raw = item.get("rawValue") == Some(&Value::Bool(true));
                item.insert("rawValue".into(), (!is_raw).into());
            }
            KeyCode::Char('m') if options.can_merge => {
                let is_last = selected + 1 == count;
                match item.get("merge") {
                    None => {
                        item.insert("merge".into(), true.into());
                    }
                    Some(Value::Bool(true)) if !is_last => {
                        item.insert("merge".into(), "no-padding".into());
                    }
                    Some(_) => {
                        item.shift_remove("merge");
                    }
                }
            }
            KeyCode::Char('x') if options.can_exclude_from_align => {
                if item.get("excludeFromAutoAlign") == Some(&Value::Bool(true)) {
                    item.shift_remove("excludeFromAutoAlign");
                } else {
                    item.insert("excludeFromAutoAlign".into(), true.into());
                }
            }
            KeyCode::Char(c) => {
                let item = &mut items[selected];
                let keys = widget_options::keys(item).into_iter();
                match keys.filter(|key| key.key == c).map(|key| key.effect).next() {
                    Some(Effect::Change(change)) => change(item),
                    Some(Effect::Edit(part)) => {
                        let item = item.clone();
                        self.mode = Mode::Editing(item_editor::open(part, &item, settings));
                    }
                    None => {}
                }
            }
            _ => {}
        }
        true
    }

    fn pick(&mut self, purpose: Purpose, settings: &Value) {
        let items = items(settings, self.line);
        let current = items.get(self.selected).map(kind);
        let mut new_item = json!({"id": new_id()});
        let place = place_for_new(purpose, items.len(), self.selected);
        if let Some(background) = new_background(settings, self.line, place) {
            new_item["backgroundColor"] = background.into();
        }
        self.mode = Mode::Picking {
            picker: Picker::new(purpose, current, settings),
            new_item,
        };
    }

    pub fn takes_text(&self) -> bool {
        match &self.mode {
            Mode::Picking { .. } => true,
            Mode::Editing(editor) => editor.takes_text(),
            Mode::Choosing | Mode::Moving | Mode::Clearing { .. } => false,
        }
    }

    /// The settings with what is highlighted in the picker or typed in an editor.
    pub fn previewed(&self, settings: &Value) -> Option<Value> {
        let mut settings = settings.clone();
        let items = items_mut(&mut settings, self.line);
        match &self.mode {
            Mode::Picking { picker, new_item } => {
                let kind = picker.highlighted()?;
                place(items, picker.purpose, self.selected, kind, new_item);
            }
            Mode::Editing(editor) if editor.is_previewed() => {
                editor.apply(&mut items[self.selected]);
            }
            _ => return None,
        }
        Some(settings)
    }

    /// For a screen of that size.
    pub fn view(&self, settings: &Value, columns: usize, rows: usize) -> AnyElement<'static> {
        if let Mode::Clearing { is_yes } = self.mode {
            return self.view_clearing(is_yes);
        }
        if let Mode::Editing(editor) = &self.mode {
            return editor.view();
        }
        let line = self.line + 1;
        let mut title =
            vec![MixedTextContent::new(format!("Edit Line {line} ")).weight(Weight::Bold)];
        match &self.mode {
            Mode::Moving => title.push(MixedTextContent::new("[MOVE MODE]").color(Color::Blue)),
            Mode::Picking { picker, .. } => {
                title.push(MixedTextContent::new(picker.title()).color(Color::Cyan));
            }
            _ => {}
        }
        let disabled_by = if settings["powerline"]["enabled"] == true {
            Some("Powerline mode")
        } else if settings["defaultSeparator"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
        {
            Some("Default separator")
        } else {
            None
        };
        title.extend(disabled_by.map(|what| {
            let text = format!("  ⚠ {what} active: manual separators disabled");
            MixedTextContent::new(text).color(Color::Yellow)
        }));
        let content = match &self.mode {
            Mode::Picking { picker, .. } => picker.view(columns, rows),
            _ => self.view_items(settings),
        };
        element! {
            View(flex_direction: FlexDirection::Column) {
                MixedText(contents: title)
                #(content)
            }
        }
        .into()
    }

    fn view_items(&self, settings: &Value) -> Vec<AnyElement<'static>> {
        let items = items(settings, self.line);
        let is_moving = matches!(self.mode, Mode::Moving);
        let help = if is_moving {
            "↑↓ to move widget, ESC or Enter to exit move mode".to_owned()
        } else {
            Options::of(settings, self.line, self.selected).help(!items.is_empty())
        };
        let keys = match items.get(self.selected) {
            Some(item) if !is_moving => widget_options::keys(item),
            _ => vec![],
        };
        let keys: Vec<_> = keys.iter().map(|key| key.label).collect();
        let mut view: Vec<AnyElement> = vec![
            element!(Text(content: help, weight: Weight::Light)).into(),
            element!(Text(content: format!("{} ", keys.join(", ")), weight: Weight::Light)).into(),
            element!(Text(content: " ")).into(),
        ];
        let Some(current) = items.get(self.selected) else {
            let text = "No widgets. Press 'a' to add one.";
            view.push(element!(Text(content: text, weight: Weight::Light)).into());
            return view;
        };
        let highlight = if is_moving {
            menu::MOVING
        } else {
            menu::CHOICE
        };
        for (index, item) in items.iter().enumerate() {
            let name = match catalog::get(kind(item)) {
                Some(entry) if entry.kind == "separator" => {
                    let text = item.as_object().map_or("|", separator);
                    let text = if text == " " { "(space)" } else { text };
                    format!("Separator {text}")
                }
                Some(_) => widget_options::name(item),
                None => format!("Unknown: {}", kind(item)),
            };
            let options = Options::of(settings, self.line, index);
            let mut states = widget_options::states(item);
            if options.has_raw_value && item["rawValue"] == true {
                states += " (raw value)";
            }
            if item["merge"] == true {
                states += " (merged→)";
            } else if item["merge"] == "no-padding" {
                states += " (merged-no-pad→)";
            }
            if options.can_exclude_from_align && item["excludeFromAutoAlign"] == true {
                states += " (no-align)";
            }
            view.push(menu::line(
                index == self.selected,
                highlight,
                vec![MixedTextContent::new(format!("{}. {name}", index + 1))],
                vec![MixedTextContent::new(states).weight(Weight::Light)],
            ));
        }
        let description = catalog::get(kind(current)).map(|entry| entry.description.as_str());
        view.push(menu::description(
            description.unwrap_or("Unknown widget type"),
        ));
        view
    }

    fn view_clearing(&self, is_yes: bool) -> AnyElement<'static> {
        let line = self.line + 1;
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: "⚠ Confirm Clear Line", weight: Weight::Bold, color: Color::Yellow)
                View(margin_top: 1, flex_direction: FlexDirection::Column) {
                    Text(content: format!("This will remove all widgets from Line {line}."))
                    Text(content: "This action cannot be undone!", color: Color::Red)
                }
                View(margin_top: 1) {
                    Text(content: "Continue?")
                }
                View(margin_top: 1) {
                    #(dialog::view_answers(is_yes))
                }
            }
        }
        .into()
    }
}

/// What can be done with an item, besides what can be done with all.
struct Options {
    is_separator: bool,
    has_raw_value: bool,
    can_merge: bool,
    can_exclude_from_align: bool,
}

impl Options {
    fn of(settings: &Value, line: usize, index: usize) -> Self {
        let items = items(settings, line);
        let item = items.get(index);
        let kind = item.map_or("", kind);
        let is_widget = item.is_some() && !["separator", "flex-separator"].contains(&kind);
        let is_merged = |item: &Value| !matches!(item["merge"], Value::Null | Value::Bool(false));
        let is_last = index + 1 >= items.len();
        let powerline = &settings["powerline"];
        let aligns = powerline["enabled"] == true && powerline["autoAlign"] == true;
        let previous = index.checked_sub(1).and_then(|index| items.get(index));
        Options {
            is_separator: kind == "separator",
            has_raw_value: catalog::get(kind).is_some_and(|entry| entry.supports_raw_value),
            // Of the last one it can only be undone
            can_merge: is_widget && (!is_last || item.is_some_and(is_merged)),
            can_exclude_from_align: is_widget && aligns && !previous.is_some_and(is_merged),
        }
    }

    fn help(&self, has_items: bool) -> String {
        let mut help = String::from(match has_items {
            true => "↑↓ select, ←→ open type picker",
            false => "(a)dd via picker, (i)nsert via picker",
        });
        for (is_possible, text) in [
            (self.is_separator, ", Space edit separator"),
            (
                has_items,
                ", Enter to move, (a)dd via picker, (i)nsert via picker, (k) clone, (d)elete, \
                 (c)lear line",
            ),
            (self.has_raw_value, ", (r)aw value"),
            (self.can_merge, ", (m)erge"),
            (self.can_exclude_from_align, ", e(x)clude align"),
            (true, ", ESC back"),
        ] {
            if is_possible {
                help += text;
            }
        }
        help
    }
}

fn items(settings: &Value, line: usize) -> &[Value] {
    settings["lines"][line]
        .as_array()
        .map_or(&[], Vec::as_slice)
}

fn items_mut(settings: &mut Value, line: usize) -> &mut Vec<Value> {
    let items = settings["lines"][line].as_array_mut();
    items.expect("a line of valid settings")
}

fn kind(item: &Value) -> &str {
    item["type"].as_str().unwrap_or_default()
}

fn separator(item: &Map<String, Value>) -> &str {
    item.get("character").and_then(Value::as_str).unwrap_or("|")
}

fn neighbor(count: usize, index: usize, code: KeyCode) -> usize {
    let indexes: Vec<_> = (0..count).collect();
    menu::next(&indexes, index, code)
}

fn place_for_new(purpose: Purpose, count: usize, selected: usize) -> usize {
    match purpose {
        Purpose::Add if count > 0 => selected + 1,
        _ => selected,
    }
}

/// Puts a widget of that type where the picker was opened for it. Returns its
/// place.
fn place(
    items: &mut Vec<Value>,
    purpose: Purpose,
    selected: usize,
    kind: &str,
    new_item: &Value,
) -> usize {
    if purpose == Purpose::Change {
        let item = &mut items[selected];
        if self::kind(item) != kind {
            item["type"] = kind.into();
            // It names what the old widget shows
            metadata::remove(item, &["label"]);
        }
        return selected;
    }
    let index = place_for_new(purpose, items.len(), selected);
    let mut item = new_item.clone();
    item["type"] = kind.into();
    items.insert(index, item);
    index
}

/// With Powerline, a color unlike those of the items beside it.
fn new_background(settings: &Value, line: usize, index: usize) -> Option<&'static str> {
    let powerline = &settings["powerline"];
    if powerline["enabled"] != true || powerline["theme"] == "custom" {
        return None;
    }
    let items = items(settings, line);
    let beside = [index.checked_sub(1), Some(index)];
    let used = beside.map(|index| items.get(index?)?["backgroundColor"].as_str());
    let mut free = BACKGROUNDS.to_vec();
    free.retain(|color| !used.contains(&Some(color)));
    Some(free[random() as usize % free.len()])
}

/// A random UUID, as the original has them.
fn new_id() -> String {
    let (high, low) = (random(), random());
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        high >> 32,
        high >> 16 & 0xffff,
        high & 0xfff,
        low >> 48 & 0x3fff | 0x8000,
        low & 0xffff_ffff_ffff
    )
}

/// The standard library seeds its hash maps with random numbers.
fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTER: KeyCode = KeyCode::Enter;
    const ESC: KeyCode = KeyCode::Esc;
    const DOWN: KeyCode = KeyCode::Down;
    const UP: KeyCode = KeyCode::Up;

    fn letter(c: char) -> KeyCode {
        KeyCode::Char(c)
    }

    fn typed(text: &str) -> Vec<KeyCode> {
        text.chars().map(KeyCode::Char).collect()
    }

    struct Test {
        settings: Value,
        screen: ItemList,
    }

    impl Test {
        fn new(items: Value) -> Self {
            Test {
                settings: json!({"lines": [[], items]}),
                screen: ItemList::new(1),
            }
        }

        fn press(&mut self, codes: &[KeyCode]) -> &mut Self {
            for code in codes {
                assert!(self.screen.press(*code, &mut self.settings), "{code:?}");
            }
            self
        }

        fn items(&self) -> &Value {
            &self.settings["lines"][1]
        }

        /// The types of the items, the highlighted one in brackets.
        fn kinds(&self) -> String {
            let items = self.items().as_array().unwrap().iter().enumerate();
            let kinds = items.map(|(index, item)| match index == self.screen.selected {
                true => format!("[{}]", kind(item)),
                false => kind(item).to_owned(),
            });
            kinds.collect::<Vec<_>>().join(" ")
        }

        fn view(&self) -> String {
            self.screen.view(&self.settings, 200, 40).to_string()
        }
    }

    fn three() -> Test {
        Test::new(json!([
            {"id": "1", "type": "model"},
            {"id": "2", "type": "separator"},
            {"id": "3", "type": "version"},
        ]))
    }

    #[test]
    fn adds_after_and_inserts_before_the_highlighted_one() {
        let version = typed("vim");
        let mut test = three();
        test.press(&[letter('a')]).press(&version).press(&[ENTER]);
        assert_eq!(test.kinds(), "model [vim-mode] separator version");
        test.press(&[letter('i')]).press(&version).press(&[ENTER]);
        assert_eq!(test.kinds(), "model [vim-mode] vim-mode separator version");
        let ids = [&test.items()[1]["id"], &test.items()[2]["id"]];
        assert_ne!(ids[0], ids[1]);
        for key in ['a', 'i'] {
            let mut test = Test::new(json!([]));
            test.press(&[letter(key)]).press(&version).press(&[ENTER]);
            assert_eq!(test.kinds(), "[vim-mode]");
        }
    }

    #[test]
    fn previews_what_is_added() {
        let mut test = three();
        test.settings["powerline"] = json!({"enabled": true});
        test.press(&[letter('a')]);
        assert_eq!(test.screen.previewed(&test.settings), None);
        test.press(&typed("vim"));
        let previewed = test.screen.previewed(&test.settings).unwrap();
        assert_eq!(test.kinds(), "[model] separator version");
        test.press(&[ENTER]);
        assert_eq!(previewed, test.settings);
        assert_eq!(test.screen.previewed(&test.settings), None);
        assert!(test.items()[1]["backgroundColor"].is_string());
    }

    #[test]
    fn changes_the_type_and_keeps_the_rest() {
        let item =
            json!({"id": "1", "type": "model", "bold": true, "metadata": {"label": "L", "x": "1"}});
        let mut test = Test::new(json!([item]));
        test.press(&[KeyCode::Left, ENTER, ENTER]);
        assert_eq!(test.items()[0], item);
        test.press(&[KeyCode::Right])
            .press(&typed("vim"))
            .press(&[ENTER]);
        let changed = json!({"id": "1", "type": "vim-mode", "bold": true, "metadata": {"x": "1"}});
        assert_eq!(test.items()[0], changed);

        let labeled = json!([{"id": "1", "type": "model", "metadata": {"label": "L"}}]);
        for items in [labeled, json!([{"id": "1", "type": "model"}])] {
            let mut test = Test::new(items);
            test.press(&[KeyCode::Right])
                .press(&typed("vim"))
                .press(&[ENTER]);
            assert_eq!(test.items()[0], json!({"id": "1", "type": "vim-mode"}));
        }
    }

    #[test]
    fn cancels_the_picker() {
        let mut test = three();
        test.press(&[letter('i'), letter('m'), ESC, ESC]);
        assert_eq!(test.kinds(), "[model] separator version");
        assert!(!test.screen.press(ESC, &mut test.settings));
    }

    #[test]
    fn deletes_and_clones() {
        let mut test = three();
        test.press(&[DOWN, DOWN, letter('d')]);
        assert_eq!(test.kinds(), "model [separator]");
        test.press(&[UP, letter('k')]);
        assert_eq!(test.kinds(), "model [model] separator");
        assert_ne!(test.items()[0]["id"], test.items()[1]["id"]);
        test.press(&[
            letter('d'),
            letter('d'),
            letter('d'),
            letter('d'),
            letter('k'),
        ]);
        assert_eq!(test.kinds(), "");
        assert!(test.view().ends_with("No widgets. Press 'a' to add one.\n"));
    }

    #[test]
    fn moves_around_the_ends() {
        let mut test = three();
        test.press(&[ENTER, UP]);
        assert_eq!(test.kinds(), "separator version [model]");
        assert!(test.view().contains("◆  3. Model\n"));
        test.press(&[ESC, DOWN]);
        assert_eq!(test.kinds(), "[separator] version model");
    }

    #[test]
    fn clears_the_line_after_a_yes() {
        let mut test = three();
        test.press(&[letter('c'), ESC]);
        assert_eq!(test.kinds(), "[model] separator version");
        test.press(&[DOWN, letter('c')]);
        assert!(
            test.view()
                .contains("This will remove all widgets from Line 2.")
        );
        test.press(&[ENTER]);
        assert_eq!(test.kinds(), "");
        test.press(&[letter('c')]);
        assert!(matches!(test.screen.mode, Mode::Choosing));
    }

    #[test]
    fn goes_through_the_separators() {
        let mut test = three();
        test.press(&[letter(' '), DOWN]);
        assert!(test.view().contains("▶  2. Separator |\n"));
        for (text, shown) in [("-", "-"), (",", ","), (" ", "(space)"), ("|", "|")] {
            test.press(&[letter(' ')]);
            assert_eq!(test.items()[1]["character"], text);
            assert!(test.view().contains(&format!("2. Separator {shown}\n")));
        }
        test.settings["lines"][1][1]["character"] = "x".into();
        test.press(&[letter(' ')]);
        assert_eq!(test.items()[1]["character"], "|");
        assert_eq!(test.items()[0].get("character"), None);
    }

    #[test]
    fn switches_raw_values_and_merging() {
        let mut test = three();
        test.press(&[letter('r'), letter('m')]);
        assert!(test.view().contains("1. Model (raw value) (merged→)\n"));
        test.press(&[letter('r'), letter('m')]);
        assert_eq!(test.items()[0]["rawValue"], false);
        assert!(test.view().contains("1. Model (merged-no-pad→)\n"));
        test.press(&[letter('m')]);
        assert_eq!(test.items()[0].get("merge"), None);
        // Not for a separator, nor for the last one
        test.press(&[DOWN, letter('r'), letter('m'), DOWN, letter('m')]);
        assert_eq!(test.items()[1], json!({"id": "2", "type": "separator"}));
        assert_eq!(test.items()[2], json!({"id": "3", "type": "version"}));
        assert!(!test.view().contains("(m)erge"));
        test.settings["lines"][1][2]["merge"] = true.into();
        assert!(test.view().contains("(m)erge"));
        test.press(&[letter('m')]);
        assert_eq!(test.items()[2].get("merge"), None);
    }

    #[test]
    fn excludes_from_the_alignment_of_powerline() {
        let mut test = three();
        test.press(&[letter('x')]);
        assert_eq!(test.items()[0].get("excludeFromAutoAlign"), None);
        test.settings["powerline"] = json!({"enabled": true, "autoAlign": true});
        test.press(&[letter('x')]);
        assert!(test.view().contains("1. Model (no-align)\n"));
        assert!(
            test.view()
                .contains("⚠ Powerline mode active: manual separators disabled\n")
        );
        test.press(&[letter('x')]);
        assert_eq!(test.items()[0].get("excludeFromAutoAlign"), None);
        // The one before it decides
        test.settings["lines"][1][1]["merge"] = true.into();
        test.press(&[UP, letter('x')]);
        assert_eq!(test.items()[2].get("excludeFromAutoAlign"), None);
    }

    #[test]
    fn makes_up_ids_and_backgrounds() {
        let id = new_id();
        let parts: Vec<_> = id.split('-').map(str::len).collect();
        assert_eq!(parts, [8, 4, 4, 4, 12]);
        assert!(
            id[14..].starts_with('4') && "89ab".contains(&id[19..20]),
            "{id}"
        );

        let mut settings = json!({"lines": [[
            {"id": "1", "type": "model", "backgroundColor": "bgRed"},
            {"id": "2", "type": "model", "backgroundColor": "bgBlue"},
        ]]});
        assert_eq!(new_background(&settings, 0, 1), None);
        settings["powerline"] = json!({"enabled": true, "theme": "custom"});
        assert_eq!(new_background(&settings, 0, 1), None);
        settings["powerline"]["theme"] = "nord".into();
        for _ in 0..200 {
            let color = new_background(&settings, 0, 1).unwrap();
            assert!(!["bgRed", "bgBlue"].contains(&color));
        }
    }

    #[test]
    fn sets_what_the_widget_has() {
        let mut test = Test::new(json!([{"id": "1", "type": "tokens-input"}]));
        assert!(
            test.view()
                .contains("\n(.) precision, (h)ide…, (e)dit label…\n")
        );
        test.press(&[letter('.'), letter('h')]);
        assert!(test.view().contains("[ ] when token count is zero"));
        test.press(&[letter(' '), ESC]);
        assert!(test.view().contains("1. Tokens Input (compact)\n"));
        test.press(&[letter('h'), letter(' '), ENTER]);
        assert!(
            test.view()
                .contains("1. Tokens Input (compact) (hide: zero)\n")
        );
        // Not a key of this one
        let before = test.items().clone();
        test.press(&[letter('l')]);
        assert_eq!(*test.items(), before);
    }

    #[test]
    fn edits_texts_of_the_widget() {
        let mut test =
            Test::new(json!([{"id": "1", "type": "model"}, {"id": "2", "type": "custom-text"}]));
        test.press(&[letter('e'), KeyCode::Backspace, letter('!')]);
        let previewed = test.screen.previewed(&test.settings).unwrap();
        assert_eq!(previewed["lines"][1][0]["metadata"]["label"], "Model:!");
        test.press(&[ESC]);
        assert_eq!(test.screen.previewed(&test.settings), None);
        assert_eq!(test.items()[0], json!({"id": "1", "type": "model"}));
        // Letters are text here, not keys
        test.press(&[DOWN, letter('e')])
            .press(&typed("add"))
            .press(&[ENTER]);
        assert_eq!(test.kinds(), "model [custom-text]");
        assert!(test.view().contains("2. Custom Text (add)\n"));
    }

    #[test]
    fn shows_widgets_it_does_not_know() {
        let test = Test::new(json!([{"id": "1", "type": "from-the-future"}]));
        let view = test.view();
        assert!(view.ends_with("▶  1. Unknown: from-the-future\n\n  Unknown widget type\n"));
    }
}
