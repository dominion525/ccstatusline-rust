//! The screen for how often the status line is refreshed, and how long it keeps
//! what it found out.

use ccstatusline_rust::claude_settings;
use ccstatusline_rust::system::{Invocation, System};
use iocraft::prelude::*;
use serde_json::Value;

use crate::menu::{self, Entry, Row};
use crate::text_input::TextInput;

/// The first version of Claude Code with a refresh interval.
const REFRESHING_VERSION: [u32; 3] = [2, 1, 97];

/// What the screen shows about Claude Code.
pub struct ClaudeCode {
    pub has_refresh_interval: bool,
    pub is_installed: bool,
    /// In seconds, as it is in the settings.
    pub refresh_interval: Option<Value>,
}

impl ClaudeCode {
    pub fn look_up(system: &dyn System) -> Self {
        let line = claude_settings::status_line(system);
        ClaudeCode {
            has_refresh_interval: ClaudeCode::can_refresh(system),
            is_installed: line
                .as_ref()
                .is_some_and(|line| line.command.contains("ccstatusline")),
            refresh_interval: line.and_then(|line| line.refresh_interval),
        }
    }

    /// Whether the installed version takes a refresh interval.
    pub fn can_refresh(system: &dyn System) -> bool {
        version(system) >= Some(REFRESHING_VERSION)
    }

    fn refresh_state(&self) -> String {
        match &self.refresh_interval {
            _ if !self.has_refresh_interval => "(requires Claude Code >=2.1.97)".into(),
            _ if !self.is_installed => "(install first)".into(),
            None => "(not set)".into(),
            Some(interval) => format!("({interval}s)"),
        }
    }
}

fn version(system: &dyn System) -> Option<[u32; 3]> {
    // npm installs a script on Windows, which is found only by its full name
    let programs: &[&str] = match cfg!(windows) {
        true => &["claude", "claude.cmd"],
        false => &["claude"],
    };
    let run = |program: &&str| {
        system.run_bytes(&Invocation {
            // The script starts Node.js by its name
            env: &[("NoDefaultCurrentDirectoryInExePath", "1")],
            ..Invocation::new(program, &["--version"])
        })
    };
    let output = programs.iter().find_map(|program| run(program).ok())?;
    let output = String::from_utf8(output).ok()?;
    // Like `2.1.97 (Claude Code)`
    let mut numbers = output.split_whitespace().next()?.splitn(3, '.');
    let mut number = || {
        let number = numbers.next()?;
        let end = number.find(|c: char| !c.is_ascii_digit());
        number[..end.unwrap_or(number.len())].parse().ok()
    };
    Some([number()?, number()?, number()?])
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Choice {
    RefreshInterval,
    GitCache,
    CommandCache,
    WidthCache,
    Back,
}

/// A time that a setting of ours says something is kept.
struct Cache {
    key: &'static str,
    default: u64,
    max: u64,
    name: &'static str,
    prompt: &'static str,
    notes: [&'static str; 2],
    updated: &'static str,
}

const GIT_CACHE: Cache = Cache {
    key: "gitCacheTtlSeconds",
    default: 5,
    max: 60,
    name: "Git cache TTL",
    prompt: "Enter Git cache TTL in seconds (0-60): ",
    notes: [
        "This affects how quickly git widgets notice unstaged and untracked working-tree changes.",
        "0 disables age-based expiry; cache validity uses .git/HEAD and .git/index mtimes only.",
    ],
    updated: "✓ Git cache TTL updated",
};

const COMMAND_CACHE: Cache = Cache {
    key: "customCommandCacheTtlSeconds",
    default: 0,
    max: 60,
    name: "custom command cache TTL",
    prompt: "Enter custom command cache TTL in seconds (0-60): ",
    notes: [
        "This affects how quickly custom command widgets show new output, and how often they spawn a shell.",
        "0 disables caching; every status line render spawns the command again.",
    ],
    updated: "✓ Custom command cache TTL updated",
};

const WIDTH_CACHE: Cache = Cache {
    key: "terminalWidthCacheTtlSeconds",
    default: 5,
    max: 300,
    name: "Terminal Width cache TTL",
    prompt: "Enter Terminal Width cache TTL in seconds (0-300): ",
    notes: [
        "Only the original ccstatusline uses this, for how long a \"no TTY detected\" result is \
         kept. This port looks for the terminal on each render.",
        "0 disables the cache (always re-probes).",
    ],
    updated: "✓ Terminal Width cache TTL updated",
};

impl Choice {
    fn cache(self) -> Option<&'static Cache> {
        match self {
            Choice::GitCache => Some(&GIT_CACHE),
            Choice::CommandCache => Some(&COMMAND_CACHE),
            Choice::WidthCache => Some(&WIDTH_CACHE),
            Choice::RefreshInterval | Choice::Back => None,
        }
    }
}

impl Cache {
    fn seconds(&self, settings: &Value) -> Value {
        match &settings[self.key] {
            Value::Null => self.default.into(),
            seconds => seconds.clone(),
        }
    }

    /// With what it says instead of zero seconds.
    fn state(&self, settings: &Value, zero: &str) -> String {
        let seconds = self.seconds(settings);
        match seconds.as_f64() {
            Some(0.0) => format!("({zero})"),
            _ => format!("({seconds}s)"),
        }
    }
}

/// What the editor does after a key.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Stay,
    Close,
    /// A setting has changed, which it says with that message.
    Changed(&'static str),
    /// Sets the refresh interval in Claude Code's settings, or removes it.
    SetRefreshInterval(Option<u64>),
}

pub struct StatusLineMenu {
    claude: ClaudeCode,
    selected: Choice,
    /// The number for the highlighted choice while it is edited.
    input: Option<TextInput>,
    /// Why the number can't be used.
    error: Option<String>,
}

impl StatusLineMenu {
    pub fn new(claude: ClaudeCode) -> Self {
        let mut menu = StatusLineMenu {
            claude,
            selected: Choice::RefreshInterval,
            input: None,
            error: None,
        };
        if !menu.can_refresh() {
            menu.selected = Choice::GitCache;
        }
        menu
    }

    fn can_refresh(&self) -> bool {
        self.claude.has_refresh_interval && self.claude.is_installed
    }

    pub fn takes_text(&self) -> bool {
        self.input.is_some()
    }

    pub fn press(&mut self, code: KeyCode, settings: &mut Value) -> Outcome {
        let Some(input) = &mut self.input else {
            match (code, self.selected) {
                (KeyCode::Esc, _) | (KeyCode::Enter, Choice::Back) => return Outcome::Close,
                (KeyCode::Enter, _) => {
                    let current = match self.selected.cache() {
                        Some(cache) => Some(cache.seconds(settings)),
                        None => self.claude.refresh_interval.clone(),
                    };
                    let current = current.map(|seconds| seconds.to_string());
                    self.input = Some(TextInput::new(&current.unwrap_or_default()));
                }
                _ => {
                    let selected = menu::moved(&self.rows(settings), self.selected, code);
                    // It's in the list, but there is nothing to edit
                    if selected != Choice::RefreshInterval || self.can_refresh() {
                        self.selected = selected;
                    } else {
                        self.selected = menu::moved(&self.rows(settings), selected, code);
                    }
                }
            }
            return Outcome::Stay;
        };
        let max = self.selected.cache().map_or(60, |cache| cache.max);
        match code {
            KeyCode::Esc => {
                self.input = None;
                self.error = None;
            }
            KeyCode::Enter => {
                let text = input.text();
                let Some(cache) = self.selected.cache() else {
                    if text.is_empty() {
                        return Outcome::SetRefreshInterval(None);
                    }
                    match checked(&text, "interval", 1, max) {
                        Ok(seconds) => return Outcome::SetRefreshInterval(Some(seconds)),
                        Err(error) => self.error = Some(error),
                    }
                    return Outcome::Stay;
                };
                match checked(&text, cache.name, 0, max) {
                    Ok(seconds) => {
                        settings[cache.key] = seconds.into();
                        return Outcome::Changed(cache.updated);
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            KeyCode::Char(c)
                if !c.is_ascii_digit() || input.text().len() >= max.to_string().len() => {}
            _ => {
                input.press(code);
                self.error = None;
            }
        }
        Outcome::Stay
    }

    fn rows(&self, settings: &Value) -> [Row<Choice>; 6] {
        let refresh_help = if self.claude.has_refresh_interval {
            "How often Claude Code refreshes the status line by re-running the command. Enter \
             value in seconds (1-60), or leave empty to remove."
        } else {
            "This setting requires Claude Code version 2.1.97 or later. Please update Claude Code \
             to use this feature."
        };
        [
            Some(
                Entry::new(Choice::RefreshInterval, "🔄 Refresh Interval")
                    .with_detail(self.claude.refresh_state())
                    .described(refresh_help),
            ),
            Some(
                Entry::new(Choice::GitCache, "🧮 Git Cache TTL")
                    .with_detail(GIT_CACHE.state(settings, "mtime only"))
                    .described(
                        "How long git widget subprocess output can be reused while .git/HEAD and \
                         .git/index are unchanged. Enter 0-60 seconds;\n0 disables age-based \
                         expiry, so cached output is reused until those git metadata mtimes change.",
                    ),
            ),
            Some(
                Entry::new(Choice::CommandCache, "🔧 Custom Command Cache TTL")
                    .with_detail(COMMAND_CACHE.state(settings, "disabled"))
                    .described(
                        "How long custom command output is reused before the command runs again. \
                         Enter 0-60 seconds;\n0 disables caching, so every status line render \
                         spawns the command.",
                    ),
            ),
            Some(
                Entry::new(Choice::WidthCache, "📐 Terminal Width Cache TTL")
                    .with_detail(WIDTH_CACHE.state(settings, "disabled"))
                    .described(
                        "How long the original ccstatusline trusts a cached \"no TTY detected\" \
                         result before re-probing the terminal width. Enter 0-300 seconds;\nThis \
                         port looks for the terminal on each render, so it has no effect here.",
                    ),
            ),
            None,
            Some(Entry::new(Choice::Back, "← Back")),
        ]
    }

    pub fn view(&self, settings: &Value) -> AnyElement<'static> {
        let content: Vec<AnyElement> = match &self.input {
            None => vec![menu::view(
                &self.rows(settings),
                self.selected,
                menu::CHOICE,
            )],
            Some(input) => {
                let (prompt, notes, help) = match self.selected.cache() {
                    Some(cache) => (
                        cache.prompt,
                        &cache.notes[..],
                        "Press Enter to confirm, ESC to cancel.",
                    ),
                    None => (
                        "Enter refresh interval in seconds (1-60): ",
                        &["This is saved to Claude Code's settings right away."][..],
                        "Press Enter to confirm, ESC to cancel. Leave empty to remove.",
                    ),
                };
                let mut contents = vec![MixedTextContent::new(prompt)];
                contents.extend(input.view());
                let light = |text: &str| {
                    element!(Text(content: text.to_owned(), weight: Weight::Light)).into()
                };
                let error = self
                    .error
                    .as_ref()
                    .map(|error| element!(Text(content: error.clone(), color: Color::Red)).into());
                let mut view = vec![element!(MixedText(contents)).into()];
                view.extend(error);
                view.push(element!(Text(content: " ")).into());
                view.extend(notes.iter().map(|note| light(note)));
                view.push(light(help));
                view
            }
        };
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: "Configure Status Line", weight: Weight::Bold)
                Text(content: "Configure Claude Code status line settings")
                View(margin_top: 1, flex_direction: FlexDirection::Column) {
                    #(content)
                }
            }
        }
        .into()
    }
}

/// The number, or why it can't be used.
fn checked(text: &str, name: &str, min: u64, max: u64) -> Result<u64, String> {
    match text.parse::<u64>() {
        Err(_) => Err("Please enter a valid number".into()),
        Ok(seconds) if seconds < min => {
            Err(format!("Minimum {name} is {min}s (you entered {seconds}s)"))
        }
        Ok(seconds) if seconds > max => {
            Err(format!("Maximum {name} is {max}s (you entered {seconds}s)"))
        }
        Ok(seconds) => Ok(seconds),
    }
}

/// The cases of src/tui/components/__tests__/RefreshIntervalMenu.test.ts, and more.
#[cfg(test)]
mod tests {
    use super::*;
    use KeyCode::*;
    use serde_json::json;

    fn installed(refresh_interval: Option<u64>) -> ClaudeCode {
        ClaudeCode {
            has_refresh_interval: true,
            is_installed: true,
            refresh_interval: refresh_interval.map(Value::from),
        }
    }

    /// What comes of replacing the number with that text.
    fn entered(menu: &mut StatusLineMenu, text: &str, settings: &mut Value) -> Outcome {
        assert_eq!(menu.press(Enter, settings), Outcome::Stay);
        for code in [Backspace; 4].into_iter().chain(text.chars().map(Char)) {
            assert_eq!(menu.press(code, settings), Outcome::Stay);
        }
        menu.press(Enter, settings)
    }

    #[test]
    fn sets_the_refresh_interval() {
        let set = |text: &str| {
            let mut settings = json!({});
            let mut menu = StatusLineMenu::new(installed(Some(10)));
            let outcome = entered(&mut menu, text, &mut settings);
            assert_eq!(settings, json!({}));
            (outcome, menu.error.unwrap_or_default())
        };
        for (text, seconds) in [
            ("", None),
            ("1", Some(1)),
            ("60", Some(60)),
            ("300", Some(30)),
        ] {
            assert_eq!(set(text).0, Outcome::SetRefreshInterval(seconds), "{text}");
        }
        for (text, error) in [
            ("0", "Minimum interval is 1s (you entered 0s)"),
            ("61", "Maximum interval is 60s (you entered 61s)"),
        ] {
            assert_eq!(set(text), (Outcome::Stay, error.into()));
        }
    }

    #[test]
    fn sets_the_caches() {
        for (steps, key, updated, max) in [
            (1, "gitCacheTtlSeconds", "✓ Git cache TTL updated", 60),
            (
                2,
                "customCommandCacheTtlSeconds",
                "✓ Custom command cache TTL updated",
                60,
            ),
            (
                3,
                "terminalWidthCacheTtlSeconds",
                "✓ Terminal Width cache TTL updated",
                300,
            ),
        ] {
            let mut settings = json!({});
            let mut menu = StatusLineMenu::new(installed(None));
            for _ in 0..steps {
                menu.press(Down, &mut settings);
            }
            for (text, error) in [
                (String::new(), "Please enter a valid number".to_owned()),
                (
                    (max + 1).to_string(),
                    format!("is {max}s (you entered {}s)\n", max + 1),
                ),
            ] {
                assert_eq!(entered(&mut menu, &text, &mut settings), Outcome::Stay);
                assert!(menu.view(&settings).to_string().contains(&error));
                // Gone with the next digit, and the same choice after Escape
                menu.press(Backspace, &mut settings);
                assert_eq!(menu.error, None);
                menu.press(Esc, &mut settings);
            }
            assert_eq!(settings, json!({}));
            for seconds in [0, max] {
                let outcome = entered(&mut menu, &seconds.to_string(), &mut settings);
                assert_eq!(outcome, Outcome::Changed(updated));
                assert_eq!(settings, json!({key: seconds}));
                menu.input = None;
            }
        }
    }

    #[test]
    fn shows_what_is_set() {
        let states = |claude, settings: &Value| {
            let view = StatusLineMenu::new(claude).view(settings).to_string();
            let lines = view.lines().filter(|line| line.ends_with(')'));
            let states = lines.filter_map(|line| Some(line[line.find('(')?..].to_owned()));
            states.collect::<Vec<_>>()
        };
        let none = json!({});
        let defaults = ["(5s)", "(disabled)", "(5s)"];
        let with = |refresh: &str| {
            let states = [refresh].into_iter().chain(defaults);
            states.map(str::to_owned).collect::<Vec<_>>()
        };
        assert_eq!(states(installed(None), &none), with("(not set)"));
        assert_eq!(states(installed(Some(10)), &none), with("(10s)"));
        let mut claude = installed(Some(10));
        claude.is_installed = false;
        assert_eq!(states(claude, &none), with("(install first)"));
        let mut claude = installed(None);
        claude.has_refresh_interval = false;
        assert_eq!(
            states(claude, &none),
            with("(requires Claude Code >=2.1.97)")
        );
        let settings = json!({"gitCacheTtlSeconds": 0, "customCommandCacheTtlSeconds": 9, "terminalWidthCacheTtlSeconds": 0});
        let expected = ["(1s)", "(mtime only)", "(9s)", "(disabled)"];
        assert_eq!(states(installed(Some(1)), &settings), expected);
    }

    #[test]
    fn passes_over_a_refresh_interval_that_cannot_be_set() {
        let mut claude = installed(None);
        claude.is_installed = false;
        let mut settings = json!({});
        let mut menu = StatusLineMenu::new(claude);
        assert_eq!(menu.selected, Choice::GitCache);
        menu.press(Up, &mut settings);
        assert_eq!(menu.selected, Choice::Back);
        menu.press(Down, &mut settings);
        assert_eq!(menu.selected, Choice::GitCache);
        menu.press(Up, &mut settings);
        assert_eq!(menu.press(Enter, &mut settings), Outcome::Close);
        assert_eq!(menu.press(Esc, &mut settings), Outcome::Close);
    }
}
