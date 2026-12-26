//! Edits the symbols that a widget shows.

use ccstatusline_rust::width::{self, split_grapheme};
use iocraft::prelude::*;
use serde_json::Value;

use crate::catalog::{self, Glyph};
use crate::item_editor::{ItemEditor, Outcome, set_own};
use crate::menu;
use crate::metadata;

pub struct GlyphList {
    rows: Vec<Row>,
    selected: usize,
    /// It is the widget's own symbol, which has no default.
    is_custom_symbol: bool,
}

struct Row {
    /// `character`, or a key of the metadata.
    id: &'static str,
    label: &'static str,
    default: &'static str,
    /// Empty for none.
    value: String,
}

impl GlyphList {
    pub fn new(item: &Value) -> Self {
        let entry = item["type"].as_str().and_then(catalog::get);
        let glyphs = entry.map_or(&[][..], |entry| &entry.glyphs);
        let row = |Glyph { id, label, default }: &'static Glyph| {
            let value = match id.as_str() {
                "character" => item["character"].as_str(),
                id => metadata::get(item, id),
            };
            Row {
                id,
                label,
                default,
                value: value.unwrap_or(default).to_owned(),
            }
        };
        GlyphList {
            rows: glyphs.iter().map(row).collect(),
            selected: 0,
            is_custom_symbol: false,
        }
    }

    pub fn custom_symbol(item: &Value) -> Self {
        let symbol = item["customSymbol"].as_str().unwrap_or_default();
        GlyphList {
            rows: vec![Row {
                id: "customSymbol",
                label: "Symbol",
                default: "",
                value: symbol.to_owned(),
            }],
            selected: 0,
            is_custom_symbol: true,
        }
    }
}

impl ItemEditor for GlyphList {
    fn press(&mut self, code: KeyCode) -> Outcome {
        match code {
            KeyCode::Enter => return Outcome::Done,
            KeyCode::Esc => return Outcome::Cancelled,
            KeyCode::Up | KeyCode::Down => {
                let indexes: Vec<_> = (0..self.rows.len()).collect();
                self.selected = menu::next(&indexes, self.selected, code);
            }
            KeyCode::BackTab => {
                let are_blank = self.rows.iter().all(|row| row.value.is_empty());
                for row in &mut self.rows {
                    row.value = if are_blank { row.default } else { "" }.to_owned();
                }
            }
            _ => {
                let Some(row) = self.rows.get_mut(self.selected) else {
                    return Outcome::Open;
                };
                match code {
                    KeyCode::Tab => row.value = row.default.to_owned(),
                    KeyCode::Backspace | KeyCode::Delete => row.value.clear(),
                    KeyCode::Char(c) => {
                        // An emoji can come as several characters
                        row.value.push(c);
                        if !split_grapheme(&row.value).1.is_empty() {
                            row.value = c.into();
                        }
                    }
                    _ => {}
                }
            }
        }
        Outcome::Open
    }

    fn apply(&self, item: &mut Value) {
        for Row {
            id, default, value, ..
        } in &self.rows
        {
            let value = Some(value.as_str());
            match (*id, value.filter(|value| value != default)) {
                ("customSymbol", _) => set_own(item, id, value.map(Value::from)),
                ("character", value) => set_own(item, id, value.map(Value::from)),
                (_, None) => metadata::remove(item, &[id]),
                (_, Some(value)) => metadata::set(item, id, value),
            }
        }
    }

    fn view(&self) -> AnyElement<'static> {
        let (title, help) = match self.rows.len() {
            _ if self.is_custom_symbol => (
                "Custom symbol",
                "Type any character or emoji, Backspace clear, Enter save, ESC cancel",
            ),
            2.. => (
                "Glyphs",
                "↑↓ row, type to set, Tab default, Backspace none, Shift+Tab toggle all \
                 none/default, Enter save, ESC cancel",
            ),
            _ => (
                "Glyphs",
                "Type any character or emoji, Tab default, Backspace none, Enter save, ESC cancel",
            ),
        };
        let labels = self.rows.iter().map(|row| row.label.len());
        let label_columns = labels.max().unwrap_or(0);
        let lines = self.rows.iter().enumerate().map(|(index, row)| {
            let value = match row.value.as_str() {
                "" => MixedTextContent::new("(none)").weight(Weight::Light),
                // A Nerd Font can draw a symbol wider than it counts
                value => {
                    let missing = 2_usize.saturating_sub(width::of(value));
                    MixedTextContent::new(format!("{value}{}", " ".repeat(missing)))
                }
            };
            let mut rest = vec![value.invert()];
            if !self.is_custom_symbol {
                let default = format!(" (default: {})", row.default);
                rest.push(MixedTextContent::new(default).weight(Weight::Light));
            }
            let label = format!("{:>label_columns$}: ", row.label);
            menu::line(
                index == self.selected,
                menu::CHOICE,
                vec![MixedTextContent::new(label)],
                rest,
            )
        });
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: title, weight: Weight::Bold)
                Text(content: help, weight: Weight::Light)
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

    /// The item after the keys.
    fn pressed(mut list: GlyphList, codes: &[KeyCode], item: &Value) -> Value {
        for code in codes {
            assert_eq!(list.press(*code), Outcome::Open);
        }
        assert_eq!(list.press(KeyCode::Enter), Outcome::Done);
        let mut item = item.clone();
        list.apply(&mut item);
        item
    }

    #[test]
    fn sets_the_glyph_of_a_widget() {
        use KeyCode::*;
        let branch = json!({"type": "git-branch"});
        let set = |codes: &[KeyCode], item: &Value| pressed(GlyphList::new(item), codes, item);
        let with = |glyph| json!({"type": "git-branch", "character": glyph});
        assert_eq!(set(&[], &branch), branch);
        assert_eq!(set(&[Char('a'), Char('b')], &branch), with("b"));
        assert_eq!(set(&[Backspace], &branch), with(""));
        assert_eq!(set(&[Tab], &with("b")), branch);
        assert_eq!(set(&[Char('⎇')], &with("b")), branch);
        let emoji: Vec<_> = "👩‍💻".chars().map(Char).collect();
        assert_eq!(set(&emoji, &branch), with("👩‍💻"));
        assert_eq!(set(&[Char('❄'), Char('\u{fe0f}')], &branch), with("❄️"));
        let view = GlyphList::new(&branch).view().to_string();
        assert!(view.contains("▶  Glyph: ⎇  (default: ⎇)\n"), "{view}");
    }

    #[test]
    fn sets_several_glyphs() {
        use KeyCode::*;
        let item = json!({"type": "git-ahead-behind", "metadata": {"symbolBehind": "v"}});
        let set = |codes: &[KeyCode]| {
            let item = pressed(GlyphList::new(&item), codes, &item);
            item["metadata"].clone()
        };
        assert_eq!(set(&[]), json!({"symbolBehind": "v"}));
        assert_eq!(set(&[Up, Tab]), Value::Null);
        assert_eq!(set(&[Char('^'), Down, Tab]), json!({"symbolAhead": "^"}));
        assert_eq!(
            set(&[BackTab]),
            json!({"symbolAhead": "", "symbolBehind": ""})
        );
        assert_eq!(set(&[BackTab, BackTab]), Value::Null);
        let view = GlyphList::new(&item).view().to_string();
        let rows = "▶   Ahead: ↑  (default: ↑)\n   Behind: v  (default: ↓)\n";
        assert!(view.contains(rows), "{view}");
    }

    #[test]
    fn sets_a_custom_symbol() {
        use KeyCode::*;
        let item = json!({"type": "custom-symbol"});
        let set = |codes: &[KeyCode]| {
            let item = pressed(GlyphList::custom_symbol(&item), codes, &item);
            item["customSymbol"].clone()
        };
        assert_eq!(set(&[Char('★')]), "★");
        assert_eq!(set(&[Char('★'), Delete]), "");
        assert_eq!(
            GlyphList::custom_symbol(&item).press(Esc),
            Outcome::Cancelled
        );
    }
}
