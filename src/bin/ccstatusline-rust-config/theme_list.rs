//! Chooses a Powerline theme, whose colors take the place of those of the widgets.

use ccstatusline_rust::themes::{self, Colors};
use iocraft::prelude::*;
use serde_json::Value;

use crate::colors;
use crate::dialog;
use crate::menu::{self, Entry, Row};

/// The one that leaves the widgets their own colors.
pub const CUSTOM: &str = "custom";
/// For who turns on Powerline mode the first time.
pub const DEFAULT: &str = "nord-aurora";

/// What it is called in the settings and here, and a description.
const THEMES: [(&str, &str, &str); 11] = [
    (CUSTOM, "Custom", "Uses individual widget background colors"),
    ("nord", "Nord", "Arctic, north-bluish color palette"),
    (
        "nord-aurora",
        "Nord Aurora",
        "Nord theme with aurora colors",
    ),
    ("monokai", "Monokai", "Dark background with vibrant colors"),
    ("solarized", "Solarized", "Precision colors for readability"),
    ("minimal", "Minimal", "Clean monochrome theme"),
    ("dracula", "Dracula", "Dark theme with purple accents"),
    ("catppuccin", "Catppuccin", "Soothing pastel theme"),
    ("gruvbox", "Gruvbox", "Retro groove color scheme"),
    ("onedark", "One Dark", "Atom-inspired dark theme"),
    (
        "tokyonight",
        "Tokyo Night",
        "Clean, dark theme inspired by Tokyo nightlife",
    ),
];

/// The name of the theme that is set.
pub fn current_name(settings: &Value) -> &str {
    let id = current(settings);
    let theme = THEMES.iter().find(|theme| theme.0 == id);
    theme.map_or(id, |theme| theme.1)
}

fn current(settings: &Value) -> &str {
    let id = settings["powerline"]["theme"].as_str();
    id.filter(|id| !id.is_empty()).unwrap_or(CUSTOM)
}

pub struct ThemeList {
    /// The highlighted theme when the list was opened.
    start: &'static str,
    selected: &'static str,
    /// While it asks whether to copy the colors: the highlighted answer.
    is_copying: Option<bool>,
}

impl ThemeList {
    pub fn new(settings: &Value) -> Self {
        let id = current(settings);
        let theme = THEMES.iter().find(|theme| theme.0 == id);
        let start = theme.map_or(CUSTOM, |theme| theme.0);
        ThemeList {
            start,
            selected: start,
            is_copying: None,
        }
    }

    /// Whether the list stays open.
    pub fn press(&mut self, code: KeyCode, settings: &mut Value) -> bool {
        if let Some(is_yes) = &mut self.is_copying {
            let answer = dialog::answer(is_yes, code);
            if answer.is_some() {
                self.is_copying = None;
            }
            if answer != Some(true) {
                return true;
            }
            if let Some(colors) = themes::get(self.selected, colors::level(settings)) {
                copy_colors(&colors, settings);
            }
            return false;
        }
        match code {
            KeyCode::Esc => return false,
            KeyCode::Enter => {
                self.set(settings);
                return false;
            }
            KeyCode::Char('c' | 'C') if self.selected != CUSTOM => self.is_copying = Some(true),
            _ => self.selected = menu::moved(&rows(self.start), self.selected, code),
        }
        true
    }

    fn set(&self, settings: &mut Value) {
        // One that isn't known stays until another is chosen
        if self.selected != self.start {
            settings["powerline"]["theme"] = self.selected.into();
        }
    }

    /// The settings with the highlighted theme.
    pub fn previewed(&self, settings: &Value) -> Value {
        let mut settings = settings.clone();
        self.set(&mut settings);
        settings
    }

    pub fn view(&self, settings: &Value) -> AnyElement<'static> {
        if let Some(is_yes) = self.is_copying {
            return element! {
                View(flex_direction: FlexDirection::Column) {
                    Text(content: "⚠ Confirm Customization", weight: Weight::Bold, color: Color::Yellow)
                    View(margin_top: 1, flex_direction: FlexDirection::Column) {
                        Text(content: "This will copy the current theme colors to your widgets")
                        Text(content: "and switch to Custom theme mode.")
                        Text(content: "This will overwrite any existing custom colors!", color: Color::Red)
                    }
                    View(margin_top: 1) {
                        Text(content: "Continue?")
                    }
                    View(margin_top: 1) {
                        #(dialog::view_answers(is_yes))
                    }
                }
            }
            .into();
        }
        let can_copy = self.selected != CUSTOM;
        let copy = if can_copy { ", (c)ustomize theme" } else { "" };
        let help = format!("↑↓ navigate, Enter apply{copy}, ESC cancel");
        let note = can_copy.then(|| {
            let text = "Press (c) to customize this theme - copies colors to widgets";
            element!(View(margin_top: 1) { Text(content: text, weight: Weight::Light) })
        });
        let warning = (settings["colorLevel"] == 1).then(|| {
            let text = "⚠ 16 color mode themes have a very limited palette, we recommend \
                        switching color level in Terminal Options";
            element!(View(margin_top: 1) { Text(content: text, color: Color::Yellow) })
        });
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: "Powerline Theme Selection", weight: Weight::Bold)
                Text(content: help, weight: Weight::Light)
                View(margin_top: 1) {
                    #(menu::view(&rows(self.start), self.selected, menu::CHOICE))
                }
                #(note)
                #(warning)
            }
        }
        .into()
    }
}

fn rows(start: &str) -> Vec<Row<&'static str>> {
    let rows = THEMES.iter().map(|(id, name, description)| {
        let entry = Entry::new(*id, *name).described(description);
        let detail = if *id == start { "(original)" } else { "" };
        Some(entry.with_detail(detail.into()))
    });
    rows.collect()
}

/// Gives the widgets the colors that they have with the theme, and no longer uses
/// a theme.
fn copy_colors(colors: &Colors, settings: &mut Value) {
    let powerline = &mut settings["powerline"];
    powerline["theme"] = CUSTOM.into();
    let goes_on = powerline["continueThemeAcrossLines"] == true;
    let mut slot = 0;
    let lines = settings["lines"].as_array_mut().into_iter().flatten();
    for items in lines.filter_map(Value::as_array_mut) {
        if !goes_on {
            slot = 0;
        }
        let mut items = items.iter_mut().peekable();
        while let Some(item) = items.next() {
            if is_separator(item) {
                continue;
            }
            let index = slot % colors.foregrounds.len();
            item["color"] = colors.foregrounds[index].into();
            item["backgroundColor"] = colors.backgrounds[index].into();
            // Merged widgets share a color
            let is_merged = item["merge"] == true || item["merge"].is_string();
            if !is_merged || items.peek().is_none_or(|next| is_separator(next)) {
                slot += 1;
            }
        }
    }
}

fn is_separator(item: &Value) -> bool {
    item["type"] == "separator" || item["type"] == "flex-separator"
}

/// The cases of src/tui/components/__tests__/PowerlineThemeSelector.test.ts, and more.
#[cfg(test)]
mod tests {
    use super::*;
    use KeyCode::*;
    use ccstatusline_rust::color::ColorLevel;
    use ccstatusline_rust::preview;
    use ccstatusline_rust::settings::Settings;
    use serde_json::json;

    fn settings(theme: &str, goes_on: bool) -> Value {
        let text = |text: &str, merge: Value| json!({"type": "custom-text", "customText": text, "merge": merge});
        let no = || json!(false);
        json!({
            "colorLevel": 2,
            "lines": [
                [text("a", json!(true)), text("b", no()), text("c", json!("no-padding")), {"type": "flex-separator"}, text("d", no())],
                [text("e", no()), {"type": "separator"}, text("f", json!(true))],
                [text("g", no())],
            ],
            "powerline": {"enabled": true, "theme": theme, "continueThemeAcrossLines": goes_on},
        })
    }

    #[test]
    fn has_all_themes() {
        for (id, _, _) in &THEMES[1..] {
            assert!(themes::get(id, ColorLevel::Ansi256).is_some(), "{id}");
        }
        assert_eq!(themes::count(), THEMES.len() - 1);
        assert!(THEMES.iter().any(|theme| theme.0 == DEFAULT));
        assert_eq!(current_name(&settings("onedark", false)), "One Dark");
        assert_eq!(current_name(&settings("", false)), "Custom");
        assert_eq!(current_name(&settings("mine", false)), "mine");
    }

    #[test]
    fn previews_and_sets_a_theme() {
        let mut settings = settings("nord", false);
        let original = settings.clone();
        let mut list = ThemeList::new(&settings);
        assert_eq!(list.previewed(&settings), original);
        assert!(list.press(Down, &mut settings));
        assert_eq!(settings, original);
        assert_eq!(
            list.previewed(&settings)["powerline"]["theme"],
            "nord-aurora"
        );
        let view = list.view(&settings).to_string();
        assert!(
            view.contains("   Nord (original)\n▶  Nord Aurora\n"),
            "{view}"
        );
        assert!(!list.press(Esc, &mut settings));
        assert_eq!(settings, original);
        assert!(!list.press(Enter, &mut settings));
        assert_eq!(settings["powerline"]["theme"], "nord-aurora");

        settings["powerline"]["theme"] = "mine".into();
        assert!(!ThemeList::new(&settings).press(Enter, &mut settings));
        assert_eq!(settings["powerline"]["theme"], "mine");
    }

    #[test]
    fn copies_the_colors_that_the_theme_shows() {
        let shown = |settings: &Value| {
            let settings = Settings::from_value(settings.clone()).unwrap();
            preview::lines(&settings, 100)
        };
        for goes_on in [false, true] {
            for level in 1..=3 {
                let mut settings = settings("nord-aurora", goes_on);
                settings["colorLevel"] = level.into();
                let expected = shown(&settings);
                let mut list = ThemeList::new(&settings);
                assert!(list.press(Char('c'), &mut settings));
                assert!(
                    list.view(&settings)
                        .to_string()
                        .contains("Confirm Customization")
                );
                assert!(!list.press(Enter, &mut settings));
                assert_eq!(settings["powerline"]["theme"], "custom");
                assert_eq!(settings["lines"][1][1], json!({"type": "separator"}));
                assert_eq!(shown(&settings), expected, "{goes_on} {level}");
            }
        }
    }

    #[test]
    fn copies_only_after_a_yes() {
        let mut settings = settings("nord", false);
        let original = settings.clone();
        let mut list = ThemeList::new(&settings);
        for code in [Char('c'), Esc, Char('c'), Down, Enter] {
            assert!(list.press(code, &mut settings));
        }
        assert_eq!(settings, original);
        // The theme without colors
        list.press(Up, &mut settings);
        list.press(Char('c'), &mut settings);
        assert_eq!(list.is_copying, None);
    }
}
