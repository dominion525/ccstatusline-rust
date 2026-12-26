//! Chooses the time zone or the locale of a reset time, with a search.

use ccstatusline_rust::time_zone;
use iocraft::prelude::*;
use serde::Deserialize;
use serde_json::Value;

use crate::fuzzy::{self, Record};
use crate::item_editor::{ItemEditor, Outcome};
use crate::menu;
use crate::metadata;

const MAX_VISIBLE: usize = 10;

pub struct ChoiceList {
    title: &'static str,
    /// In the metadata of the item. It has nothing for the first choice.
    key: &'static str,
    current: String,
    choices: Vec<Choice>,
    query: String,
    /// Among those that match the search.
    selected: usize,
}

#[derive(Deserialize)]
struct Choice {
    value: String,
    /// The value, if empty.
    #[serde(default)]
    name: String,
    description: String,
    /// Further words that find it.
    keywords: String,
}

impl Choice {
    fn new(value: &str, name: &str, description: &str, keywords: &str) -> Self {
        Choice {
            value: value.into(),
            name: name.into(),
            description: description.into(),
            keywords: keywords.into(),
        }
    }

    fn name(&self) -> &str {
        match self.name.as_str() {
            "" => &self.value,
            name => name,
        }
    }
}

impl ChoiceList {
    pub fn time_zones(item: &Value) -> Self {
        let (_, system) = time_zone::system();
        let choices = time_zones(system.as_deref(), metadata::get(item, "timezone"));
        Self::new("Timezone", "timezone", choices, item)
    }

    pub fn locales(item: &Value) -> Self {
        Self::new("Locale", "locale", locales(), item)
    }

    fn new(title: &'static str, key: &'static str, choices: Vec<Choice>, item: &Value) -> Self {
        let current = metadata::get(item, key).filter(|value| !value.is_empty());
        let current = current.unwrap_or(&choices[0].value).to_owned();
        let is_current = |choice: &Choice| choice.value.eq_ignore_ascii_case(&current);
        ChoiceList {
            title,
            key,
            selected: choices.iter().position(is_current).unwrap_or(0),
            current,
            choices,
            query: String::new(),
        }
    }

    fn found(&self) -> Vec<&Choice> {
        fuzzy::search(&self.choices, &self.query, |choice| Record {
            name: choice.name(),
            kind: &choice.value,
            description: &choice.description,
            everything: [
                choice.name(),
                &choice.description,
                &choice.value,
                &choice.keywords,
            ]
            .join(" "),
        })
    }
}

/// UTC, the system's, one that is set though it isn't among the others, and those.
fn time_zones(system: Option<&str>, current: Option<&str>) -> Vec<Choice> {
    let names: Vec<String> =
        serde_json::from_str(include_str!("time-zones.json")).expect("a list of names");
    let zone = |name: &str, description| {
        Choice::new(name, "", description, &name.replace(['/', '_', '-'], " "))
    };
    let system_name = system.map_or("Local".into(), |name| format!("Local ({name})"));
    let system_keywords = format!("local system machine browser {}", system.unwrap_or(""));
    let mut choices = vec![
        Choice::new(
            "UTC",
            "",
            "Default UTC reset timestamp",
            "utc default coordinated universal time z",
        ),
        Choice::new(
            "local",
            &system_name,
            "Use this system timezone",
            &system_keywords,
        ),
    ];
    let is_other = |current: &&str| {
        let known = names.iter().map(String::as_str).chain(["UTC", "local"]);
        known.into_iter().all(|name| name != *current) && time_zone::exists(current)
    };
    let other = current.filter(is_other);
    choices.extend(other.map(|name| zone(name, "Configured timezone")));
    choices.extend(names.iter().map(|name| zone(name, "IANA timezone")));
    choices
}

fn locales() -> Vec<Choice> {
    serde_json::from_str(include_str!("locales.json")).expect("a list of locales")
}

impl ItemEditor for ChoiceList {
    fn press(&mut self, code: KeyCode) -> Outcome {
        match code {
            KeyCode::Enter if !self.found().is_empty() => return Outcome::Done,
            KeyCode::Esc => return Outcome::Cancelled,
            KeyCode::Up | KeyCode::Down => {
                let indexes: Vec<_> = (0..self.found().len()).collect();
                self.selected = menu::next(&indexes, self.selected, code);
            }
            KeyCode::Backspace | KeyCode::Delete => {
                self.query.pop();
                self.selected = 0;
            }
            KeyCode::Char(c) => {
                self.query.push(c);
                self.selected = 0;
            }
            _ => {}
        }
        Outcome::Open
    }

    fn apply(&self, item: &mut Value) {
        match self.found().get(self.selected) {
            Some(choice) if choice.value != self.choices[0].value => {
                metadata::set(item, self.key, &choice.value);
            }
            _ => metadata::remove(item, &[self.key]),
        }
    }

    fn view(&self) -> AnyElement<'static> {
        let found = self.found();
        let visible = menu::window(found.len(), self.selected, MAX_VISIBLE);
        let query = match self.query.as_str() {
            "" => "(none)",
            query => query,
        };
        let lines = visible.clone().map(|index| {
            let is_selected = index == self.selected;
            let description = format!(" - {}", found[index].description);
            menu::line(
                is_selected,
                menu::CHOICE,
                menu::marked(found[index].name(), &self.query, is_selected).collect(),
                vec![MixedTextContent::new(description).weight(Weight::Light)],
            )
        });
        let note = match found.len() {
            0 => format!("No {}s match the search.", self.title.to_lowercase()),
            count if count > visible.len() => {
                format!("Showing {}-{} of {count}", visible.start + 1, visible.end)
            }
            _ => String::new(),
        };
        element! {
            View(flex_direction: FlexDirection::Column) {
                MixedText(contents: vec![
                    MixedTextContent::new(self.title).weight(Weight::Bold),
                    MixedTextContent::new(format!(" Current: {}", self.current)).weight(Weight::Light),
                ])
                MixedText(contents: vec![
                    MixedTextContent::new("Search: ").weight(Weight::Light),
                    MixedTextContent::new(query).color(Color::Cyan),
                ])
                Text(
                    content: "Type to search, Up/Down select, Enter save, ESC cancel",
                    weight: Weight::Light,
                )
                View(margin_top: 1, flex_direction: FlexDirection::Column) {
                    #(lines)
                }
                Text(content: note, weight: Weight::Light)
            }
        }
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[derive(Deserialize)]
    struct Search {
        kind: String,
        query: String,
        count: usize,
        /// The first ones.
        found: Vec<String>,
        marked: Vec<String>,
    }

    fn type_in(list: &mut ChoiceList, text: &str) {
        for c in text.chars() {
            assert_eq!(list.press(KeyCode::Char(c)), Outcome::Open);
        }
    }

    #[test]
    fn finds_what_the_original_does() {
        let searches = include_str!("../../../tests/fixtures/choice_searches.json");
        let searches: Vec<Search> = serde_json::from_str(searches).unwrap();
        assert!(searches.len() > 30);
        for search in searches {
            let choices = match search.kind.as_str() {
                "timezone" => time_zones(Some("UTC"), None),
                _ => locales(),
            };
            let mut list = ChoiceList::new("", "", choices, &json!({}));
            type_in(&mut list, &search.query);
            let found = list.found();
            let query = &search.query;
            assert_eq!(found.len(), search.count, "{query:?}");
            let values = found.iter().take(search.found.len());
            let values: Vec<_> = values.map(|choice| &choice.value).collect();
            assert_eq!(values, search.found.iter().collect::<Vec<_>>(), "{query:?}");
            for (choice, marked) in found.iter().zip(search.marked) {
                let parts = fuzzy::marked(choice.name(), query).into_iter();
                let parts = parts.map(|(text, matches)| match matches {
                    true => format!("[{text}]"),
                    false => text.to_owned(),
                });
                assert_eq!(parts.collect::<String>(), marked, "{query:?}");
            }
        }
    }

    #[test]
    fn sets_a_time_zone() {
        let mut item = json!({"type": "reset-timer"});
        let mut list = ChoiceList::time_zones(&item);
        type_in(&mut list, "asia/tokyo");
        assert_eq!(list.press(KeyCode::Enter), Outcome::Done);
        list.apply(&mut item);
        assert_eq!(item["metadata"], json!({"timezone": "Asia/Tokyo"}));

        let mut list = ChoiceList::time_zones(&item);
        let view = list.view().to_string();
        assert!(view.contains("Timezone Current: Asia/Tokyo\n"), "{view}");
        assert!(
            view.contains("▶  Asia/Tokyo - IANA timezone\n") && view.contains(" of 446\n"),
            "{view}"
        );
        type_in(&mut list, "utcx");
        assert_eq!(list.press(KeyCode::Enter), Outcome::Open);
        assert!(
            list.view()
                .to_string()
                .contains("No timezones match the search.")
        );
        list.press(KeyCode::Backspace);
        assert_eq!(list.press(KeyCode::Enter), Outcome::Done);
        list.apply(&mut item);
        assert_eq!(item, json!({"type": "reset-timer"}));
    }

    #[test]
    fn offers_a_time_zone_that_is_only_set() {
        let choices = |current| time_zones(None, Some(current));
        assert_eq!(choices("US/Eastern")[2].description, "Configured timezone");
        for current in ["UTC", "local", "Asia/Tokyo", "No/Such"] {
            assert_eq!(choices(current).len(), 446, "{current}");
        }
        assert_eq!(choices("UTC")[1].name(), "Local");
    }

    #[test]
    fn sets_a_locale() {
        let mut item = json!({"metadata": {"locale": "JA-jp"}});
        let mut list = ChoiceList::locales(&item);
        assert_eq!(list.found()[list.selected].value, "ja-JP");
        list.press(KeyCode::Down);
        list.apply(&mut item);
        assert_eq!(item["metadata"]["locale"], "ko-KR");
        type_in(&mut list, "default");
        list.apply(&mut item);
        assert_eq!(item, json!({}));
        assert_eq!(list.press(KeyCode::Esc), Outcome::Cancelled);
    }
}
