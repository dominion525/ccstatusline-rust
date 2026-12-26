//! Color names and the ANSI codes they turn into.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, de};

use crate::gradient::Gradient;
use crate::js;
use crate::settings::Dim;
use crate::terminal::split_allowed_sequence;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ColorLevel {
    None,
    Ansi16,
    #[default]
    Ansi256,
    Truecolor,
}

impl ColorLevel {
    /// Whether it shows no more than the 16 basic colors.
    pub fn is_basic(self) -> bool {
        matches!(self, ColorLevel::None | ColorLevel::Ansi16)
    }
}

impl<'de> Deserialize<'de> for ColorLevel {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // JSON may also spell it `2.0`
        match f64::deserialize(deserializer)? {
            0.0 => Ok(ColorLevel::None),
            1.0 => Ok(ColorLevel::Ansi16),
            2.0 => Ok(ColorLevel::Ansi256),
            3.0 => Ok(ColorLevel::Truecolor),
            other => Err(de::Error::custom(format!("invalid colorLevel {other}"))),
        }
    }
}

pub type Rgb = (u8, u8, u8);

/// Name, 16-color foreground code, 256-color palette index, RGB.
const NAMED_COLORS: [(&str, u8, u8, Rgb); 16] = [
    ("black", 30, 16, (0x00, 0x00, 0x00)),
    ("red", 31, 160, (0xcc, 0x00, 0x00)),
    ("green", 32, 70, (0x4e, 0x9a, 0x06)),
    ("yellow", 33, 178, (0xc4, 0xa0, 0x00)),
    ("blue", 34, 26, (0x34, 0x65, 0xa4)),
    ("magenta", 35, 96, (0x75, 0x50, 0x7b)),
    ("cyan", 36, 30, (0x06, 0x98, 0x9a)),
    ("white", 37, 188, (0xd3, 0xd7, 0xcf)),
    ("brightBlack", 90, 59, (0x55, 0x57, 0x53)),
    ("brightRed", 91, 203, (0xef, 0x29, 0x29)),
    ("brightGreen", 92, 155, (0x8a, 0xe2, 0x34)),
    ("brightYellow", 93, 227, (0xfc, 0xe9, 0x4f)),
    ("brightBlue", 94, 111, (0x72, 0x9f, 0xcf)),
    ("brightMagenta", 95, 140, (0xad, 0x7f, 0xa8)),
    ("brightCyan", 96, 80, (0x34, 0xe2, 0xe2)),
    ("brightWhite", 97, 231, (0xee, 0xee, 0xec)),
];

/// The names of the foreground colors.
pub fn names() -> impl Iterator<Item = &'static str> {
    NAMED_COLORS.iter().map(|(name, ..)| *name)
}

fn palette_code(index: i64, background: bool) -> String {
    format!("\x1b[{};5;{index}m", if background { 48 } else { 38 })
}

fn rgb_code((r, g, b): Rgb, background: bool) -> String {
    format!("\x1b[{};2;{r};{g};{b}m", if background { 48 } else { 38 })
}

/// The code of a gradient's color, for a level above the basic ones.
pub fn foreground_code(rgb: Rgb, level: ColorLevel) -> String {
    gradient_code(rgb, level, false)
}

fn gradient_code(rgb: Rgb, level: ColorLevel, background: bool) -> String {
    if level == ColorLevel::Truecolor {
        rgb_code(rgb, background)
    } else {
        palette_code(gradient_palette_index(rgb), background)
    }
}

/// The palette entry for a gradient's color. The original picks it in another way
/// than for a hex color, which gives other entries.
fn gradient_palette_index((r, g, b): Rgb) -> i64 {
    let scale = |channel: u8, steps: f64| js::round(f64::from(channel) / 255.0 * steps) as i64;
    if r == g && g == b {
        return match r {
            0..8 => 16,
            8..=248 => js::round(f64::from(r - 8) / 247.0 * 24.0) as i64 + 232,
            249.. => 231,
        };
    }
    16 + 36 * scale(r, 5.0) + 6 * scale(g, 5.0) + scale(b, 5.0)
}

/// The code that turns a color on, or an empty string when the name is unknown
/// or the level can't show it. A named color is a foreground or a background by
/// its name (`red`, `bgRed`), whatever `background` says, as in the original.
pub fn ansi_code(name: &str, level: ColorLevel, background: bool) -> String {
    let basic = level.is_basic();

    // One code can't show a gradient, so it's the first color
    if let Some(gradient) = Gradient::parse(name).filter(|_| !basic) {
        return gradient_code(gradient.first(), level, background);
    }

    if let Some(index) = name.strip_prefix("ansi256:") {
        return match js::parse_int(index) {
            Some(index @ 0..=255) if !basic => palette_code(index, background),
            _ => String::new(),
        };
    }
    if let Some(hex) = name.strip_prefix("hex:") {
        return match parse_hex(hex) {
            Some(rgb) if level == ColorLevel::Truecolor => rgb_code(rgb, background),
            Some(rgb) if !basic => palette_code(nearest_palette_index(rgb).into(), background),
            _ => String::new(),
        };
    }

    let background = name.starts_with("bg");
    let Some((_, basic_code, index, rgb)) = NAMED_COLORS.iter().find(|(color, ..)| {
        if background {
            is_background_of(name, color)
        } else {
            name == *color
        }
    }) else {
        return String::new();
    };
    match level {
        ColorLevel::None => String::new(),
        ColorLevel::Ansi16 => format!("\x1b[{}m", basic_code + if background { 10 } else { 0 }),
        ColorLevel::Ansi256 => palette_code(i64::from(*index), background),
        ColorLevel::Truecolor => rgb_code(*rgb, background),
    }
}

/// Whether `name` is `bg` + `color` with its first letter capitalized.
fn is_background_of(name: &str, color: &str) -> bool {
    let name = name.as_bytes();
    let color = color.as_bytes();
    name.len() == color.len() + 2
        && name[2] == color[0].to_ascii_uppercase()
        && name[3..] == color[1..]
}

pub fn parse_hex(hex: &str) -> Option<Rgb> {
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some(((value >> 16) as u8, (value >> 8) as u8, value as u8))
}

/// The closest entry of the 256-color palette, leaving out the 16 basic colors
/// because terminals theme them.
pub fn nearest_palette_index((r, g, b): Rgb) -> u8 {
    let difference = |a: u8, b: u8| (i64::from(a) - i64::from(b)).pow(2);
    let distance = |index: &u8| {
        let (er, eg, eb) = palette_rgb(*index);
        difference(er, r) + difference(eg, g) + difference(eb, b)
    };
    // The first of equally close entries, as min_by_key returns
    (16..=255).min_by_key(distance).unwrap_or(16)
}

/// An entry of the 256-color palette, after the 16 basic colors.
pub fn palette_rgb(index: u8) -> Rgb {
    const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];
    if index >= 232 {
        let gray = 8 + 10 * (index - 232);
        return (gray, gray, gray);
    }
    let offset = usize::from(index.saturating_sub(16));
    (CUBE[offset / 36], CUBE[offset / 6 % 6], CUBE[offset % 6])
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Style<'a> {
    pub foreground: Option<&'a str>,
    pub background: Option<&'a str>,
    pub bold: bool,
    pub dim: Dim,
    /// The text has colors of its own, which the foreground goes around.
    pub keeps_colored_runs: bool,
}

/// Wraps text in a style, resetting only what it turned on.
pub fn apply(text: &str, style: Style, level: ColorLevel) -> String {
    let code = |color: Option<&str>, background| {
        color.map_or_else(String::new, |name| ansi_code(name, level, background))
    };
    let gradient = style.foreground.and_then(Gradient::parse);
    let gradient = gradient.filter(|_| !level.is_basic());
    let foreground = match gradient {
        Some(_) => String::new(),
        None => code(style.foreground, false),
    };
    let background = code(style.background, true);
    let dim = style.dim == Dim::All;
    let mut text = Cow::Borrowed(text);
    if style.dim == Dim::Parentheses {
        text = dim_parentheses(&text, style.bold).into();
    }
    if let Some(gradient) = &gradient {
        text = gradient
            .paint_characters(&text, level, style.keeps_colored_runs)
            .into();
    }
    if style.keeps_colored_runs && !foreground.is_empty() {
        text = resume_after_runs(&text, &foreground).into();
    }

    let mut result = String::with_capacity(text.len() + 32);
    if style.bold {
        result.push_str("\x1b[1m");
    }
    if dim {
        result.push_str("\x1b[2m");
    }
    result.push_str(&background);
    result.push_str(&foreground);
    result.push_str(&text);
    if gradient.is_some() || !foreground.is_empty() {
        result.push_str("\x1b[39m");
    }
    if !background.is_empty() {
        result.push_str("\x1b[49m");
    }
    if style.bold || dim {
        result.push_str("\x1b[22m");
    }
    result
}

/// Goes on with the background, bold and dim after each code in the text that ends
/// them.
pub fn resume_after_resets(text: &str, background: &str, bold: bool, dim: bool) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\x1b') {
        let (before, code) = rest.split_at(at);
        result.push_str(before);
        let Some((sequence, after)) = split_allowed_sequence(code) else {
            result.push('\x1b');
            rest = &code[1..];
            continue;
        };
        result.push_str(&sequence);
        if let Some(parameters) = sequence.strip_prefix("\x1b[") {
            let ends = Ends::of(parameters.trim_end_matches('m'));
            result.push_str(if bold && ends.bold { "\x1b[1m" } else { "" });
            result.push_str(if dim && ends.dim { "\x1b[2m" } else { "" });
            result.push_str(if ends.background { background } else { "" });
        }
        rest = after;
    }
    result + rest
}

/// What a color code leaves turned off.
#[derive(Default)]
struct Ends {
    background: bool,
    bold: bool,
    dim: bool,
}

impl Ends {
    fn of(parameters: &str) -> Self {
        let mut ends = Ends::default();
        let mut fields = parameters.split(';');
        while let Some(field) = fields.next() {
            let parameter = js::parse_int(if field.is_empty() { "0" } else { field });
            match parameter {
                Some(0) => {
                    ends = Ends {
                        background: true,
                        bold: true,
                        dim: true,
                    }
                }
                Some(1) => ends.bold = false,
                Some(2) => ends.dim = false,
                Some(22) => (ends.bold, ends.dim) = (true, true),
                Some(40..=48 | 100..=107) => ends.background = false,
                Some(49) => ends.background = true,
                _ => {}
            }
            // The color itself follows, unless it is in the same field
            if matches!(parameter, Some(38 | 48 | 58)) && !field.contains(':') {
                let is_palette = fields.next().and_then(js::parse_int) == Some(5);
                for _ in 0..if is_palette { 1 } else { 3 } {
                    fields.next();
                }
            }
        }
        ends
    }
}

/// Goes on with the foreground where a colored part of the text ends.
pub fn resume_after_runs(text: &str, foreground: &str) -> String {
    text.replace("\x1b[39m", foreground)
}

/// Dims each innermost part in parentheses, but not those in the URL of a link, which
/// a color code would break. The code that ends dim ends bold as well, so bold text
/// turns it on again.
pub fn dim_parentheses(text: &str, bold: bool) -> String {
    let end = if bold { "\x1b[22;1m" } else { "\x1b[22m" };
    let mut result = String::with_capacity(text.len() + 16);
    let mut rest = text;
    let mut open = None;
    while let Some(at) = rest.find(['(', ')', '\x1b']) {
        let (before, found) = rest.split_at(at);
        result.push_str(before);
        let after = split_allowed_sequence(found).map_or(&found[1..], |(_, after)| after);
        let token = &found[..found.len() - after.len()];
        if token == "(" {
            open = Some(result.len());
        }
        result.push_str(token);
        if token == ")"
            && let Some(open) = open.take()
        {
            result.insert_str(open, "\x1b[2m");
            result.push_str(end);
        }
        rest = after;
    }
    result + rest
}

/// chalk.gray.
pub fn gray(text: &str, level: ColorLevel) -> String {
    if level == ColorLevel::None {
        text.to_owned()
    } else {
        format!("\x1b[90m{text}\x1b[39m")
    }
}

/// chalk.reset: a full reset on both sides, unless colors are off or there is
/// nothing to wrap.
pub fn reset(text: &str, level: ColorLevel) -> String {
    if text.is_empty() || level == ColorLevel::None {
        text.to_owned()
    } else {
        format!("\x1b[0m{text}\x1b[0m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ported from src/utils/__tests__/renderer-dim.test.ts.
    #[test]
    fn dims_parentheses() {
        for (text, expected) in [
            ("plain", "plain"),
            ("42k (21%)", "42k \x1b[2m(21%)\x1b[22m"),
            ("(a) b (c)", "\x1b[2m(a)\x1b[22m b \x1b[2m(c)\x1b[22m"),
            ("(a (b) c)", "(a \x1b[2m(b)\x1b[22m c)"),
            ("a) (b", "a) (b"),
            (
                "\x1b]8;;x://(a)\x1b\\b (c)\x1b]8;;\x1b\\",
                "\x1b]8;;x://(a)\x1b\\b \x1b[2m(c)\x1b[22m\x1b]8;;\x1b\\",
            ),
            ("(\x1b[31ma\x1b[39m)", "\x1b[2m(\x1b[31ma\x1b[39m)\x1b[22m"),
            ("\x1b(a)", "\x1b\x1b[2m(a)\x1b[22m"),
        ] {
            assert_eq!(dim_parentheses(text, false), expected, "{text}");
        }
        assert_eq!(dim_parentheses("(a) b", true), "\x1b[2m(a)\x1b[22;1m b");
    }

    /// Ported from src/utils/__tests__/colors-gradient.test.ts.
    #[test]
    fn shows_the_first_color_of_a_gradient_in_one_code() {
        let code = |level, background| ansi_code("gradient:FF0000-0000FF", level, background);
        assert_eq!(code(ColorLevel::Truecolor, false), "\x1b[38;2;255;0;0m");
        assert_eq!(code(ColorLevel::Truecolor, true), "\x1b[48;2;255;0;0m");
        assert_eq!(code(ColorLevel::Ansi256, false), "\x1b[38;5;196m");
        assert_eq!(code(ColorLevel::Ansi16, false), "");
        assert_eq!(ansi_code("gradient:x", ColorLevel::Truecolor, false), "");
    }

    #[test]
    fn picks_a_palette_entry_for_a_gradient() {
        for (rgb, index) in [
            ((0, 0, 0), 16),
            ((255, 255, 255), 231),
            ((128, 128, 128), 244),
            ((248, 248, 248), 255),
            ((255, 0, 0), 196),
        ] {
            assert_eq!(gradient_palette_index(rgb), index, "{rgb:?}");
        }
    }

    #[test]
    fn dims_parentheses_under_a_gradient() {
        let style = Style {
            foreground: Some("gradient:FF0000-0000FF"),
            dim: Dim::Parentheses,
            ..Default::default()
        };
        assert_eq!(
            apply("a()", style, ColorLevel::Ansi256),
            "\x1b[38;5;196ma\x1b[2m\x1b[38;5;139m(\x1b[38;5;21m)\x1b[22m\x1b[39m"
        );
    }

    #[test]
    fn rejects_a_color_level_out_of_range() {
        assert!(serde_json::from_str::<ColorLevel>("4").is_err());
    }
}
