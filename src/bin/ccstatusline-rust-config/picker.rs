//! Chooses a widget from the catalog, by category or by a search.

use iocraft::prelude::*;
use serde_json::Value;

use crate::catalog::{self, Entry};
use crate::menu;

const ALL: &str = "All";

/// The columns that the description is indented by.
const INDENT: u16 = 2;

/// The rows besides the list and its description: the title, the help, the
/// search, two blank ones, and the two that count the hidden entries.
const OTHER_ROWS: usize = 7;
const MIN_VISIBLE: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Purpose {
    Change,
    Add,
    Insert,
}

pub struct Picker {
    pub purpose: Purpose,
    entries: Vec<&'static Entry>,
    level: Level,
    category: &'static str,
    /// The type of the highlighted widget.
    selected: Option<&'static str>,
    /// Searches all widgets.
    category_query: String,
    /// Searches the category.
    widget_query: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Level {
    Categories,
    Widgets,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Open,
    Cancelled,
    Picked(&'static str),
}

impl Picker {
    /// With the widget highlighted that is to change.
    pub fn new(purpose: Purpose, current: Option<&str>, settings: &Value) -> Self {
        let separator = settings["defaultSeparator"].as_str().unwrap_or_default();
        let has_separators = settings["powerline"]["enabled"] != true && separator.is_empty();
        let entries = catalog::entries().iter();
        let current = current.filter(|_| purpose == Purpose::Change);
        let mut picker = Picker {
            purpose,
            entries: entries
                .filter(|entry| has_separators || entry.kind != "separator")
                .collect(),
            level: Level::Categories,
            category: ALL,
            selected: current.and_then(|kind| Some(catalog::get(kind)?.kind.as_str())),
            category_query: String::new(),
            widget_query: String::new(),
        };
        picker.select_one_that_is_listed();
        picker
    }

    /// Whether it lists widgets, not categories.
    fn lists_widgets(&self) -> bool {
        self.level == Level::Widgets || !self.category_query.trim().is_empty()
    }

    /// The type of the widget that is highlighted on the screen.
    pub fn highlighted(&self) -> Option<&'static str> {
        self.selected.filter(|_| self.lists_widgets())
    }

    fn categories(&self) -> Vec<&'static str> {
        let mut categories = vec![ALL];
        for entry in &self.entries {
            if !categories.contains(&entry.category.as_str()) {
                categories.push(&entry.category);
            }
        }
        categories
    }

    fn query(&self) -> &str {
        match self.level {
            Level::Categories => &self.category_query,
            Level::Widgets => &self.widget_query,
        }
    }

    fn widgets(&self) -> Vec<&'static Entry> {
        let is_listed = |entry: &&&Entry| {
            self.level == Level::Categories
                || self.category == ALL
                || entry.category == self.category
        };
        let entries: Vec<_> = self.entries.iter().filter(is_listed).copied().collect();
        catalog::search(&entries, self.query())
    }

    fn select_one_that_is_listed(&mut self) {
        let widgets = self.widgets();
        let is_selected = |entry: &&Entry| self.selected == Some(&entry.kind);
        if !widgets.iter().any(is_selected) {
            self.selected = widgets.first().map(|entry| entry.kind.as_str());
        }
    }

    pub fn press(&mut self, code: KeyCode) -> Outcome {
        let lists_widgets = self.lists_widgets();
        let query = match self.level {
            Level::Categories => &mut self.category_query,
            Level::Widgets => &mut self.widget_query,
        };
        match code {
            KeyCode::Esc if !query.is_empty() => query.clear(),
            KeyCode::Esc if self.level == Level::Widgets => self.level = Level::Categories,
            KeyCode::Esc => return Outcome::Cancelled,
            KeyCode::Enter if lists_widgets => {
                return self.selected.map_or(Outcome::Open, Outcome::Picked);
            }
            KeyCode::Enter => self.level = Level::Widgets,
            KeyCode::Up | KeyCode::Down if lists_widgets => {
                let kinds: Vec<_> = self.widgets().iter().map(|entry| &*entry.kind).collect();
                if let Some(selected) = self.selected {
                    self.selected = Some(menu::next(&kinds, selected, code));
                }
            }
            KeyCode::Up | KeyCode::Down => {
                self.category = menu::next(&self.categories(), self.category, code);
            }
            KeyCode::Backspace | KeyCode::Delete => {
                query.pop();
                self.selected = None;
            }
            KeyCode::Char(c) => {
                query.push(c);
                self.selected = None;
            }
            _ => {}
        }
        self.select_one_that_is_listed();
        Outcome::Open
    }

    pub fn title(&self) -> &'static str {
        match self.purpose {
            Purpose::Change => "[CHANGE WIDGET TYPE]",
            Purpose::Add => "[ADD WIDGET]",
            Purpose::Insert => "[INSERT WIDGET]",
        }
    }

    /// What is below the title, for a screen of that size.
    pub fn view(&self, columns: usize, rows: usize) -> Vec<AnyElement<'static>> {
        let help = match self.level {
            Level::Widgets => "↑↓ select widget, type to search widgets, Enter apply, ESC back",
            _ if self.lists_widgets() => "↑↓ select widget match, Enter apply, ESC clear/cancel",
            _ => "↑↓ select category, type to search all widgets, Enter continue, ESC cancel",
        };
        let search = match self.level {
            Level::Categories => "Search: ".to_owned(),
            Level::Widgets => format!("Category: {} | Search: ", self.category),
        };
        let query = match self.query() {
            "" => "(none)",
            query => query,
        };
        let mut view = vec![
            faint(help),
            element!(MixedText(contents: vec![
                MixedTextContent::new(search).weight(Weight::Light),
                MixedTextContent::new(query).color(Color::Cyan),
            ]))
            .into(),
            faint(" "),
        ];

        let (list, highlighted, descriptions) = if self.lists_widgets() {
            let widgets = self.widgets();
            let names = widgets.iter().enumerate().map(|(index, entry)| {
                let is_selected = self.selected == Some(&entry.kind);
                let parts = catalog::marked(&entry.name, self.query()).into_iter();
                let name = parts.map(|(text, matches)| {
                    let text = MixedTextContent::new(text);
                    match (is_selected, matches) {
                        (true, _) => text,
                        (_, true) => text.color(Color::Yellow).weight(Weight::Bold),
                        _ => text,
                    }
                });
                let number = MixedTextContent::new(format!("{}. ", index + 1));
                [number].into_iter().chain(name).collect::<Vec<_>>()
            });
            let highlighted = |entry: &&Entry| self.selected == Some(&entry.kind);
            (
                names.collect(),
                widgets.iter().position(highlighted),
                widgets
                    .iter()
                    .map(|entry| entry.description.as_str())
                    .collect(),
            )
        } else {
            let categories = self.categories();
            let names = categories.iter().enumerate();
            let names = names.map(|(index, category)| {
                vec![MixedTextContent::new(format!("{}. {category}", index + 1))]
            });
            let descriptions = categories.iter().map(|category| match *category {
                ALL => "Search across all widget categories.",
                _ => "",
            });
            (
                names.collect::<Vec<_>>(),
                categories
                    .iter()
                    .position(|category| *category == self.category),
                descriptions.collect::<Vec<_>>(),
            )
        };
        let Some(highlighted) = highlighted else {
            view.push(faint(match self.level {
                Level::Categories => "No widgets match the search.",
                Level::Widgets => "No widgets match the current category/search.",
            }));
            return view;
        };

        // Leaves room for the longest description, so that the list keeps its
        // size while the highlight moves
        let described_columns = columns.saturating_sub(INDENT.into());
        let described_rows = descriptions.iter().map(|description| {
            let (_, rows) = element!(Text(content: *description)).measure(Some(described_columns));
            rows
        });
        let described_rows = described_rows.max().unwrap_or(1);
        let max_visible = rows
            .saturating_sub(OTHER_ROWS + described_rows)
            .max(MIN_VISIBLE);
        let visible = window(list.len(), highlighted, max_visible);
        let is_cut = visible.len() < list.len();
        let hidden = |arrow, count| match count {
            _ if !is_cut => None,
            0 => Some(faint(" ")),
            count => Some(faint(&format!("   {arrow} {count} more"))),
        };
        let below = list.len() - visible.end;
        view.extend(hidden('↑', visible.start));
        for (index, contents) in list.into_iter().enumerate() {
            if visible.contains(&index) {
                view.push(menu::line(
                    index == highlighted,
                    menu::CHOICE,
                    contents,
                    vec![],
                ));
            }
        }
        view.extend(hidden('↓', below));
        if !descriptions[highlighted].is_empty() {
            view.push(menu::description(descriptions[highlighted]));
        }
        view
    }
}

/// The part of a list to show, with the highlighted entry in the middle where
/// the list goes on at both ends.
fn window(count: usize, highlighted: usize, max_visible: usize) -> std::ops::Range<usize> {
    let visible = count.min(max_visible);
    let start = highlighted
        .saturating_sub(max_visible / 2)
        .min(count - visible);
    start..start + visible
}

fn faint(text: &str) -> AnyElement<'static> {
    element!(Text(content: text, weight: Weight::Light)).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ENTER: KeyCode = KeyCode::Enter;
    const ESC: KeyCode = KeyCode::Esc;
    const DOWN: KeyCode = KeyCode::Down;
    const UP: KeyCode = KeyCode::Up;

    fn picker(purpose: Purpose, current: &str) -> Picker {
        Picker::new(purpose, Some(current), &json!({}))
    }

    fn type_in(picker: &mut Picker, text: &str) {
        for c in text.chars() {
            assert_eq!(picker.press(KeyCode::Char(c)), Outcome::Open);
        }
    }

    fn screen(picker: &Picker, rows: usize) -> String {
        element!(View(flex_direction: FlexDirection::Column) {
            #(picker.view(80, rows))
        })
        .to_string()
    }

    #[test]
    fn picks_from_a_category() {
        let mut picker = picker(Purpose::Add, "version");
        assert_eq!(picker.highlighted(), None);
        assert!(screen(&picker, 30).contains("▶  1. All\n   2. Core\n   3. Git\n"));
        picker.press(DOWN);
        picker.press(DOWN);
        picker.press(ENTER);
        assert_eq!(picker.highlighted(), Some("git-ahead-behind"));
        let list = "Category: Git | Search: (none)\n\n▶  1. Git Ahead/Behind\n   2. Git Branch\n";
        assert!(screen(&picker, 40).contains(list));
        picker.press(DOWN);
        let kind = picker.highlighted().unwrap();
        assert_eq!(picker.press(ENTER), Outcome::Picked(kind));
    }

    #[test]
    fn searches_all_widgets_from_the_categories() {
        let mut picker = picker(Purpose::Insert, "version");
        type_in(&mut picker, "gb");
        assert_eq!(picker.highlighted(), Some("git-branch"));
        picker.press(DOWN);
        assert_ne!(picker.highlighted(), Some("git-branch"));
        picker.press(UP);
        assert_eq!(picker.press(ENTER), Outcome::Picked("git-branch"));
        // The first one clears the search
        assert_eq!(picker.press(ESC), Outcome::Open);
        assert_eq!(picker.highlighted(), None);
        assert_eq!(picker.press(ESC), Outcome::Cancelled);
    }

    #[test]
    fn searches_a_category() {
        let mut picker = picker(Purpose::Add, "version");
        picker.press(UP);
        assert_eq!(picker.category, "Layout");
        picker.press(ENTER);
        type_in(&mut picker, "model");
        assert_eq!(picker.highlighted(), None);
        assert_eq!(picker.press(ENTER), Outcome::Open);
        assert!(screen(&picker, 30).ends_with("No widgets match the current category/search.\n"));
        picker.press(KeyCode::Backspace);
        assert_eq!(picker.widget_query, "mode");
        picker.press(ESC);
        assert_eq!(picker.level, Level::Widgets);
        picker.press(ESC);
        assert_eq!(
            (picker.level, picker.category),
            (Level::Categories, "Layout")
        );
    }

    #[test]
    fn starts_from_the_widget_to_change() {
        let mut change = picker(Purpose::Change, "version");
        change.press(ENTER);
        assert_eq!(change.highlighted(), Some("version"));
        let mut add = picker(Purpose::Add, "version");
        add.press(ENTER);
        assert_eq!(add.highlighted(), Some(&*add.widgets()[0].kind));
        let mut unknown = picker(Purpose::Change, "from-the-future");
        unknown.press(ENTER);
        assert_eq!(unknown.highlighted(), add.highlighted());
    }

    #[test]
    fn offers_separators_only_where_they_show() {
        let has_separator = |settings| {
            let picker = Picker::new(Purpose::Add, None, &settings);
            picker.entries.iter().any(|entry| entry.kind == "separator")
        };
        assert!(has_separator(json!({"defaultSeparator": ""})));
        assert!(!has_separator(json!({"defaultSeparator": "|"})));
        assert!(!has_separator(json!({"powerline": {"enabled": true}})));
    }

    #[test]
    fn shows_the_entries_around_the_highlighted_one() {
        assert_eq!(window(5, 4, 5), 0..5);
        assert_eq!(window(20, 0, 5), 0..5);
        assert_eq!(window(20, 10, 5), 8..13);
        assert_eq!(window(20, 19, 5), 15..20);

        let mut picker = picker(Purpose::Add, "version");
        picker.press(ENTER);
        for _ in 0..50 {
            picker.press(DOWN);
        }
        for rows in [12, 24] {
            let screen = screen(&picker, rows);
            assert!(
                screen.contains(" more\n") && screen.contains("▶  51. "),
                "{screen}"
            );
            // The title is not in it
            assert!(screen.lines().count() < rows, "{screen}");
        }
    }
}
