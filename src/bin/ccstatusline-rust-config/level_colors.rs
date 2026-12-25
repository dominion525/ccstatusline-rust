//! Edits the colors of the levels that the Thinking Effort widget shows.

use ccstatusline_rust::color::{self, ColorLevel, Style};
use ccstatusline_rust::js;
use ccstatusline_rust::settings::WidgetItem;
use ccstatusline_rust::widgets::thinking_effort::{self, DEFAULT_COLOR, LEVELS};
use iocraft::prelude::*;
use serde_json::Value;

use crate::item_editor::{ItemEditor, Outcome};
use crate::menu;
use crate::metadata;
use crate::styled_line::StyledLine;
use crate::text_input::cursor_at_end;

const ENABLED: &str = "levelColors";
const BRACKETS: &str = "bracketColor";

/// The columns of the names of the levels.
const NAME_COLUMNS: u16 = 14;

pub struct LevelColors {
    item: Value,
    color_level: ColorLevel,
    /// The place of the level. The brackets come after the levels.
    selected: usize,
    /// The level in the sample, which stays while the brackets are highlighted.
    sample: usize,
    custom: Option<CustomColor>,
}

/// A color that is being typed.
#[derive(Default)]
struct CustomColor {
    text: String,
    is_wrong: bool,
}

impl LevelColors {
    pub fn new(item: &Value, settings: &Value) -> Self {
        let color_level = serde_json::from_value(settings["colorLevel"].clone());
        LevelColors {
            item: item.clone(),
            color_level: color_level.unwrap_or_default(),
            selected: 0,
            sample: 0,
            custom: None,
        }
    }

    /// The highlighted one, or `None` for the brackets.
    fn level(&self) -> Option<&'static str> {
        LEVELS.get(self.selected).copied()
    }

    fn color(&self, level: &str) -> String {
        thinking_effort::level_color(&self.as_widget(), level, self.color_level).to_owned()
    }

    fn set_color(&mut self, level: &str, color: &str) {
        metadata::set(&mut self.item, &format!("levelColor.{level}"), color);
    }

    fn as_widget(&self) -> WidgetItem {
        serde_json::from_value(self.item.clone()).expect("an item of valid settings")
    }

    fn change_color(&mut self, code: KeyCode) {
        let Some(level) = self.level() else {
            metadata::cycle(&mut self.item, BRACKETS, &["effort", "widget"]);
            return;
        };
        let names: Vec<_> = color::names().collect();
        let current = self.color(level);
        let next = match (names.iter().position(|name| *name == current), code) {
            // From one without a name, at the start or the end
            (None, KeyCode::Right) => 0,
            (None, _) => names.len() - 1,
            (Some(index), KeyCode::Right) => (index + 1) % names.len(),
            (Some(index), _) => (index + names.len() - 1) % names.len(),
        };
        self.set_color(level, names[next]);
    }

    fn press_in_custom(&mut self, code: KeyCode) {
        let level = self.level();
        let Some(custom) = &mut self.custom else {
            return;
        };
        match code {
            KeyCode::Esc => self.custom = None,
            KeyCode::Enter => match (parse_color(&custom.text), level) {
                (Some(color), Some(level)) => {
                    self.set_color(level, &color);
                    self.custom = None;
                }
                _ => custom.is_wrong = true,
            },
            KeyCode::Backspace | KeyCode::Delete => drop(custom.text.pop()),
            KeyCode::Char(c) => {
                custom.text.push(c);
                custom.is_wrong = false;
            }
            _ => {}
        }
    }

    /// What is set back when it goes to the defaults.
    fn reset(&mut self) {
        let keys: Vec<_> = LEVELS
            .map(|level| format!("levelColor.{level}"))
            .into_iter()
            .chain([BRACKETS.to_owned()])
            .collect();
        let keys: Vec<_> = keys.iter().map(String::as_str).collect();
        metadata::remove(&mut self.item, &keys);
    }

    /// As the status line colors it.
    fn sample(&self) -> String {
        let widget = self.as_widget();
        let level = LEVELS[self.sample];
        let text = thinking_effort::format(&widget, level, Some(level), self.color_level);
        let style = Style {
            foreground: Some(widget.color.as_deref().unwrap_or(DEFAULT_COLOR)),
            keeps_colored_runs: true,
            ..Style::default()
        };
        color::apply(&text, style, self.color_level)
    }
}

impl ItemEditor for LevelColors {
    fn press(&mut self, code: KeyCode) -> Outcome {
        if self.custom.is_some() {
            self.press_in_custom(code);
            return Outcome::Open;
        }
        match code {
            KeyCode::Enter => return Outcome::Done,
            KeyCode::Esc => return Outcome::Cancelled,
            KeyCode::Up | KeyCode::Down => {
                let rows: Vec<_> = (0..=LEVELS.len()).collect();
                self.selected = menu::next(&rows, self.selected, code);
                if self.level().is_some() {
                    self.sample = self.selected;
                }
            }
            KeyCode::Left | KeyCode::Right => self.change_color(code),
            KeyCode::Char(' ') => metadata::toggle_present(&mut self.item, ENABLED),
            KeyCode::Char('x') if self.level().is_some() => {
                self.custom = Some(CustomColor::default());
            }
            KeyCode::Char('d') => self.reset(),
            _ => {}
        }
        Outcome::Open
    }

    fn apply(&self, item: &mut Value) {
        item.clone_from(&self.item);
    }

    fn view(&self) -> AnyElement<'static> {
        let is_enabled = metadata::is_on(&self.item, ENABLED);
        let mut state = vec![MixedTextContent::new("Level colors: ")];
        if is_enabled {
            state.push(MixedTextContent::new("On").color(Color::Green));
        } else {
            let note = "  (Space to turn on; the widget uses its single color until then)";
            state.push(MixedTextContent::new("Off").color(Color::Red));
            state.push(MixedTextContent::new(note).weight(Weight::Light));
        }
        let custom = self.custom.as_ref().map(|custom| {
            let level = self.level().unwrap_or_default();
            let prompt = format!("Custom color for {level} (#RRGGBB or 0-255): ");
            let wrong = "Not a color. Use #RRGGBB, or a number from 0 to 255.";
            element! {
                View(margin_top: 1, flex_direction: FlexDirection::Column) {
                    MixedText(contents: vec![
                        MixedTextContent::new(prompt),
                        MixedTextContent::new(&custom.text).color(Color::Cyan),
                        cursor_at_end(),
                    ])
                    #(custom.is_wrong.then(|| element!(Text(content: wrong, color: Color::Red))))
                }
            }
        });
        let weight = if is_enabled {
            Weight::Normal
        } else {
            Weight::Light
        };
        let lines = (0..=LEVELS.len()).map(|index| {
            let (name, value) = match LEVELS.get(index) {
                Some(level) => {
                    let color = self.color(level);
                    let code = color::ansi_code(&color, self.color_level, false);
                    (*level, format!("{code}{}", color_name(&color)))
                }
                None => {
                    let is_own = metadata::get(&self.item, BRACKETS) == Some("widget");
                    let value = if is_own {
                        "Widget color"
                    } else {
                        "Match effort"
                    };
                    ("brackets", value.to_owned())
                }
            };
            let value = if is_enabled {
                value
            } else {
                format!("\x1b[2m{value}")
            };
            let is_selected = index == self.selected;
            let mut name = MixedTextContent::new(name);
            if !is_selected {
                name = name.weight(weight);
            }
            element! {
                View {
                    View(width: NAME_COLUMNS, flex_shrink: 0.0) {
                        #(menu::line(is_selected, menu::CHOICE, vec![name], vec![]))
                    }
                    View(flex_grow: 1.0) {
                        StyledLine(content: value)
                    }
                }
            }
        });
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: "Thinking Effort: level colors", weight: Weight::Bold)
                Text(
                    content: "↑↓ select, ←→ change color, Space on/off, (x) custom color, \
                              (d)efaults, Enter save, ESC cancel",
                    weight: Weight::Light,
                )
                View(margin_top: 1) {
                    StyledLine(content: format!("Sample: {}", self.sample()))
                }
                View(margin_top: 1) {
                    MixedText(contents: state)
                }
                #(custom)
                View(margin_top: 1, flex_direction: FlexDirection::Column) {
                    #(lines)
                }
            }
        }
        .into()
    }
}

/// Takes `#ff8800`, `ff8800` and `208`, and the way that settings have them.
fn parse_color(text: &str) -> Option<String> {
    let text = js::trim(text);
    let without = |prefix: &str| {
        let (start, rest) = text.split_at_checked(prefix.len())?;
        start.eq_ignore_ascii_case(prefix).then_some(rest)
    };
    let hex = without("hex:").or_else(|| without("#")).unwrap_or(text);
    if color::parse_hex(hex).is_some() {
        return Some(format!("hex:{hex}"));
    }
    let index = text.strip_prefix("ansi256:").unwrap_or(text);
    let is_index = (1..=3).contains(&index.len())
        && index.bytes().all(|byte| byte.is_ascii_digit())
        && index.parse::<u16>().is_ok_and(|index| index <= 255);
    is_index.then(|| format!("ansi256:{index}"))
}

fn color_name(color: &str) -> String {
    if color == "ansi256:208" {
        // The default of a level
        return "Orange".into();
    }
    if let Some(index) = color.strip_prefix("ansi256:") {
        return format!("ANSI {index}");
    }
    if let Some(hex) = color.strip_prefix("hex:") {
        return format!("#{}", hex.to_uppercase());
    }
    if !color::names().any(|name| name == color) {
        return color.to_owned();
    }
    // `brightRed` is Bright Red
    let mut name = String::new();
    for (index, c) in color.chars().enumerate() {
        if index > 0 && c.is_ascii_uppercase() {
            name.push(' ');
        }
        name.push(if index == 0 {
            c.to_ascii_uppercase()
        } else {
            c
        });
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyCode::*;
    use serde_json::json;

    struct Test {
        list: LevelColors,
    }

    impl Test {
        fn new(metadata: Value, color_level: u8) -> Self {
            let item = json!({"type": "thinking-effort", "metadata": metadata});
            let settings = json!({"colorLevel": color_level});
            Test {
                list: LevelColors::new(&item, &settings),
            }
        }

        fn press(&mut self, codes: &[KeyCode]) -> &mut Self {
            for code in codes {
                assert_eq!(self.list.press(*code), Outcome::Open);
            }
            self
        }

        fn type_in(&mut self, text: &str) -> &mut Self {
            let codes: Vec<_> = text.chars().map(Char).collect();
            self.press(&codes)
        }

        fn metadata(&self) -> Value {
            let mut item = Value::Null;
            self.list.apply(&mut item);
            item["metadata"].clone()
        }

        fn view(&self) -> String {
            self.list.view().to_string()
        }
    }

    #[test]
    fn goes_through_the_named_colors() {
        let mut test = Test::new(json!({}), 2);
        test.press(&[Left]);
        assert_eq!(
            test.metadata(),
            json!({"levelColor.low": "white"}),
            "from brightBlack"
        );
        test.press(&[Down, Down, Down, Right]);
        assert_eq!(test.metadata()["levelColor.xhigh"], "black");
        test.press(&[Left]);
        assert_eq!(test.metadata()["levelColor.xhigh"], "brightWhite");
        test.press(&[Down, Down, Right]);
        assert_eq!(test.metadata()["bracketColor"], "widget");
        test.press(&[Char('d')]);
        assert_eq!(test.metadata(), Value::Null);
    }

    #[test]
    fn takes_a_custom_color() {
        let mut test = Test::new(json!({}), 3);
        test.press(&[Char('x')]).type_in("999").press(&[Enter]);
        assert!(test.view().contains("Not a color."));
        test.press(&[Backspace]);
        test.press(&[Enter]);
        assert_eq!(test.metadata(), json!({"levelColor.low": "ansi256:99"}));
        test.press(&[Char('x'), Char('1'), Esc]);
        assert_eq!(test.metadata(), json!({"levelColor.low": "ansi256:99"}));
        test.press(&[Up, Char('x')]);
        assert!(test.list.custom.is_none());
        assert_eq!(test.list.press(Enter), Outcome::Done);
    }

    #[test]
    fn parses_colors() {
        for (text, color) in [
            (" #ff8800 ", Some("hex:ff8800")),
            ("HEX:FF8800", Some("hex:FF8800")),
            ("123456", Some("hex:123456")),
            ("208", Some("ansi256:208")),
            ("ansi256:0", Some("ansi256:0")),
            ("256", None),
            ("0001", None),
            ("#ff880", None),
            ("é", None),
            ("", None),
        ] {
            assert_eq!(parse_color(text).as_deref(), color, "{text}");
        }
    }

    #[test]
    fn shows_the_colors_and_a_sample() {
        let mut test = Test::new(json!({"brackets": "[]", "levelColor.max": "hex:ff0000"}), 2);
        let view = test.view();
        assert!(view.contains("Sample: [Thinking: low]\n"), "{view}");
        assert!(view.contains("Level colors: Off  (Space"), "{view}");
        let rows = "▶  low        Bright Black\n   medium     Green\n   high       Yellow\n   \
                    xhigh      Orange\n   max        #FF0000\n   brackets   Match effort\n";
        assert!(view.contains(rows), "{view}");
        assert_eq!(
            test.list.sample(),
            "\x1b[38;5;96m[Thinking: low]\x1b[39m",
            "in the color of the widget"
        );
        test.press(&[Char(' ')]);
        assert_eq!(test.metadata()["levelColors"], "true");
        let (own, level) = ("\x1b[38;5;96m", "\x1b[38;5;59m");
        assert_eq!(
            test.list.sample(),
            format!("{own}{level}[{own}Thinking: {level}low{own}{level}]{own}\x1b[39m")
        );
        // The brackets have no level to show
        test.press(&[Up]);
        assert!(test.view().contains("Sample: [Thinking: low]\n"));
        assert!(Test::new(json!({}), 1).view().contains("Bright Magenta"));
    }
}
