//! The screen for Powerline mode.

use ccstatusline_rust::system::System;
use iocraft::prelude::*;
use serde_json::Value;

use crate::dialog;
use crate::fonts;
use crate::menu::{self, Entry, Row};
use crate::separator_list::{Kind, SeparatorList};
use crate::theme_list::{self, ThemeList};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Choice {
    Glyphs(Kind),
    Themes,
    Back,
}

enum Mode {
    Choosing,
    /// It asks whether to turn Powerline mode on, as it hides separators.
    Enabling {
        is_yes: bool,
    },
    /// It asks whether to install fonts.
    AskingForFonts {
        is_yes: bool,
    },
    InstallingFonts,
    /// With what to tell about it.
    InstalledFonts(Result<String, String>),
    Glyphs(SeparatorList),
    Themes(ThemeList),
}

pub struct PowerlineSetup {
    selected: Choice,
    mode: Mode,
    has_fonts: bool,
    is_macos: bool,
}

impl PowerlineSetup {
    pub fn new(settings: &Value, system: &dyn System) -> Self {
        PowerlineSetup {
            selected: first_choice(settings),
            mode: Mode::Choosing,
            has_fonts: fonts::are_installed(system),
            is_macos: system.is_macos(),
        }
    }

    pub fn is_installing_fonts(&self) -> bool {
        matches!(self.mode, Mode::InstallingFonts)
    }

    pub fn finish_font_install(&mut self, result: Result<String, String>) {
        self.has_fonts |= result.is_ok();
        self.mode = Mode::InstalledFonts(result);
    }

    /// Whether the screen stays open.
    pub fn press(&mut self, code: KeyCode, settings: &mut Value) -> bool {
        let stays = match &mut self.mode {
            Mode::Choosing => return self.press_while_choosing(code, settings),
            Mode::Glyphs(list) => list.press(code, settings),
            Mode::Themes(list) => list.press(code, settings),
            Mode::InstallingFonts => true,
            Mode::InstalledFonts(_) => false,
            Mode::AskingForFonts { is_yes } => {
                let answer = dialog::answer(is_yes, code);
                if answer == Some(true) {
                    self.mode = Mode::InstallingFonts;
                    return true;
                }
                answer.is_none()
            }
            Mode::Enabling { is_yes } => {
                let answer = dialog::answer(is_yes, code);
                if answer == Some(true) {
                    self.enable(settings);
                }
                answer.is_none()
            }
        };
        if !stays {
            self.mode = Mode::Choosing;
        }
        true
    }

    pub fn takes_text(&self) -> bool {
        matches!(&self.mode, Mode::Glyphs(list) if list.takes_text())
    }

    fn press_while_choosing(&mut self, code: KeyCode, settings: &mut Value) -> bool {
        let is_enabled = is_enabled(settings);
        let key = match code {
            KeyCode::Char(c) => c.to_ascii_lowercase(),
            _ => ' ',
        };
        match (code, self.selected) {
            (KeyCode::Esc, _) | (KeyCode::Enter, Choice::Back) => return false,
            (KeyCode::Enter, Choice::Glyphs(kind)) => {
                self.mode = Mode::Glyphs(SeparatorList::new(kind));
            }
            (KeyCode::Enter, Choice::Themes) => self.mode = Mode::Themes(ThemeList::new(settings)),
            _ if key == 't' && is_enabled => {
                settings["powerline"]["enabled"] = false.into();
                self.selected = first_choice(settings);
            }
            _ if key == 't' && has_separators(settings) => {
                self.mode = Mode::Enabling { is_yes: true };
            }
            _ if key == 't' => self.enable(settings),
            _ if key == 'i' => self.mode = Mode::AskingForFonts { is_yes: true },
            _ if key == 'a' && is_enabled => toggle(settings, "autoAlign"),
            _ if key == 'c' && is_enabled => toggle(settings, "continueThemeAcrossLines"),
            _ => self.selected = menu::moved(&rows(settings), self.selected, code),
        }
        true
    }

    fn enable(&mut self, settings: &mut Value) {
        let powerline = &mut settings["powerline"];
        powerline["enabled"] = true.into();
        if powerline["theme"].as_str().is_none_or(str::is_empty) {
            powerline["theme"] = theme_list::DEFAULT.into();
        }
        settings["defaultPadding"] = " ".into();
        self.selected = first_choice(settings);
    }

    /// The settings with the highlighted theme.
    pub fn previewed(&self, settings: &Value) -> Option<Value> {
        match &self.mode {
            Mode::Themes(list) => Some(list.previewed(settings)),
            _ => None,
        }
    }

    pub fn view(&self, settings: &Value) -> AnyElement<'static> {
        let content = match &self.mode {
            Mode::Glyphs(list) => return list.view(settings),
            Mode::Themes(list) => return list.view(settings),
            Mode::AskingForFonts { is_yes } => {
                return view_asking_for_fonts(*is_yes, self.is_macos);
            }
            Mode::InstallingFonts => {
                let text = "Installing Powerline fonts... This may take a moment.";
                return element!(Text(content: text, color: Color::Yellow)).into();
            }
            Mode::InstalledFonts(result) => return view_installed_fonts(result),
            Mode::Enabling { is_yes } => view_enabling(*is_yes),
            Mode::Choosing => self.view_settings(settings),
        };
        let mut title = vec![MixedTextContent::new("Powerline Setup").weight(Weight::Bold)];
        let foreground = settings["overrideForegroundColor"].as_str();
        if foreground.is_some_and(|color| !["", "none"].contains(&color)) {
            let warning = ".  ⚠ Global override for FG active";
            title.push(MixedTextContent::new(warning).color(Color::Yellow));
        }
        element! {
            View(flex_direction: FlexDirection::Column) {
                MixedText(contents: title)
                #(content)
            }
        }
        .into()
    }

    fn view_settings(&self, settings: &Value) -> Vec<AnyElement<'static>> {
        let powerline = &settings["powerline"];
        let switch = |label: &str, key: &str, letter: char| {
            let (state, color) = match powerline[key] == true {
                true => ("✓ Enabled  ", Color::Green),
                false => ("✗ Disabled ", Color::Red),
            };
            let help = format!(" - Press ({letter}) to toggle");
            let contents = vec![
                MixedTextContent::new(format!("{label:>15}: ")),
                MixedTextContent::new(state).color(color),
                MixedTextContent::new(help).weight(Weight::Light),
            ];
            element!(MixedText(contents)).into()
        };
        let (state, color, help) = match self.has_fonts {
            true => (
                "✓ Installed",
                Color::Green,
                " - Ensure fonts are active in your terminal",
            ),
            false => (
                "✗ Not Installed",
                Color::Yellow,
                " - Press (i) to install Powerline fonts",
            ),
        };
        let fonts = vec![
            MixedTextContent::new(format!("{:>15}: ", "Font Status")),
            MixedTextContent::new(state).color(color),
            MixedTextContent::new(help).weight(Weight::Light),
        ];
        let mut view = vec![
            element!(MixedText(contents: fonts)).into(),
            switch("Powerline Mode", "enabled", 't'),
        ];

        let notes = if is_enabled(settings) {
            view.push(switch("Align Widgets", "autoAlign", 'a'));
            view.push(switch("Continue Theme", "continueThemeAcrossLines", 'c'));
            "Powerline mode uses its own separator system\n\
             Continue Theme keeps the Powerline color sequence running across lines"
        } else {
            "Enable Powerline mode to configure separators, caps, and themes."
        };
        view.push(
            element!(View(margin_top: 1) { Text(content: notes, weight: Weight::Light) }).into(),
        );
        let list = menu::view(&rows(settings), self.selected, menu::CHOICE);
        view.push(element!(View(margin_top: 1) { #(list) }).into());
        view
    }
}

fn is_enabled(settings: &Value) -> bool {
    settings["powerline"]["enabled"] == true
}

fn has_separators(settings: &Value) -> bool {
    let lines = settings["lines"].as_array().into_iter().flatten();
    let mut items = lines.filter_map(Value::as_array).flatten();
    items.any(|item| item["type"] == "separator")
}

fn toggle(settings: &mut Value, key: &str) {
    let value = &mut settings["powerline"][key];
    *value = (*value != true).into();
}

fn first_choice(settings: &Value) -> Choice {
    if is_enabled(settings) {
        Choice::Glyphs(Kind::Separator)
    } else {
        Choice::Back
    }
}

/// Only the way back while Powerline mode is off.
fn rows(settings: &Value) -> Vec<Row<Choice>> {
    let back = Some(Entry::new(Choice::Back, "← Back"));
    if !is_enabled(settings) {
        return vec![back];
    }
    let entry = |value, label, detail: &str, description| {
        let entry = Entry::new(value, format!("{label:<11}")).described(description);
        Some(entry.with_detail(format!("({detail})")))
    };
    let glyphs = |kind: Kind, label, description| {
        entry(
            Choice::Glyphs(kind),
            label,
            &kind.summary(settings),
            description,
        )
    };
    vec![
        glyphs(
            Kind::Separator,
            "Separator",
            "Choose the glyph used between powerline segments.",
        ),
        glyphs(
            Kind::StartCap,
            "Start Cap",
            "Configure the cap glyph that appears at the start of each powerline line.",
        ),
        glyphs(
            Kind::EndCap,
            "End Cap",
            "Configure the cap glyph that appears at the end of each powerline line.",
        ),
        entry(
            Choice::Themes,
            "Themes",
            theme_list::current_name(settings),
            "Preview built-in powerline themes or copy a theme into custom widget colors.",
        ),
        None,
        back,
    ]
}

fn view_asking_for_fonts(is_yes: bool, is_macos: bool) -> AnyElement<'static> {
    let mut steps = format!(
        "• Clone fonts from {}\n• Copy all of them to ~/{}\n",
        fonts::URL,
        fonts::directory(is_macos)
    );
    if fonts::has_font_cache(is_macos) {
        steps += "• Run fc-cache to update the font cache\n";
    }
    steps += "• Clean up temporary files";
    let section = |title: &str, color: Option<Color>, text: &str| -> AnyElement {
        element! {
            View(margin_top: 1, flex_direction: FlexDirection::Column) {
                Text(content: title, weight: Weight::Bold, color)
                Text(content: text, weight: Weight::Light)
            }
        }
        .into()
    };
    element! {
        View(flex_direction: FlexDirection::Column) {
            Text(content: "Font Installation", weight: Weight::Bold, color: Color::Cyan)
            #(section("What will happen:", None, &steps))
            #(section(
                "Requirements:",
                Some(Color::Yellow),
                "Git installed, Internet connection, Write permissions",
            ))
            #(section(
                "After install:",
                Some(Color::Green),
                "• Restart terminal\n• Select a Powerline font\n  (e.g. \"Meslo LG S for Powerline\")",
            ))
            View(margin_top: 1) {
                Text(content: "Proceed?")
            }
            View(margin_top: 1) {
                #(dialog::view_answers(is_yes))
            }
        }
    }
    .into()
}

fn view_installed_fonts(result: &Result<String, String>) -> AnyElement<'static> {
    let (message, color) = match result {
        Ok(message) => (message, Color::Green),
        Err(message) => (message, Color::Red),
    };
    element! {
        View(flex_direction: FlexDirection::Column) {
            Text(content: message, color)
            View(margin_top: 1) {
                Text(content: "Press any key to continue...", weight: Weight::Light)
            }
        }
    }
    .into()
}

fn view_enabling(is_yes: bool) -> Vec<AnyElement<'static>> {
    let warning = "⚠ Powerline mode uses its own separator system.";
    let note = "Your existing manual separators will stay in this configuration but won't be \
                shown while Powerline is enabled.";
    vec![
        element!(View(margin_top: 1) { Text(content: warning, color: Color::Yellow) }).into(),
        element!(Text(content: note, weight: Weight::Light)).into(),
        element!(View(margin_top: 1) { Text(content: "Do you want to continue?") }).into(),
        element!(View(margin_top: 1) { #(dialog::view_answers(is_yes)) }).into(),
    ]
}

/// The cases of src/tui/components/__tests__/PowerlineSetup.test.ts, and more.
#[cfg(test)]
mod tests {
    use super::*;
    use KeyCode::*;
    use serde_json::json;

    fn open(settings: &Value) -> PowerlineSetup {
        PowerlineSetup {
            selected: first_choice(settings),
            mode: Mode::Choosing,
            has_fonts: false,
            is_macos: false,
        }
    }

    #[test]
    fn installs_fonts() {
        let mut settings = json!({});
        let mut screen = open(&settings);
        let view = |screen: &PowerlineSetup| screen.view(&json!({})).to_string();
        assert!(view(&screen).contains("    Font Status: ✗ Not Installed - Press (i)"));
        press(&mut screen, &mut settings, &[Char('i')]);
        let steps = match cfg!(windows) {
            true => "~/AppData/Local/Microsoft/Windows/Fonts\n• Clean up",
            false => "~/.local/share/fonts\n• Run fc-cache",
        };
        assert!(view(&screen).contains(&format!("• Copy all of them to {steps}")));
        press(&mut screen, &mut settings, &[Esc]);
        assert!(matches!(screen.mode, Mode::Choosing));
        press(&mut screen, &mut settings, &[Char('I'), Enter, Esc]);
        assert!(screen.is_installing_fonts());
        screen.finish_font_install(Err("No network".into()));
        assert!(view(&screen).starts_with("No network\n"));
        press(&mut screen, &mut settings, &[Char('t')]);
        assert!(view(&screen).contains("✗ Not Installed"));
        screen.finish_font_install(Ok("Done".into()));
        press(&mut screen, &mut settings, &[Enter]);
        assert!(view(&screen).contains("✓ Installed"));
        assert_eq!(settings, json!({}));
    }

    fn press(screen: &mut PowerlineSetup, settings: &mut Value, codes: &[KeyCode]) {
        for code in codes {
            assert!(screen.press(*code, settings), "{code:?}");
        }
    }

    #[test]
    fn turns_powerline_on_and_off() {
        let mut settings = json!({"lines": [[{"type": "model"}]], "powerline": {"enabled": false}});
        let mut screen = open(&settings);
        // Not while it is off
        press(&mut screen, &mut settings, &[Char('a'), Char('c'), Down]);
        assert_eq!(settings["powerline"], json!({"enabled": false}));
        assert!(screen.view(&settings).to_string().ends_with("▶  ← Back\n"));
        press(&mut screen, &mut settings, &[Char('t')]);
        let powerline = json!({"enabled": true, "theme": "nord-aurora"});
        assert_eq!(settings["powerline"], powerline);
        assert_eq!(settings["defaultPadding"], " ");
        assert_eq!(screen.selected, Choice::Glyphs(Kind::Separator));
        press(&mut screen, &mut settings, &[Char('T')]);
        assert_eq!(settings["powerline"]["enabled"], false);
        assert!(!screen.press(Enter, &mut settings));
        settings["powerline"]["theme"] = "custom".into();
        press(&mut screen, &mut settings, &[Char('t')]);
        assert_eq!(settings["powerline"]["theme"], "custom");
    }

    #[test]
    fn asks_before_it_hides_separators() {
        let mut settings = json!({"lines": [[{"type": "separator"}]]});
        let original = settings.clone();
        let mut screen = open(&settings);
        press(&mut screen, &mut settings, &[Char('t')]);
        assert!(
            screen
                .view(&settings)
                .to_string()
                .contains("won't be shown while Powerline")
        );
        press(&mut screen, &mut settings, &[Esc]);
        assert_eq!(settings, original);
        press(&mut screen, &mut settings, &[Char('t'), Enter]);
        assert_eq!(settings["powerline"]["enabled"], true);
        assert_eq!(settings["lines"], original["lines"]);
    }

    #[test]
    fn switches_the_options() {
        let mut settings =
            json!({"powerline": {"enabled": true}, "overrideForegroundColor": "red"});
        let mut screen = open(&settings);
        press(&mut screen, &mut settings, &[Char('a'), Char('C')]);
        assert_eq!(settings["powerline"]["autoAlign"], true);
        assert_eq!(settings["powerline"]["continueThemeAcrossLines"], true);
        let view = screen.view(&settings).to_string();
        assert!(view.starts_with("Powerline Setup.  ⚠ Global override for FG active\n"));
        assert!(view.contains("\n  Align Widgets: ✓ Enabled   - Press (a) to toggle\n"));
        press(&mut screen, &mut settings, &[Char('a')]);
        assert_eq!(settings["powerline"]["autoAlign"], false);
        assert!(!screen.press(Esc, &mut settings));
    }

    #[test]
    fn opens_the_lists() {
        let powerline = json!({"enabled": true, "separators": ["\u{e0b0}"], "startCaps": [], "endCaps": [], "theme": "nord"});
        let mut settings = json!({"lines": [[]], "powerline": powerline});
        let mut screen = open(&settings);
        press(
            &mut screen,
            &mut settings,
            &[Enter, Right, Esc, Down, Enter, Char('a'), Esc],
        );
        press(
            &mut screen,
            &mut settings,
            &[Down, Enter, Char('a'), Esc, Down, Enter, Down],
        );
        assert_eq!(settings["powerline"]["theme"], "nord");
        let previewed = screen.previewed(&settings).unwrap();
        assert_eq!(previewed["powerline"]["theme"], "nord-aurora");
        press(&mut screen, &mut settings, &[Enter]);
        assert_eq!(screen.previewed(&settings), None);
        let view = screen.view(&settings).to_string();
        let rows = "   Separator   (\u{e0b2} - Triangle Left)\n   \
                    Start Cap   (\u{e0b2} - Triangle)\n   \
                    End Cap     (\u{e0b0} - Triangle)\n\
                    ▶  Themes      (Nord Aurora)\n";
        assert!(view.contains(rows), "{view}");
    }
}
