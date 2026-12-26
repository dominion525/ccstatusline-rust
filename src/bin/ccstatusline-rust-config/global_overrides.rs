//! The screen for what applies to all widgets.

use ccstatusline_rust::color::{self, ColorLevel, Style};
use iocraft::prelude::*;
use serde_json::{Value, json};

use crate::colors::{self, BACKGROUNDS, FOREGROUNDS};
use crate::dialog;
use crate::gradient_picker::GradientPicker;
use crate::item_editor::{Outcome, set_own};
use crate::menu;
use crate::styled_line::StyledLine;
use crate::text_input::TextInput;
use crate::widget_options::cycle_number_style;

const NUMBER_KINDS: [&str; 5] = ["token", "speed", "percent", "memory", "cost"];
const DISABLED: &str = "[disabled - Powerline active]";

const NOTES: [&str; 6] = [
    "Note: These settings are applied during rendering and don't add widgets to your widget list.",
    "• Padding Side: Choose whether default padding applies to both sides, left only, or right only",
    "• Inherit colors: Separators will use colors from the preceding widget",
    "• Global Bold: Makes all text bold regardless of individual settings",
    "• Minimalist Mode: Strips decorative prefixes and labels from widgets",
    "• Override colors: All widgets will use these colors instead of their configured colors",
];

pub struct GlobalOverrides {
    mode: Mode,
}

enum Mode {
    Choosing,
    Padding(TextInput),
    Separator(TextInput),
    /// It asks whether that separator may take the place of the separators in the
    /// lines.
    ReplacingSeparators {
        separator: String,
        is_yes: bool,
    },
    Gradient(GradientPicker),
    /// The place of the highlighted kind of number.
    Numbers(usize),
}

impl GlobalOverrides {
    pub fn new() -> Self {
        GlobalOverrides {
            mode: Mode::Choosing,
        }
    }

    /// Whether the screen stays open.
    pub fn press(&mut self, code: KeyCode, settings: &mut Value) -> bool {
        match (&mut self.mode, code) {
            (Mode::Choosing, KeyCode::Esc) => return false,
            (Mode::Choosing, KeyCode::Char(c)) => {
                self.press_key(c.to_ascii_lowercase(), settings);
                return true;
            }
            (Mode::Choosing, _) => return true,
            (Mode::Padding(input), KeyCode::Enter) => {
                set_text(settings, "defaultPadding", &input.text());
            }
            (Mode::Separator(input), KeyCode::Enter) => {
                let separator = input.text();
                if !separator.is_empty() && has_separators(settings) {
                    let is_yes = true;
                    self.mode = Mode::ReplacingSeparators { separator, is_yes };
                    return true;
                }
                set_text(settings, "defaultSeparator", &separator);
            }
            (Mode::Padding(_) | Mode::Separator(_) | Mode::Numbers(_), KeyCode::Esc) => {}
            (Mode::Padding(input) | Mode::Separator(input), _) => {
                input.press(code);
                return true;
            }
            (Mode::ReplacingSeparators { separator, is_yes }, _) => {
                match dialog::answer(is_yes, code) {
                    None => return true,
                    Some(true) => {
                        set_text(settings, "defaultSeparator", separator);
                        remove_separators(settings);
                    }
                    Some(false) => {}
                }
            }
            (Mode::Gradient(picker), _) => match picker.press(code) {
                Outcome::Open => return true,
                Outcome::Cancelled => {}
                Outcome::Done => settings["overrideForegroundColor"] = picker.color().into(),
            },
            (Mode::Numbers(selected), _) => {
                if matches!(code, KeyCode::Left | KeyCode::Right) {
                    cycle_global_number_style(settings, NUMBER_KINDS[*selected]);
                } else {
                    let rows: Vec<_> = (0..NUMBER_KINDS.len()).collect();
                    *selected = menu::next(&rows, *selected, code);
                }
                return true;
            }
        }
        self.mode = Mode::Choosing;
        true
    }

    pub fn takes_text(&self) -> bool {
        match &self.mode {
            Mode::Padding(_) | Mode::Separator(_) => true,
            Mode::Gradient(picker) => picker.takes_text(),
            Mode::Choosing | Mode::ReplacingSeparators { .. } | Mode::Numbers(_) => false,
        }
    }

    fn press_key(&mut self, key: char, settings: &mut Value) {
        // These have no effect with Powerline
        if has_powerline(settings) && "sibc".contains(key) {
            return;
        }
        let input = |key: &str| TextInput::new(settings[key].as_str().unwrap_or_default());
        match key {
            'o' => toggle(settings, "globalBold"),
            'm' => toggle(settings, "minimalistMode"),
            'i' => toggle(settings, "inheritSeparatorColors"),
            'n' => self.mode = Mode::Numbers(0),
            'p' => self.mode = Mode::Padding(input("defaultPadding")),
            's' => self.mode = Mode::Separator(input("defaultSeparator")),
            'g' => self.mode = Mode::Gradient(GradientPicker::new()),
            'd' => {
                let next = match settings["defaultPaddingSide"].as_str() {
                    Some("left") => "right",
                    Some("right") => "both",
                    _ => "left",
                };
                settings["defaultPaddingSide"] = next.into();
            }
            'f' => cycle_color(settings, "overrideForegroundColor", &FOREGROUNDS),
            'x' => set_own(settings, "overrideForegroundColor", None),
            'b' => cycle_color(settings, "overrideBackgroundColor", &BACKGROUNDS),
            'c' => set_own(settings, "overrideBackgroundColor", None),
            _ => {}
        }
    }

    pub fn view(&self, settings: &Value) -> AnyElement<'static> {
        let content: Vec<AnyElement> = match &self.mode {
            Mode::Gradient(picker) => {
                return picker.view("Override FG Color", colors::level(settings));
            }
            Mode::Numbers(selected) => return view_numbers(settings, *selected),
            Mode::Choosing => view_settings(settings),
            Mode::Padding(input) => view_input(
                "Enter default padding (applied per the Padding Side setting): ",
                input,
            ),
            Mode::Separator(input) => view_input(
                "Enter default separator (placed between widgets, none if empty): ",
                input,
            ),
            Mode::ReplacingSeparators { separator, is_yes } => {
                let warning = "⚠ Warning: Setting a default separator will remove all existing \
                               manual separators from your status lines.";
                vec![
                    element!(Text(content: warning, color: Color::Yellow)).into(),
                    element!(View(margin_top: 1) {
                        MixedText(contents: vec![
                            MixedTextContent::new("New default separator: "),
                            MixedTextContent::new(format!("\"{separator}\"")).color(Color::Cyan),
                        ])
                    })
                    .into(),
                    element!(View(margin_top: 1) { Text(content: "Do you want to continue?") })
                        .into(),
                    element!(View(margin_top: 1) { #(dialog::view_answers(*is_yes)) }).into(),
                ]
            }
        };
        let warning = has_powerline(settings).then(|| {
            let text = "⚠ Some options are disabled while Powerline mode is active";
            element!(View(margin_top: 1) { Text(content: text, color: Color::Yellow) })
        });
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: "Global Overrides", weight: Weight::Bold)
                Text(
                    content: "Configure automatic padding and separators between widgets",
                    weight: Weight::Light,
                )
                #(warning)
                View(margin_top: 1, flex_direction: FlexDirection::Column) {
                    #(content)
                }
            }
        }
        .into()
    }
}

fn has_powerline(settings: &Value) -> bool {
    settings["powerline"]["enabled"] == true
}

fn has_separators(settings: &Value) -> bool {
    let lines = settings["lines"].as_array().into_iter().flatten();
    lines
        .filter_map(Value::as_array)
        .flatten()
        .any(is_separator)
}

fn remove_separators(settings: &mut Value) {
    let lines = settings["lines"].as_array_mut().into_iter().flatten();
    for items in lines.filter_map(Value::as_array_mut) {
        items.retain(|item| !is_separator(item));
    }
}

fn is_separator(item: &Value) -> bool {
    item["type"] == "separator"
}

/// An empty text is none.
fn set_text(settings: &mut Value, key: &str, text: &str) {
    set_own(settings, key, (!text.is_empty()).then(|| text.into()));
}

fn toggle(settings: &mut Value, key: &str) {
    settings[key] = (settings[key] != true).into();
}

/// Goes through no color and the named ones. No color comes after others.
fn cycle_color(settings: &mut Value, key: &str, colors: &[String]) {
    let index = match settings[key].as_str() {
        None => Some(0),
        Some(color) => colors[1..]
            .iter()
            .position(|name| name == color)
            .map(|index| index + 1),
    };
    let next = index.and_then(|index| colors.get(index + 1));
    set_own(settings, key, next.map(|color| color.as_str().into()));
}

fn cycle_global_number_style(settings: &mut Value, kind: &str) {
    if !settings["numberFormat"].is_object() {
        settings["numberFormat"] = json!({});
    }
    let formats = &mut settings["numberFormat"];
    cycle_number_style(formats, kind);
    if *formats == json!({}) {
        set_own(settings, "numberFormat", None);
    }
}

fn view_input(prompt: &str, input: &TextInput) -> Vec<AnyElement<'static>> {
    // In quotes, as spaces are often all of it
    let mut contents = vec![MixedTextContent::new(format!("{prompt}\""))];
    contents.extend(input.view());
    contents.push(MixedTextContent::new("\""));
    let help = "Press Enter to save, ESC to cancel";
    vec![
        element!(MixedText(contents)).into(),
        element!(Text(content: help, weight: Weight::Light)).into(),
    ]
}

fn view_settings(settings: &Value) -> Vec<AnyElement<'static>> {
    let has_powerline = has_powerline(settings);
    let level = colors::level(settings);
    let basic = |text: &str, color| colors::paint(text, color, ColorLevel::Ansi16);
    let switch = |key: &str| match settings[key] == true {
        true => basic("✓ Enabled", "green"),
        false => basic("✗ Disabled", "red"),
    };
    let text = |key: &str| match settings[key].as_str() {
        None | Some("") => basic("(none)", "cyan"),
        Some(text) => basic(&format!("\"{text}\""), "cyan"),
    };
    let color = |key: &str| settings[key].as_str().filter(|color| !color.is_empty());
    let none = || basic("(none)", "brightBlack");
    let foreground = color("overrideForegroundColor").map_or_else(none, |color| {
        colors::paint(&colors::name(color), color, level)
    });
    let background = color("overrideBackgroundColor").map_or_else(none, |color| {
        let style = Style {
            background: Some(color),
            ..Style::default()
        };
        color::apply(&format!(" {} ", colors::name(color)), style, level)
    });
    let numbers = if settings["numberFormat"].is_object() {
        "customized"
    } else {
        "(defaults)"
    };
    let side = match settings["defaultPaddingSide"].as_str() {
        Some("left") => "Left only",
        Some("right") => "Right only",
        _ => "Both",
    };

    // The last is whether it works with Powerline too
    let rows = [
        (
            "Global Bold",
            switch("globalBold"),
            "Press (o) to toggle",
            true,
        ),
        (
            "Minimalist Mode",
            switch("minimalistMode"),
            "Press (m) to toggle",
            true,
        ),
        (
            "Number Formatting",
            basic(numbers, "cyan"),
            "Press (n) to configure per-type",
            true,
        ),
        (
            "Default Padding",
            text("defaultPadding"),
            "Press (p) to edit",
            true,
        ),
        (
            "Padding Side",
            basic(side, "cyan"),
            "Press (d) to cycle",
            true,
        ),
        (
            "Override FG Color",
            foreground,
            "(f) cycle, (g) gradient, (x) clear",
            true,
        ),
        (
            "Override BG Color",
            background,
            "(b) cycle, (c) clear",
            false,
        ),
        (
            "Inherit Colors",
            switch("inheritSeparatorColors"),
            "Press (i) to toggle",
            false,
        ),
        (
            "Default Separator",
            text("defaultSeparator"),
            "Press (s) to edit",
            false,
        ),
    ];
    let rows = rows.into_iter().map(|(label, value, help, has_effect)| {
        let rest = match has_effect || !has_powerline {
            true => format!("{value}\x1b[2m - {help}\x1b[22m"),
            false => format!("\x1b[2m{DISABLED}\x1b[22m"),
        };
        element!(StyledLine(content: format!("{label:>17}: {rest}"))).into()
    });
    let notes = NOTES.map(|note| element!(Text(content: note, weight: Weight::Light)));
    let below = element! {
        View(margin_top: 1, flex_direction: FlexDirection::Column) {
            Text(content: "Press ESC to go back", weight: Weight::Light)
            View(margin_top: 1, flex_direction: FlexDirection::Column) {
                #(notes)
            }
        }
    };
    rows.chain([below.into()]).collect()
}

fn view_numbers(settings: &Value, selected: usize) -> AnyElement<'static> {
    let kinds = NUMBER_KINDS.iter().enumerate().map(|(index, kind)| {
        let style = settings["numberFormat"][*kind]["style"].as_str();
        let style = style.unwrap_or("precise (default)");
        let text = MixedTextContent::new(format!("{kind:>7}: {style}"));
        menu::line(index == selected, menu::CHOICE, vec![text], vec![])
    });
    let notes = [
        "precise = keep trailing zeros (1.0M), compact = trim them (1M / 1.1M), whole = no \
         decimals (1M).",
        "A global style forces that type across every widget. Decimal places are set per-widget \
         or in settings.json.",
    ];
    let notes = notes.map(|note| element!(Text(content: note, weight: Weight::Light)));
    element! {
        View(flex_direction: FlexDirection::Column) {
            Text(content: "Global Number Formatting", weight: Weight::Bold)
            View(margin_top: 1) {
                Text(
                    content: "↑↓ to select a number type, ←→ to cycle its style, ESC to go back",
                    weight: Weight::Light,
                )
            }
            View(margin_top: 1, flex_direction: FlexDirection::Column) {
                #(kinds)
            }
            View(margin_top: 1, flex_direction: FlexDirection::Column) {
                #(notes)
            }
        }
    }
    .into()
}

/// The cases of src/tui/components/__tests__/GlobalOverridesMenu.test.ts, and more.
#[cfg(test)]
mod tests {
    use super::*;
    use KeyCode::*;

    struct Test {
        settings: Value,
        screen: GlobalOverrides,
    }

    impl Test {
        fn new(settings: Value) -> Self {
            let screen = GlobalOverrides::new();
            Test { settings, screen }
        }

        fn press(&mut self, codes: &[KeyCode]) -> &mut Self {
            for code in codes {
                assert!(self.screen.press(*code, &mut self.settings), "{code:?}");
            }
            self
        }

        fn type_in(&mut self, text: &str) -> &mut Self {
            let codes: Vec<_> = text.chars().map(Char).collect();
            self.press(&codes)
        }

        fn view(&self) -> String {
            self.screen.view(&self.settings).to_string()
        }
    }

    #[test]
    fn switches_on_and_off() {
        for (key, name, label) in [
            ('o', "globalBold", "      Global Bold: "),
            ('M', "minimalistMode", "  Minimalist Mode: "),
            ('i', "inheritSeparatorColors", "   Inherit Colors: "),
        ] {
            let mut test = Test::new(json!({}));
            let shows = |test: &Test, value| test.view().contains(&format!("\n{label}{value} - "));
            assert!(shows(&test, "✗ Disabled"), "{}", test.view());
            test.press(&[Char(key)]);
            assert_eq!(test.settings, json!({name: true}));
            assert!(shows(&test, "✓ Enabled"));
            test.press(&[Char(key)]);
            assert_eq!(test.settings, json!({name: false}));
        }
    }

    #[test]
    fn cycles_the_padding_side() {
        let mut test = Test::new(json!({}));
        assert!(test.view().contains("Padding Side: Both - "));
        for (side, label) in [
            ("left", "Left only"),
            ("right", "Right only"),
            ("both", "Both"),
        ] {
            test.press(&[Char('d')]);
            assert_eq!(test.settings, json!({"defaultPaddingSide": side}));
            assert!(test.view().contains(&format!("Padding Side: {label} - ")));
        }
    }

    #[test]
    fn takes_a_padding() {
        let mut test = Test::new(json!({}));
        test.press(&[Char('p')]).type_in(" p").press(&[Enter]);
        assert_eq!(test.settings, json!({"defaultPadding": " p"}));
        assert!(test.view().contains("Default Padding: \" p\" - "));
        test.press(&[Char('p'), Backspace, Esc]);
        assert_eq!(test.settings, json!({"defaultPadding": " p"}));
        test.press(&[Char('p'), Backspace, Backspace, Enter]);
        assert_eq!(test.settings, json!({}));
    }

    #[test]
    fn asks_before_it_removes_separators() {
        let model = json!({"type": "model"});
        let lines = json!([[model, {"type": "separator"}, model], [{"type": "flex-separator"}]]);
        let mut test = Test::new(json!({"lines": lines}));
        test.press(&[Char('s'), Enter, Char('s'), Char('|'), Enter]);
        assert!(test.view().contains("New default separator: \"|\"\n"));
        test.press(&[Esc]);
        assert_eq!(test.settings, json!({"lines": lines}));
        test.press(&[Char('s'), Char('|'), Enter, Enter]);
        let without = json!([[model, model], [{"type": "flex-separator"}]]);
        assert_eq!(
            test.settings,
            json!({"lines": without, "defaultSeparator": "|"})
        );
        // Nothing to remove
        test.press(&[Char('s'), Char(' '), Enter]);
        assert_eq!(test.settings["defaultSeparator"], "| ");
    }

    #[test]
    fn cycles_and_clears_colors() {
        for (cycle, clear, name, first, last) in [
            ('f', 'x', "overrideForegroundColor", "black", "brightWhite"),
            (
                'b',
                'c',
                "overrideBackgroundColor",
                "bgBlack",
                "bgBrightWhite",
            ),
        ] {
            let mut test = Test::new(json!({}));
            test.press(&[Char(cycle)]);
            assert_eq!(test.settings, json!({name: first}));
            test.press(&[Char(clear)]);
            assert_eq!(test.settings, json!({}));
            test.press(&[Char(cycle); 16]);
            assert_eq!(test.settings, json!({name: last}));
            assert!(test.view().contains("Bright White"));
            test.press(&[Char(cycle)]);
            assert_eq!(test.settings, json!({}));
            // One that isn't named
            test.settings[name] = "hex:112233".into();
            assert!(test.view().contains("#112233"));
            test.press(&[Char(cycle)]);
            assert_eq!(test.settings, json!({}));
        }
    }

    #[test]
    fn overrides_the_foreground_with_a_gradient() {
        let mut test = Test::new(json!({}));
        test.press(&[Char('g'), Down, Enter]);
        assert_eq!(
            test.settings,
            json!({"overrideForegroundColor": "gradient:cristal"})
        );
        assert!(test.view().contains(
            "Override FG Color: Gradient: cristal - (f) cycle, (g) gradient, (x) clear\n"
        ));
        test.press(&[Char('g'), Down, Esc]);
        assert_eq!(test.settings["overrideForegroundColor"], "gradient:cristal");
    }

    #[test]
    fn sets_the_number_formats() {
        let mut test = Test::new(json!({"numberFormat": {"cost": {"decimals": 1}}}));
        test.press(&[Char('n'), Right]);
        let kinds = "▶    token: compact\n     speed: precise (default)\n";
        assert!(test.view().contains(kinds), "{}", test.view());
        test.press(&[Up, Left, Left]);
        let formats =
            json!({"token": {"style": "compact"}, "cost": {"style": "whole", "decimals": 1}});
        assert_eq!(test.settings["numberFormat"], formats);
        test.press(&[Left, Down, Left, Left, Esc]);
        assert_eq!(
            test.settings["numberFormat"],
            json!({"cost": {"decimals": 1}})
        );
        assert!(test.view().contains("Number Formatting: customized - "));

        let mut test = Test::new(json!({}));
        test.press(&[Char('n'), Left, Left, Left, Esc]);
        assert_eq!(test.settings, json!({}));
        assert!(test.view().contains("Number Formatting: (defaults) - "));
        assert!(!test.screen.press(Esc, &mut test.settings));
    }

    #[test]
    fn leaves_out_what_powerline_decides() {
        let settings = json!({"powerline": {"enabled": true}, "overrideBackgroundColor": "bgRed"});
        let mut test = Test::new(settings.clone());
        test.press(&["s", "i", "b", "c"].map(|key| Char(key.parse().unwrap())));
        assert_eq!(test.settings, settings);
        assert!(matches!(test.screen.mode, Mode::Choosing));
        let view = test.view();
        assert!(view.contains("⚠ Some options are disabled while Powerline mode is active\n"));
        assert_eq!(view.matches(DISABLED).count(), 3);
    }
}
