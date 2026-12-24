//! Foreground colors that change along the text.

use crate::color::{ColorLevel, Rgb, foreground_code, parse_hex};
use crate::js;
use crate::terminal::split_allowed_sequence;
use crate::width;

const PREFIX: &str = "gradient:";

/// The named gradients of the gradient-string package, as the original has them.
#[rustfmt::skip]
const PRESETS: &[(&str, &str)] = &[
    ("atlas", "feac5e-c779d0-4bc0c8"),
    ("cristal", "bdfff3-4ac29a"),
    ("teen", "77a1d3-79cbca-e684ae"),
    ("mind", "473b7b-3584a7-30d2be"),
    ("morning", "ff5f6d-ffc371"),
    ("vice", "5ee7df-b490ca"),
    ("passion", "f43b47-453a94"),
    ("fruit", "ff4e50-f9d423"),
    ("instagram", "833ab4-fd1d1d-fcb045"),
    ("retro", "3f51b1-5a55ae-7b5fac-8f6aae-a86aa4-cc6b8e-f18271-f3a469-f7c978"),
    ("summer", "fdbb2d-22c1c3"),
    ("rainbow", "ff0000-ffff00-00ff00-00ffff-0000ff-ff00ff-ff0000"),
    ("pastel", "aee9d8-cdeeb0-f6f0a8-f7c8a8-f3aecb-c3b6f0-aee9d8"),
];

/// Whether a color setting means a gradient, valid or not.
pub fn is_gradient(color: &str) -> bool {
    color.starts_with(PREFIX)
}

pub struct Gradient {
    /// At least two.
    stops: Vec<Rgb>,
}

impl Gradient {
    /// Reads `gradient:` and a preset's name or colors separated by commas or
    /// dashes. Leaves out what isn't a color, and is `None` with less than two.
    pub fn parse(color: &str) -> Option<Self> {
        let body = js::trim(color.strip_prefix(PREFIX)?);
        let preset = PRESETS
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(body));
        let body = preset.map_or(body, |(_, stops)| stops);
        let delimiter = if body.contains(',') { ',' } else { '-' };
        let stops: Vec<Rgb> = body
            .split(delimiter)
            .filter_map(|stop| {
                let stop = js::trim(stop);
                let hex = stop.strip_prefix("hex:").or(stop.strip_prefix('#'));
                parse_hex(hex.unwrap_or(stop))
            })
            .collect();
        (stops.len() >= 2).then_some(Gradient { stops })
    }

    pub fn first(&self) -> Rgb {
        self.stops[0]
    }

    /// The color at a position from 0 to 1.
    fn sample(&self, position: f64) -> Rgb {
        let scaled = position.clamp(0.0, 1.0) * (self.stops.len() - 1) as f64;
        let lower = (scaled.floor() as usize).min(self.stops.len() - 2);
        let fraction = scaled - lower as f64;
        let from = to_oklab(self.stops[lower]);
        let to = to_oklab(self.stops[lower + 1]);
        let mix = |i: usize| from[i] + (to[i] - from[i]) * fraction;
        from_oklab([mix(0), mix(1), mix(2)])
    }

    fn code_at(&self, position: f64, level: ColorLevel) -> String {
        foreground_code(self.sample(position), level)
    }

    /// Colors each character of a widget's text except for whitespace and, if
    /// asked, for what has a color already. The caller ends the color.
    pub fn paint_characters(
        &self,
        text: &str,
        level: ColorLevel,
        keeps_colored_runs: bool,
    ) -> String {
        // Whether the character gets a color, by the parts up to it
        let paints = || {
            let mut in_run = false;
            move |part: &Part| match part {
                Part::Sequence(sequence) => {
                    in_run = keeps_colored_runs && goes_on_colored(sequence, in_run);
                    false
                }
                Part::Character(c) => !in_run && !js::is_whitespace(*c),
            }
        };
        let count = characters(text).filter(paints()).count();
        let steps = count.saturating_sub(1).max(1) as f64;
        let mut result = String::with_capacity(text.len() + count * 20);
        let mut index = 0;
        let mut paints = paints();
        for part in characters(text) {
            if paints(&part) {
                result.push_str(&self.code_at(f64::from(index) / steps, level));
                index += 1;
            }
            match part {
                Part::Sequence(sequence) => result.push_str(&sequence),
                Part::Character(c) => result.push(c),
            }
        }
        result
    }

    /// Colors text by its columns, as a part of `total` columns that starts at
    /// `column`. Returns the column after it as well.
    pub fn paint_columns(
        &self,
        text: &str,
        level: ColorLevel,
        mut column: usize,
        total: usize,
    ) -> (String, usize) {
        let steps = total.saturating_sub(1).max(1) as f64;
        let mut result = String::with_capacity(text.len() * 8);
        let mut rest = text;
        while !rest.is_empty() {
            if let Some((sequence, after)) = split_allowed_sequence(rest) {
                result.push_str(&sequence);
                rest = after;
                continue;
            }
            let (cluster, after) = width::split_cluster(rest);
            result.push_str(&self.code_at(column as f64 / steps, level));
            result.push_str(cluster);
            column += width::cluster_width(cluster);
            rest = after;
        }
        (result, column)
    }

    /// Colors a whole line, if it has at least two columns.
    pub fn paint_line(&self, line: &str, level: ColorLevel) -> String {
        let total = width::of(line);
        if total <= 1 || level.is_basic() {
            return line.to_owned();
        }
        self.paint_columns(line, level, 0, total).0 + "\x1b[39m"
    }
}

/// Whether text has a color of its own after a sequence.
fn goes_on_colored(sequence: &str, was_colored: bool) -> bool {
    if sequence == "\x1b[39m" {
        return false;
    }
    let sets_foreground = || {
        let code = sequence.strip_prefix("\x1b[")?.split([';', 'm']).next()?;
        let is_foreground = matches!(code.as_bytes(), [b'3', b'0'..=b'8'] | [b'9', b'0'..=b'7']);
        is_foreground.then_some(())
    };
    was_colored || sets_foreground().is_some()
}

enum Part {
    Sequence(String),
    Character(char),
}

fn characters(text: &str) -> impl Iterator<Item = Part> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if let Some((sequence, after)) = split_allowed_sequence(rest) {
            rest = after;
            return Some(Part::Sequence(sequence));
        }
        let c = rest.chars().next()?;
        rest = &rest[c.len_utf8()..];
        Some(Part::Character(c))
    })
}

fn to_linear(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(channel: f64) -> u8 {
    let value = if channel <= 0.0031308 {
        12.92 * channel
    } else {
        1.055 * channel.powf(1.0 / 2.4) - 0.055
    };
    js::round(value.clamp(0.0, 1.0) * 255.0) as u8
}

/// Colors mix evenly to the eye in OKLab.
fn to_oklab((r, g, b): Rgb) -> [f64; 3] {
    let (r, g, b) = (to_linear(r), to_linear(g), to_linear(b));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

fn from_oklab([lightness, a, b]: [f64; 3]) -> Rgb {
    let l = (lightness + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (lightness - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (lightness - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    (
        from_linear(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
        from_linear(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
        from_linear(-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s),
    )
}

/// Ported from src/utils/__tests__/gradient.test.ts. Whole lines are compared
/// with the original's in tests/parity.rs.
#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgb = (255, 0, 0);
    const GREEN: Rgb = (0, 255, 0);
    const BLUE: Rgb = (0, 0, 255);
    const LEVEL: ColorLevel = ColorLevel::Truecolor;

    fn stops(color: &str) -> Option<Vec<Rgb>> {
        Gradient::parse(color).map(|gradient| gradient.stops)
    }

    fn red_to_blue() -> Gradient {
        Gradient::parse("gradient:FF0000-0000FF").unwrap()
    }

    #[test]
    fn reads_colors() {
        for color in [
            "gradient: hex:FF0000 , #00FF00 , 0000FF ",
            "gradient:#FF0000-hex:00ff00-0000FF",
            "gradient:FF0000,,x,00FF00,0000FF",
        ] {
            assert_eq!(stops(color), Some(vec![RED, GREEN, BLUE]), "{color}");
        }
        for color in [
            "",
            "cyan",
            "hex:FF0000",
            "gradient:",
            "gradient:hex:FF0000",
            "gradient:not-a-color,also-bad",
        ] {
            assert_eq!(stops(color), None, "{color}");
        }
    }

    #[test]
    fn reads_presets_in_any_case() {
        assert_eq!(stops("gradient:retro").unwrap().len(), 9);
        assert_eq!(stops("gradient: RAINBOW").unwrap().len(), 7);
        for (name, colors) in PRESETS {
            let count = colors.split('-').count();
            assert_eq!(stops(&format!("gradient:{name}")).unwrap().len(), count);
        }
    }

    #[test]
    fn samples_the_stops_at_their_positions() {
        let gradient = Gradient::parse("gradient:FF0000-00FF00-0000FF").unwrap();
        for (position, color) in [
            (-1.0, RED),
            (0.0, RED),
            (0.5, GREEN),
            (1.0, BLUE),
            (2.0, BLUE),
        ] {
            assert_eq!(gradient.sample(position), color, "{position}");
        }
        let gray = Gradient::parse("gradient:000000-ffffff").unwrap();
        let (r, g, b) = gray.sample(0.5);
        assert!(r == g && g == b && (80..180).contains(&r), "{r} {g} {b}");
    }

    #[test]
    fn paints_the_characters_of_a_widget() {
        let gradient = red_to_blue();
        assert_eq!(
            gradient.paint_characters("\x1b[1ma \x1b]8;;https://x\x07b\x1b]8;;\x07", LEVEL, false),
            "\x1b[1m\x1b[38;2;255;0;0ma \x1b]8;;https://x\x07\x1b[38;2;0;0;255mb\x1b]8;;\x07"
        );
        assert_eq!(gradient.paint_characters("  ", LEVEL, false), "  ");
        assert_eq!(
            gradient.paint_characters("a", ColorLevel::Ansi256, false),
            "\x1b[38;5;196ma"
        );
    }

    #[test]
    fn paints_a_line_by_its_columns() {
        let gradient = red_to_blue();
        assert_eq!(
            gradient.paint_line("a\x1b[1m\u{301}b", LEVEL),
            "\x1b[38;2;255;0;0ma\x1b[1m\x1b[38;2;0;0;255m\u{301}\x1b[38;2;0;0;255mb\x1b[39m"
        );
        for (line, level) in [("", LEVEL), ("x", LEVEL), ("abc", ColorLevel::Ansi16)] {
            assert_eq!(gradient.paint_line(line, level), line);
        }
    }
}
