//! What colors are called, and how to choose from them.

use std::sync::LazyLock;

use ccstatusline_rust::color::{self, ColorLevel, Style};
use ccstatusline_rust::gradient;
use serde_json::Value;

/// The named foreground colors, after an empty one for the default.
pub static FOREGROUNDS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let names = color::names().map(str::to_owned);
    [String::new()].into_iter().chain(names).collect()
});

/// The same for backgrounds, where the empty one is none.
pub static BACKGROUNDS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let names = color::names().map(|name| {
        let (first, rest) = name.split_at(1);
        format!("bg{}{rest}", first.to_ascii_uppercase())
    });
    [String::new()].into_iter().chain(names).collect()
});

pub fn level(settings: &Value) -> ColorLevel {
    let level = serde_json::from_value(settings["colorLevel"].clone());
    level.unwrap_or_default()
}

/// The one after or before the color in the list. A color that isn't in it counts
/// as the first.
pub fn next<'a>(colors: &'a [String], color: &str, is_forward: bool) -> &'a str {
    let index = colors.iter().position(|name| name == color).unwrap_or(0);
    let step = if is_forward { 1 } else { colors.len() - 1 };
    &colors[(index + step) % colors.len()]
}

pub fn name(color: &str) -> String {
    if let Some(index) = color.strip_prefix("ansi256:") {
        return format!("ANSI {index}");
    }
    if let Some(hex) = color.strip_prefix("hex:") {
        return format!("#{}", hex.to_uppercase());
    }
    if let Some(gradient) = color.strip_prefix("gradient:") {
        let mut presets = gradient::preset_names();
        let preset = presets.find(|name| name.eq_ignore_ascii_case(gradient));
        return format!("Gradient: {}", preset.unwrap_or(gradient));
    }
    let foreground = FOREGROUNDS.iter().zip(BACKGROUNDS.iter());
    let known = foreground
        .skip(1)
        .find(|names| [names.0, names.1].contains(&&color.to_owned()));
    let Some((known, _)) = known else {
        return color.to_owned();
    };
    // `brightRed` is Bright Red
    let mut name = String::new();
    for (index, c) in known.chars().enumerate() {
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

/// The text in that foreground.
pub fn paint(text: &str, color: &str, level: ColorLevel) -> String {
    let style = Style {
        foreground: Some(color),
        ..Style::default()
    };
    color::apply(text, style, level)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_colors() {
        for (color, name) in [
            ("red", "Red"),
            ("bgBrightRed", "Bright Red"),
            ("ansi256:7", "ANSI 7"),
            ("hex:ff00aa", "#FF00AA"),
            ("gradient:RETRO", "Gradient: retro"),
            ("gradient:FF0000-00FF00", "Gradient: FF0000-00FF00"),
            ("dim", "dim"),
        ] {
            assert_eq!(super::name(color), name);
        }
        assert_eq!((FOREGROUNDS.len(), BACKGROUNDS.len()), (17, 17));
    }

    #[test]
    fn goes_around_the_list() {
        assert_eq!(next(&FOREGROUNDS, "", false), "brightWhite");
        assert_eq!(next(&FOREGROUNDS, "brightWhite", true), "");
        assert_eq!(next(&BACKGROUNDS, "hex:112233", true), "bgBlack");
    }
}
