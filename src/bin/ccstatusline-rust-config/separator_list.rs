//! Edits the separators of Powerline mode, or the caps at the ends of its lines.

use iocraft::prelude::*;
use serde_json::Value;

use crate::gradient_picker::type_digits;
use crate::item_editor::Outcome;
use crate::menu;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Separator,
    StartCap,
    EndCap,
}

type Known = [(char, &'static str); 4];

const SEPARATORS: Known = [
    ('\u{e0b0}', "Triangle Right"),
    ('\u{e0b2}', "Triangle Left"),
    ('\u{e0b4}', "Round Right"),
    ('\u{e0b6}', "Round Left"),
];
const START_CAPS: Known = [
    ('\u{e0b2}', "Triangle"),
    ('\u{e0b6}', "Round"),
    ('\u{e0ba}', "Lower Triangle"),
    ('\u{e0be}', "Diagonal"),
];
const END_CAPS: Known = [
    ('\u{e0b0}', "Triangle"),
    ('\u{e0b4}', "Round"),
    ('\u{e0b8}', "Lower Triangle"),
    ('\u{e0bc}', "Diagonal"),
];

impl Kind {
    fn key(self) -> &'static str {
        match self {
            Kind::Separator => "separators",
            Kind::StartCap => "startCaps",
            Kind::EndCap => "endCaps",
        }
    }

    fn known(self) -> &'static Known {
        match self {
            Kind::Separator => &SEPARATORS,
            Kind::StartCap => &START_CAPS,
            Kind::EndCap => &END_CAPS,
        }
    }

    fn position(self, text: &str) -> Option<usize> {
        let mut known = self.known().iter();
        known.position(|(symbol, _)| text == symbol.to_string())
    }

    /// The symbol and its name, if it has one.
    fn label(self, text: &str) -> String {
        let name = self.position(text).map(|index| self.known()[index].1);
        format!("{text} - {}", name.unwrap_or("Custom"))
    }

    /// What is set, in short.
    pub fn summary(self, settings: &Value) -> String {
        match (&*glyphs(self, settings), self) {
            ([], Kind::Separator) => self.label("\u{e0b0}"),
            ([], _) => "none".into(),
            ([glyph], _) if glyph.text.is_empty() => "none".into(),
            ([glyph], _) => self.label(&glyph.text),
            _ => "multiple".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Glyph {
    text: String,
    /// The shape has the color of the block after it. Only for separators.
    is_inverted: bool,
}

impl Glyph {
    fn known(kind: Kind, index: usize) -> Self {
        Glyph::from((kind.known()[index].0, kind))
    }
}

impl From<(char, Kind)> for Glyph {
    /// Inverted if it's a separator that faces left.
    fn from((symbol, kind): (char, Kind)) -> Self {
        Glyph {
            text: symbol.into(),
            is_inverted: kind == Kind::Separator && matches!(symbol, '\u{e0b2}' | '\u{e0b6}'),
        }
    }
}

fn glyphs(kind: Kind, settings: &Value) -> Vec<Glyph> {
    let powerline = &settings["powerline"];
    let inverted = &powerline["separatorInvertBackground"];
    let texts = powerline[kind.key()].as_array().into_iter().flatten();
    texts
        .enumerate()
        .map(|(index, text)| Glyph {
            text: text.as_str().unwrap_or_default().to_owned(),
            is_inverted: kind == Kind::Separator && inverted[index] == true,
        })
        .collect()
}

fn set_glyphs(kind: Kind, glyphs: &[Glyph], settings: &mut Value) {
    let powerline = &mut settings["powerline"];
    powerline[kind.key()] = glyphs.iter().map(|glyph| glyph.text.as_str()).collect();
    if kind == Kind::Separator {
        let inverted = glyphs.iter().map(|glyph| glyph.is_inverted);
        powerline["separatorInvertBackground"] = inverted.collect();
    }
}

pub struct SeparatorList {
    kind: Kind,
    selected: usize,
    /// The digits of a code point that is being entered.
    code_point: Option<String>,
}

impl SeparatorList {
    pub fn new(kind: Kind) -> Self {
        SeparatorList {
            kind,
            selected: 0,
            code_point: None,
        }
    }

    pub fn takes_text(&self) -> bool {
        self.code_point.is_some()
    }

    /// Whether the list stays open.
    pub fn press(&mut self, code: KeyCode, settings: &mut Value) -> bool {
        let kind = self.kind;
        let mut glyphs = glyphs(kind, settings);
        if let Some(digits) = &mut self.code_point {
            match type_digits(digits, 4..=6, code) {
                Outcome::Open => return true,
                Outcome::Cancelled => {}
                Outcome::Done => {
                    let code_point = u32::from_str_radix(digits, 16).ok();
                    let Some(symbol) = code_point.and_then(char::from_u32) else {
                        return true;
                    };
                    let mut glyph = Glyph::from((symbol, kind));
                    match glyphs.get_mut(self.selected) {
                        Some(current) => {
                            // Which way another symbol faces isn't known
                            if kind.position(&glyph.text).is_none() {
                                glyph.is_inverted = current.is_inverted;
                            }
                            *current = glyph;
                        }
                        None => glyphs.push(glyph),
                    }
                    set_glyphs(kind, &glyphs, settings);
                }
            }
            self.code_point = None;
            return true;
        }

        let code = match code {
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            code => code,
        };
        let first = Glyph::known(kind, 0);
        match code {
            KeyCode::Esc => return false,
            KeyCode::Char('h') => self.code_point = Some(String::new()),
            KeyCode::Char('c') => {
                glyphs.clear();
                if kind == Kind::Separator {
                    glyphs.push(first);
                }
                self.selected = 0;
            }
            KeyCode::Char('a') => {
                self.selected = (self.selected + 1).min(glyphs.len());
                glyphs.insert(self.selected, first);
            }
            KeyCode::Char('i') => glyphs.insert(self.selected, first),
            KeyCode::Char('d') if can_delete(kind, &glyphs) => {
                glyphs.remove(self.selected);
                self.selected = self.selected.min(glyphs.len().saturating_sub(1));
            }
            KeyCode::Up | KeyCode::Down => {
                let rows: Vec<_> = (0..glyphs.len()).collect();
                self.selected = menu::next(&rows, self.selected, code);
            }
            _ => {
                let Some(glyph) = glyphs.get_mut(self.selected) else {
                    return true;
                };
                let count = kind.known().len();
                let position = kind.position(&glyph.text);
                match code {
                    KeyCode::Right => {
                        let next = position.map_or(0, |index| (index + 1) % count);
                        *glyph = Glyph::known(kind, next);
                    }
                    KeyCode::Left => {
                        let next = position.unwrap_or(0) + count - 1;
                        *glyph = Glyph::known(kind, next % count);
                    }
                    KeyCode::Char('t') if kind == Kind::Separator => {
                        glyph.is_inverted = !glyph.is_inverted;
                    }
                    _ => return true,
                }
            }
        }
        if glyphs != self::glyphs(kind, settings) {
            set_glyphs(kind, &glyphs, settings);
        }
        true
    }

    pub fn view(&self, settings: &Value) -> AnyElement<'static> {
        let glyphs = glyphs(self.kind, settings);
        let (title, name) = match self.kind {
            Kind::Separator => ("Powerline Separator Configuration", "separator"),
            Kind::StartCap => ("Powerline Start Cap Configuration", "cap"),
            Kind::EndCap => ("Powerline End Cap Configuration", "cap"),
        };
        let light = |text: String| element!(Text(content: text, weight: Weight::Light)).into();
        let content: Vec<AnyElement> = if let Some(digits) = &self.code_point {
            let number = match glyphs.len() {
                0 => String::new(),
                _ => format!(" {}", self.selected + 1),
            };
            let prompt = format!("Enter hex code (4-6 digits) for {name}{number}:");
            let help = "Enter 4-6 hex digits (0-9, A-F) for a Unicode code point, then press \
                        Enter. ESC to cancel.";
            vec![
                element!(Text(content: prompt)).into(),
                element!(
                    MixedText(
                        contents: vec![
                            MixedTextContent::new(format!("U+{digits}")),
                            MixedTextContent::new("_".repeat(6 - digits.len()))
                                .weight(Weight::Light),
                        ],
                    )
                )
                .into(),
                light(help.into()),
                light("Examples: E0B0 (powerline), 1F984 (🦄), 2764 (❤)".into()),
            ]
        } else if glyphs.is_empty() {
            vec![light("(none configured - press 'a' to add)".into())]
        } else {
            let rows = glyphs.iter().enumerate().map(|(index, glyph)| {
                let mut label = format!("{}: {}", index + 1, self.kind.label(&glyph.text));
                if self.kind.position(&glyph.text).is_none() {
                    let code_point = glyph.text.chars().next().map_or(0, u32::from);
                    label += &format!(" (U+{code_point:04X})");
                }
                if glyph.is_inverted {
                    label += " [Inverted]";
                }
                let is_selected = index == self.selected;
                let label = MixedTextContent::new(label);
                menu::line(is_selected, menu::CHOICE, vec![label], vec![])
            });
            rows.collect()
        };
        let mut help = "↑↓ select, ← → cycle, (a)dd, (i)nsert".to_owned();
        for (is_possible, key) in [
            (can_delete(self.kind, &glyphs), ", (d)elete"),
            (true, ", (c)lear, (h)ex"),
            (self.kind == Kind::Separator, ", (t)oggle invert"),
            (true, ", ESC back"),
        ] {
            if is_possible {
                help += key;
            }
        }
        let help = self.code_point.is_none().then(|| light(help));
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: title, weight: Weight::Bold)
                #(help)
                View(margin_top: 1, flex_direction: FlexDirection::Column) {
                    #(content)
                }
            }
        }
        .into()
    }
}

fn can_delete(kind: Kind, glyphs: &[Glyph]) -> bool {
    glyphs.len() > usize::from(kind == Kind::Separator)
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyCode::*;
    use serde_json::json;

    /// The symbols after the keys, each with `!` if it's inverted.
    fn edited(kind: Kind, settings: &mut Value, codes: &[KeyCode]) -> String {
        let mut list = SeparatorList::new(kind);
        for code in codes {
            assert!(list.press(*code, settings));
        }
        let glyphs = glyphs(kind, settings).into_iter();
        let shown = glyphs.map(|glyph| {
            let mark = if glyph.is_inverted { "!" } else { "" };
            let code_point = glyph.text.chars().next().map_or(0, u32::from);
            format!("{code_point:X}{mark}")
        });
        shown.collect::<Vec<_>>().join(" ")
    }

    fn separators(codes: &[KeyCode]) -> String {
        let powerline =
            json!({"separators": ["\u{e0b0}", "x"], "separatorInvertBackground": [false]});
        edited(Kind::Separator, &mut json!({"powerline": powerline}), codes)
    }

    fn typed(text: &str) -> Vec<KeyCode> {
        text.chars().map(Char).chain([Enter]).collect()
    }

    #[test]
    fn cycles_through_the_known_ones() {
        assert_eq!(separators(&[Right]), "E0B2! 78");
        assert_eq!(separators(&[Right, Right]), "E0B4 78");
        assert_eq!(separators(&[Left]), "E0B6! 78");
        assert_eq!(separators(&[Right; 4]), "E0B0 78");
        // From one that isn't known
        assert_eq!(separators(&[Down, Right]), "E0B0 E0B0");
        assert_eq!(separators(&[Up, Left]), "E0B0 E0B6!");
        let mut caps = json!({"powerline": {"startCaps": ["\u{e0b2}"]}});
        assert_eq!(edited(Kind::StartCap, &mut caps, &[Right]), "E0B6");
        assert_eq!(caps, json!({"powerline": {"startCaps": ["\u{e0b6}"]}}));
    }

    #[test]
    fn adds_and_deletes() {
        assert_eq!(separators(&[Char('a'), Right]), "E0B0 E0B2! 78");
        assert_eq!(separators(&[Down, Char('I'), Right]), "E0B0 E0B2! 78");
        assert_eq!(separators(&[Down, Char('t'), Char('i')]), "E0B0 E0B0 78!");
        assert_eq!(separators(&[Down, Char('d'), Right]), "E0B2!");
        // One always stays, but not of the caps
        assert_eq!(separators(&[Char('d'), Char('d')]), "78");
        assert_eq!(separators(&[Down, Char('t'), Char('c'), Right]), "E0B2!");
        let mut caps = json!({"powerline": {"endCaps": []}});
        let keys = [Char('d'), Left, Up, Char('t')];
        assert_eq!(edited(Kind::EndCap, &mut caps, &keys), "");
        assert_eq!(edited(Kind::EndCap, &mut caps, &[Char('a')]), "E0B0");
        assert_eq!(edited(Kind::EndCap, &mut caps, &[Char('i')]), "E0B0 E0B0");
        assert_eq!(edited(Kind::EndCap, &mut caps, &[Char('d'), Char('d')]), "");
        assert_eq!(edited(Kind::EndCap, &mut caps, &[Char('a'), Char('c')]), "");
        assert!(!SeparatorList::new(Kind::EndCap).press(Esc, &mut caps));
    }

    #[test]
    fn takes_a_code_point() {
        let with = |before: &[KeyCode], text: &str| {
            separators(&[before, &[Char('h')], &typed(text)].concat())
        };
        assert_eq!(with(&[], "e0b2"), "E0B2! 78");
        assert_eq!(with(&[Char('t')], "2764"), "2764! 78");
        assert_eq!(with(&[Char('t')], "E0B0"), "E0B0 78");
        assert_eq!(with(&[Down], "1f984"), "E0B0 1F984");
        // Too short, no character, too large
        for text in ["276", "d800", "110000"] {
            assert_eq!(with(&[], text), "E0B0 78", "{text}");
        }
        let mut caps = json!({"powerline": {"startCaps": []}});
        let keys = [vec![Char('h')], typed("E0B6")].concat();
        assert_eq!(edited(Kind::StartCap, &mut caps, &keys), "E0B6");
    }

    #[test]
    fn shows_the_symbols() {
        let powerline = json!({
            "separators": ["\u{e0b2}", "x"], "separatorInvertBackground": [true],
            "startCaps": ["\u{e0be}"], "endCaps": []
        });
        let mut settings = json!({"powerline": powerline});
        let mut list = SeparatorList::new(Kind::Separator);
        let view = list.view(&settings).to_string();
        let rows = "▶  1: \u{e0b2} - Triangle Left [Inverted]\n   2: x - Custom (U+0078)\n";
        assert!(view.contains(rows) && view.contains("(d)elete"), "{view}");
        list.press(Char('h'), &mut settings);
        list.press(Char('e'), &mut settings);
        let view = list.view(&settings).to_string();
        assert!(view.contains("(4-6 digits) for separator 1:\nU+E_____\n"));
        let view = SeparatorList::new(Kind::EndCap).view(&settings).to_string();
        assert!(view.contains("(none configured - press 'a' to add)"));

        assert_eq!(Kind::Separator.summary(&settings), "multiple");
        assert_eq!(Kind::StartCap.summary(&settings), "\u{e0be} - Diagonal");
        assert_eq!(Kind::EndCap.summary(&settings), "none");
        settings["powerline"]["separators"] = json!(["x"]);
        assert_eq!(Kind::Separator.summary(&settings), "x - Custom");
    }
}
