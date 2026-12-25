//! The screen for how the status line uses the terminal.

use ccstatusline_rust::widgets;
use iocraft::prelude::*;
use serde_json::Value;

use crate::dialog;
use crate::menu::{self, Entry, Row};

const BASIC: u64 = 1;
const PALETTE: u64 = 2;
const TRUECOLOR: u64 = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choice {
    ColorLevel,
    Back,
}

pub struct TerminalOptions {
    selected: Choice,
    /// While it asks whether the next color level may reset colors: the
    /// highlighted answer.
    is_yes: Option<bool>,
}

impl Default for TerminalOptions {
    fn default() -> Self {
        TerminalOptions {
            selected: Choice::ColorLevel,
            is_yes: None,
        }
    }
}

impl TerminalOptions {
    /// Whether the screen stays open.
    pub fn press(&mut self, code: KeyCode, settings: &mut Value) -> bool {
        if let Some(is_yes) = &mut self.is_yes {
            match code {
                KeyCode::Enter => {
                    if *is_yes {
                        advance_color_level(settings);
                    }
                    self.is_yes = None;
                }
                KeyCode::Esc => self.is_yes = None,
                _ => *is_yes = menu::moved(&dialog::yes_or_no(), *is_yes, code),
            }
            return true;
        }
        match (code, self.selected) {
            (KeyCode::Esc, _) | (KeyCode::Enter, Choice::Back) => return false,
            (KeyCode::Enter, Choice::ColorLevel) => {
                let is_custom_level = [PALETTE, TRUECOLOR].contains(&color_level(settings));
                if is_custom_level && has_custom_colors(settings) {
                    self.is_yes = Some(true);
                } else {
                    advance_color_level(settings);
                }
            }
            _ => self.selected = menu::moved(&rows(settings), self.selected, code),
        }
        true
    }

    pub fn view(&self, settings: &Value) -> AnyElement<'static> {
        let content: Vec<AnyElement> = match self.is_yes {
            Some(is_yes) => vec![
                element!(View(margin_top: 1) {
                    Text(content: "⚠ Warning: Custom colors detected!", color: Color::Yellow)
                })
                .into(),
                element!(Text(content: "Switching color modes will reset custom ansi256 or hex colors to defaults."))
                    .into(),
                element!(View(margin_top: 1) {
                    #(menu::view(&dialog::yes_or_no(), is_yes, Color::Cyan))
                })
                .into(),
            ],
            None => vec![
                element!(Text(content: "Configure terminal-specific settings for optimal display"))
                    .into(),
                element!(View(margin_top: 1) {
                    #(menu::view(&rows(settings), self.selected, Color::Green))
                })
                .into(),
            ],
        };
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: "Terminal Options", weight: Weight::Bold)
                #(content)
            }
        }
        .into()
    }
}

fn rows(settings: &Value) -> [Row<Choice>; 3] {
    let level = match color_level(settings) {
        0 => "No Color",
        BASIC => "Basic",
        TRUECOLOR => "Truecolor",
        _ => "256 Color (default)",
    };
    [
        Some(
            Entry::new(Choice::ColorLevel, "▓ Color Level")
                .with_detail(format!("({level})"))
                .described(
                    "Color level affects how colors are rendered:\n\
                     • Truecolor: Full 24-bit RGB colors (16.7M colors)\n\
                     • 256 Color: Extended color palette (256 colors)\n\
                     • Basic: Standard 16-color terminal palette\n\
                     • No Color: Disables all color output",
                ),
        ),
        None,
        Some(Entry::new(Choice::Back, "← Back")),
    ]
}

fn color_level(settings: &Value) -> u64 {
    // It can be written as 3.0
    let level = settings["colorLevel"].as_f64();
    level.map_or(PALETTE, |level| level as u64)
}

fn items(settings: &mut Value) -> impl Iterator<Item = &mut Value> {
    let lines = settings["lines"].as_array_mut().into_iter().flatten();
    lines.filter_map(Value::as_array_mut).flatten()
}

/// Whether an item has a color that only some color levels can show.
fn has_custom_colors(settings: &mut Value) -> bool {
    items(settings).any(|item| {
        ["color", "backgroundColor"].iter().any(|name| {
            let color = item[*name].as_str().unwrap_or_default();
            color.starts_with("ansi256:") || color.starts_with("hex:")
        })
    })
}

/// Goes on to the next color level, and resets the colors it can't show.
fn advance_color_level(settings: &mut Value) {
    let level = (color_level(settings) + 1) % 4;
    settings["colorLevel"] = level.into();
    let is_lost = |color: &Value| {
        let color = color.as_str().unwrap_or_default();
        color.starts_with("ansi256:") && level != PALETTE
            || color.starts_with("hex:") && level != TRUECOLOR
    };
    for item in items(settings) {
        let kind = item["type"].as_str().unwrap_or_default();
        let is_separator = ["separator", "flex-separator"].contains(&kind);
        let default = widgets::get(kind).map(|widget| widget.default_color());
        let Some(members) = item.as_object_mut() else {
            continue;
        };
        if members.get("color").is_some_and(is_lost) {
            match default {
                _ if is_separator => {
                    members.shift_remove("color");
                }
                Some(default) => {
                    members.insert("color".into(), default.into());
                }
                None => {}
            }
        }
        if members.get("backgroundColor").is_some_and(is_lost) {
            members.shift_remove("backgroundColor");
        }
    }
}

/// Ported from src/tui/components/__tests__/TerminalOptionsMenu.test.ts and
/// src/utils/__tests__/color-sanitize.test.ts.
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn advanced(level: u64, items: Value) -> Value {
        let mut settings = json!({"colorLevel": level, "lines": [items]});
        advance_color_level(&mut settings);
        settings["lines"][0].take()
    }

    #[test]
    fn cycles_through_the_color_levels() {
        let mut settings = json!({"colorLevel": 0.0, "lines": [[]]});
        let mut screen = TerminalOptions::default();
        for (level, label) in [
            (1, "Basic"),
            (2, "256 Color (default)"),
            (3, "Truecolor"),
            (0, "No Color"),
        ] {
            assert!(screen.press(KeyCode::Enter, &mut settings));
            assert_eq!(settings["colorLevel"], level);
            let view = screen.view(&settings).to_string();
            assert!(view.contains(&format!("▶  ▓ Color Level ({label})\n")));
        }
    }

    #[test]
    fn resets_the_colors_that_the_next_level_cannot_show() {
        let items = json!([
            {"type": "model", "color": "hex:FF00AA", "backgroundColor": "hex:112233"},
            {"type": "context-length", "color": "ansi256:111", "backgroundColor": "ansi256:24"},
            {"type": "separator", "color": "hex:00FF00"},
            {"type": "flex-separator", "color": "ansi256:120"},
            {"type": "separator", "color": "red"},
            {"type": "model", "color": "gradient:FF0000-0000FF"},
            {"type": "from-the-future", "color": "hex:00FF00"},
        ]);
        let mut at_palette = items.clone();
        at_palette[0] = json!({"type": "model", "color": "cyan"});
        at_palette[2] = json!({"type": "separator"});
        assert_eq!(advanced(1, items.clone()), at_palette);

        let mut at_truecolor = items.clone();
        at_truecolor[1] = json!({"type": "context-length", "color": "brightBlack"});
        at_truecolor[3] = json!({"type": "flex-separator"});
        assert_eq!(advanced(2, items.clone()), at_truecolor);

        let mut without_colors = at_truecolor;
        without_colors[0] = at_palette[0].take();
        without_colors[2] = at_palette[2].take();
        assert_eq!(advanced(3, items), without_colors);
    }

    #[test]
    fn asks_before_custom_colors_are_lost() {
        let custom = |level, color| json!({"colorLevel": level, "lines": [[], [{"type": "model", "backgroundColor": color}]]});
        for (level, color, asks) in [
            (0, "hex:112233", false),
            (1, "hex:112233", false),
            (2, "hex:112233", true),
            (3, "ansi256:4", true),
            (3, "gradient:retro", false),
            (3, "red", false),
        ] {
            let mut settings = custom(level, color);
            let mut screen = TerminalOptions::default();
            assert!(screen.press(KeyCode::Enter, &mut settings));
            let is_asking = screen.view(&settings).to_string().contains("Warning");
            assert_eq!(is_asking, asks, "{level} {color}");
            assert_eq!(settings["colorLevel"] == level, asks, "{level} {color}");
        }
    }

    #[test]
    fn keeps_custom_colors_unless_the_answer_is_yes() {
        let original =
            json!({"colorLevel": 2, "lines": [[{"type": "model", "color": "ansi256:4"}]]});
        let press = |keys: &[KeyCode]| {
            let mut settings = original.clone();
            let mut screen = TerminalOptions::default();
            for key in keys {
                assert!(screen.press(*key, &mut settings), "{key:?}");
            }
            assert_eq!(screen.is_yes, None);
            settings
        };
        assert_eq!(press(&[KeyCode::Enter, KeyCode::Esc]), original);
        let no = [KeyCode::Enter, KeyCode::Down, KeyCode::Enter];
        assert_eq!(press(&no), original);
        let yes = press(&[KeyCode::Enter, KeyCode::Enter]);
        assert_eq!(yes["colorLevel"], 3);
        assert_eq!(yes["lines"][0][0]["color"], "cyan");
    }

    #[test]
    fn closes_with_escape_or_back() {
        let mut settings = json!({"colorLevel": 2, "lines": [[]]});
        assert!(!TerminalOptions::default().press(KeyCode::Esc, &mut settings));
        let mut screen = TerminalOptions::default();
        assert!(screen.press(KeyCode::Down, &mut settings));
        assert!(!screen.press(KeyCode::Enter, &mut settings));
        assert_eq!(settings["colorLevel"], 2);
    }
}
