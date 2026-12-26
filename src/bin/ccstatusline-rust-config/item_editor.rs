//! The editors that a key of a widget opens.

use ccstatusline_rust::js;
use iocraft::prelude::*;
use serde_json::Value;

use crate::choice_list::ChoiceList;
use crate::glyph_list::GlyphList;
use crate::hide_list::HideList;
use crate::level_colors::LevelColors;
use crate::metadata;
use crate::text_field::TextField;

/// Edits a part of an item. What it changes is only in the item once `apply` is
/// called.
pub trait ItemEditor: Send + Sync {
    fn press(&mut self, code: KeyCode) -> Outcome;

    fn apply(&self, item: &mut Value);

    fn view(&self) -> AnyElement<'static>;

    /// Whether text can be pasted. Its characters are pressed one by one.
    fn takes_text(&self) -> bool {
        true
    }

    /// Whether the preview shows the item as it would be.
    fn is_previewed(&self) -> bool {
        false
    }
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Open,
    Cancelled,
    /// To apply.
    Done,
}

/// The part of an item that an editor is for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    /// The states in which it is hidden.
    Hidden,
    Text(TextPart),
    Number(NumberPart),
    /// A single character that it consists of.
    Symbol,
    /// The symbols that it shows with its value.
    Glyphs,
    TimeZone,
    Locale,
    LevelColors,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextPart {
    Custom,
    Command,
    Url,
    Link,
    Label,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NumberPart {
    MaxWidth,
    Timeout,
    /// Of the directory.
    Segments,
    /// In seconds, for the speed.
    Window,
    /// Of the listed skills.
    Limit,
}

pub fn open(part: Part, item: &Value, settings: &Value) -> Box<dyn ItemEditor> {
    match part {
        Part::Hidden => Box::new(HideList::new(item)),
        Part::Text(text) => Box::new(TextField::text(text, item)),
        Part::Number(number) => Box::new(TextField::number(number, item)),
        Part::Symbol => Box::new(GlyphList::custom_symbol(item)),
        Part::Glyphs => Box::new(GlyphList::new(item)),
        Part::TimeZone => Box::new(ChoiceList::time_zones(item)),
        Part::Locale => Box::new(ChoiceList::locales(item)),
        Part::LevelColors => Box::new(LevelColors::new(item, settings)),
    }
}

/// The highest window that the speed is measured in.
const MAX_WINDOW: i64 = 3600;

/// In seconds. 0 is the whole session.
pub fn window(item: &Value) -> i64 {
    let window = metadata::get(item, "windowSeconds").and_then(js::parse_int);
    window.unwrap_or(0).clamp(0, MAX_WINDOW)
}

pub fn set_window(item: &mut Value, seconds: i64) {
    let seconds = seconds.clamp(0, MAX_WINDOW);
    metadata::set(item, "windowSeconds", &seconds.to_string());
}

/// How many skills are listed. 0 is all.
pub fn list_limit(item: &Value) -> i64 {
    let limit = metadata::get(item, "listLimit").and_then(js::parse_int);
    limit.unwrap_or(0).max(0)
}

/// Sets a value of the item itself, or takes it away.
pub fn set_own(item: &mut Value, key: &str, value: Option<Value>) {
    match (value, item.as_object_mut()) {
        (Some(value), _) => item[key] = value,
        (None, Some(item)) => {
            item.shift_remove(key);
        }
        (None, None) => {}
    }
}
