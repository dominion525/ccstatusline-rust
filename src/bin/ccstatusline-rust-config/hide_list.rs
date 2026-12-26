//! Chooses the states in which a widget is hidden.

use iocraft::prelude::*;
use serde_json::Value;

use crate::catalog::{self, Hideable};
use crate::item_editor::{ItemEditor, Outcome};
use crate::menu;
use crate::metadata;
use crate::widget_options;

pub struct HideList {
    states: &'static [Hideable],
    /// Whether the widget is hidden in each of them.
    hidden: Vec<bool>,
    selected: usize,
    is_merged: bool,
}

impl HideList {
    pub fn new(item: &Value) -> Self {
        let entry = item["type"].as_str().and_then(catalog::get);
        let states = entry.map_or(&[][..], |entry| &entry.hideable);
        let hidden = widget_options::hidden_states(item);
        HideList {
            states,
            hidden: (states.iter())
                .map(|state| hidden.contains(&state.key.as_str()))
                .collect(),
            selected: 0,
            is_merged: !matches!(item["merge"], Value::Null | Value::Bool(false)),
        }
    }

    pub fn toggle(&mut self, index: usize) {
        if let Some(is_hidden) = self.hidden.get_mut(index) {
            *is_hidden = !*is_hidden;
        }
    }
}

impl ItemEditor for HideList {
    fn press(&mut self, code: KeyCode) -> Outcome {
        match code {
            KeyCode::Enter => return Outcome::Done,
            KeyCode::Esc => return Outcome::Cancelled,
            KeyCode::Char(' ') => self.toggle(self.selected),
            _ => {
                let indexes: Vec<_> = (0..self.states.len()).collect();
                self.selected = menu::next(&indexes, self.selected, code);
            }
        }
        Outcome::Open
    }

    fn takes_text(&self) -> bool {
        false
    }

    /// The item says nothing where the widget's defaults are chosen.
    fn apply(&self, item: &mut Value) {
        metadata::remove(item, &["hide"]);
        let states = || self.states.iter().zip(&self.hidden);
        if states().any(|(state, is_hidden)| state.default_enabled != *is_hidden) {
            let hidden = states().filter(|(_, is_hidden)| **is_hidden);
            let keys: Vec<_> = hidden.map(|(state, _)| state.key.as_str()).collect();
            metadata::set(item, "hide", &keys.join(","));
        }
    }

    fn view(&self) -> AnyElement<'static> {
        let lines = self.states.iter().zip(&self.hidden).enumerate();
        let lines = lines.map(|(index, (state, is_hidden))| {
            let mark = if *is_hidden { 'x' } else { ' ' };
            let has_no_effect = state.key == "merge-target-hidden" && !self.is_merged;
            let note = if has_no_effect {
                " (requires merge)"
            } else {
                ""
            };
            menu::line(
                index == self.selected,
                menu::CHOICE,
                vec![MixedTextContent::new(format!("[{mark}] {}", state.label))],
                vec![MixedTextContent::new(note).weight(Weight::Light)],
            )
        });
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: "Hide", weight: Weight::Bold)
                Text(
                    content: "↑↓ select, Space toggle, Enter save, ESC cancel",
                    weight: Weight::Light,
                )
                View(margin_top: 1, flex_direction: FlexDirection::Column) {
                    #(lines)
                }
            }
        }
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SPACE: KeyCode = KeyCode::Char(' ');

    #[test]
    fn chooses_from_the_states() {
        let mut item = json!({"type": "git-ahead-behind"});
        let mut list = HideList::new(&item);
        assert_eq!(list.hidden, [false, false, true]);
        assert_eq!(list.press(SPACE), Outcome::Open);
        assert_eq!(list.press(KeyCode::Up), Outcome::Open);
        let view = list.view().to_string();
        assert!(view.contains("\n   [x] when not in a git repo\n"), "{view}");
        assert!(view.contains("\n▶  [x] when not diverged"), "{view}");
        list.press(SPACE);
        assert_eq!(list.press(KeyCode::Enter), Outcome::Done);
        list.apply(&mut item);
        assert_eq!(item["metadata"], json!({"hide": "no-git"}));
        assert_eq!(list.press(KeyCode::Esc), Outcome::Cancelled);
    }

    #[test]
    fn says_what_a_state_requires() {
        let note = "when merge target is hidden (requires merge)";
        let mut item = json!({"type": "custom-text"});
        assert!(HideList::new(&item).view().to_string().contains(note));
        item["merge"] = true.into();
        assert!(!HideList::new(&item).view().to_string().contains(note));
    }
}
