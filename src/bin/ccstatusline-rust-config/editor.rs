//! The settings being edited, and what each key does to them. Drawn by app.rs.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ccstatusline_rust::claude_hooks::{self, Synced};
use ccstatusline_rust::claude_settings;
use ccstatusline_rust::installation;
use ccstatusline_rust::settings_file::transfer::{self, Import};
use ccstatusline_rust::settings_file::{self, Editable, Problem};
use ccstatusline_rust::system::{Invocation, RunError, System};
use iocraft::prelude::*;
use serde_json::Value;

use crate::color_menu::ColorMenu;
use crate::dialog::{self, Notice, Question};
use crate::global_overrides::GlobalOverrides;
use crate::import_preview::{self, ImportPreview};
use crate::items::ItemList;
use crate::lines::{self, LineList, Purpose};
use crate::main_menu;
use crate::menu;
use crate::path_prompt::{self, PathPrompt};
use crate::powerline_setup::PowerlineSetup;
use crate::status_line_menu::{self, ClaudeCode, StatusLineMenu};
use crate::terminal_options::TerminalOptions;

const GITHUB_URL: &str = "https://github.com/dominion525/ccstatusline-rust";

/// How long a message in the title line stays.
pub const FLASH_DURATION: Duration = Duration::from_secs(2);

pub struct Editor {
    pub path: PathBuf,
    pub settings: Value,
    /// The settings as they were last read or saved.
    saved: Value,
    pub problem: Option<Problem>,
    pub screen: Screen,
    /// The highlighted choice of the main menu.
    pub main_choice: main_menu::Choice,
    /// The line that was last highlighted.
    line: usize,
    pub flash: Option<Flash>,
    pub should_exit: bool,
    /// Of the terminal as it was last drawn.
    pub size: import_preview::Size,
    /// Whether Claude Code's status line is ours.
    pub is_installed: bool,
    /// The one that prints the status line, if it was found.
    program: Option<PathBuf>,
    pub system: &'static dyn System,
}

pub enum Screen {
    Main,
    Lines(LineList),
    Items(ItemList),
    Colors(ColorMenu),
    Powerline(PowerlineSetup),
    TerminalOptions(TerminalOptions),
    GlobalOverrides(GlobalOverrides),
    StatusLine(StatusLineMenu),
    Path(PathPrompt),
    ImportPreview(ImportPreview),
    /// With the screen it returns to.
    Question(Question<Action>, Box<Screen>),
    Notice(Notice, Box<Screen>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Replaces the file that can't be used.
    Save {
        then_exit: bool,
    },
    OpenGithub,
    Install,
    Uninstall,
    /// Over a file that exists.
    Export(PathBuf),
}

/// A message in the title line.
pub struct Flash {
    pub text: String,
    pub color: Color,
    pub shown_at: Instant,
}

impl Editor {
    pub fn new(path: PathBuf, editable: Editable, system: &'static dyn System) -> Self {
        Editor {
            path,
            saved: editable.settings.clone(),
            settings: editable.settings,
            problem: editable.problem,
            screen: Screen::Main,
            main_choice: main_menu::Choice::Lines,
            line: 0,
            flash: None,
            should_exit: false,
            size: (80, 24),
            is_installed: is_installed(system),
            program: find_program(system),
            system,
        }
    }

    pub fn has_changes(&self) -> bool {
        self.settings != self.saved
    }

    /// Whether it isn't the file that the status line uses by default.
    pub fn has_custom_path(&self) -> bool {
        let home = self.system.home_dir();
        home.is_none_or(|home| self.path != settings_file::default_path(&home))
    }

    /// The settings with what is highlighted but not chosen yet.
    pub fn previewed(&self) -> Option<Value> {
        match &self.screen {
            Screen::Items(screen) => screen.previewed(&self.settings),
            Screen::Colors(screen) => screen.previewed(&self.settings),
            Screen::Powerline(screen) => screen.previewed(&self.settings),
            Screen::ImportPreview(screen) => Some(screen.applied(&self.settings)),
            _ => None,
        }
    }

    pub fn press(&mut self, key: &KeyEvent) {
        if self.is_installing_fonts() {
            return;
        }
        let is_character = matches!(key.code, KeyCode::Char(_));
        let has_control = key.modifiers.contains(KeyModifiers::CONTROL);
        // In a text, these are the same
        let code = match key.code {
            KeyCode::Left if has_control => KeyCode::Home,
            KeyCode::Right if has_control => KeyCode::End,
            code => code,
        };
        if key.modifiers.contains(KeyModifiers::ALT) && is_character {
            return;
        }
        if has_control && code == key.code {
            let is_question = matches!(self.screen, Screen::Question(..));
            if key.code == KeyCode::Char('s') && !is_question {
                // It would look as if that was saved too
                if self
                    .previewed()
                    .is_some_and(|settings| settings != self.settings)
                {
                    let text = "✗ Not saved: apply or cancel what is previewed first";
                    self.flash(text, Color::Yellow);
                } else {
                    self.save(false);
                }
            }
            return;
        }
        match &mut self.screen {
            Screen::Main => self.press_in_main_menu(code),
            Screen::Lines(screen) => {
                let outcome = screen.press(code, &mut self.settings);
                if let Some(line) = screen.line() {
                    self.line = line;
                }
                match outcome {
                    lines::Outcome::Stay => {}
                    lines::Outcome::Close => self.screen = Screen::Main,
                    lines::Outcome::Open(line) => {
                        self.screen = match screen.purpose {
                            Purpose::Items => Screen::Items(ItemList::new(line)),
                            Purpose::Colors => Screen::Colors(ColorMenu::new(line, &self.settings)),
                        };
                    }
                }
            }
            Screen::Items(screen) => {
                if !screen.press(code, &mut self.settings) {
                    self.open_lines(Purpose::Items);
                }
            }
            Screen::Colors(screen) => {
                if !screen.press(code, &mut self.settings) {
                    self.open_lines(Purpose::Colors);
                }
            }
            Screen::Powerline(screen) => {
                if !screen.press(code, &mut self.settings) {
                    self.screen = Screen::Main;
                }
            }
            Screen::TerminalOptions(screen) => {
                if !screen.press(code, &mut self.settings) {
                    self.screen = Screen::Main;
                }
            }
            Screen::GlobalOverrides(screen) => {
                if !screen.press(code, &mut self.settings) {
                    self.screen = Screen::Main;
                }
            }
            Screen::StatusLine(screen) => {
                match screen.press(code, &mut self.settings) {
                    status_line_menu::Outcome::Stay => return,
                    status_line_menu::Outcome::Close => {}
                    status_line_menu::Outcome::Changed(message) => {
                        self.flash(message, Color::Green);
                    }
                    status_line_menu::Outcome::SetRefreshInterval(seconds) => {
                        self.set_refresh_interval(seconds);
                    }
                }
                self.screen = Screen::Main;
            }
            Screen::Path(screen) => match screen.press(code) {
                path_prompt::Outcome::Stay => {}
                path_prompt::Outcome::Close => self.screen = Screen::Main,
                path_prompt::Outcome::Chosen(path) => match screen.purpose {
                    path_prompt::Purpose::Export if path.is_file() => {
                        let message = format!("{} already exists. Overwrite it?", path.display());
                        self.ask(message, Action::Export(path));
                    }
                    path_prompt::Purpose::Export => self.export(&path),
                    path_prompt::Purpose::Import => self.open_import(&path),
                },
            },
            Screen::ImportPreview(screen) => match screen.press(code, &self.settings, self.size) {
                import_preview::Outcome::Stay => {}
                import_preview::Outcome::Close => self.screen = Screen::Main,
                import_preview::Outcome::Apply(settings) => {
                    self.settings = settings;
                    self.flash("Config imported — review and save", Color::Green);
                    self.screen = Screen::Main;
                }
            },
            Screen::Question(question, _) => {
                let action = question.action.clone();
                if let Some(is_yes) = dialog::answer(&mut question.is_yes, code) {
                    self.go_back();
                    match action {
                        _ if !is_yes => {}
                        Action::Save { then_exit } => self.write(then_exit),
                        Action::OpenGithub => self.open_github(),
                        Action::Install => self.install(),
                        Action::Uninstall => self.uninstall(),
                        Action::Export(path) => self.export(&path),
                    }
                }
            }
            Screen::Notice(notice, _) => {
                if matches!(code, KeyCode::Enter | KeyCode::Esc) {
                    self.should_exit = notice.then_exit;
                    self.go_back();
                }
            }
        }
    }

    fn takes_text(&self) -> bool {
        match &self.screen {
            Screen::Items(screen) => screen.takes_text(),
            Screen::Colors(screen) => screen.takes_text(),
            Screen::Powerline(screen) => screen.takes_text(),
            Screen::GlobalOverrides(screen) => screen.takes_text(),
            Screen::StatusLine(screen) => screen.takes_text(),
            Screen::Path(_) => true,
            Screen::Main
            | Screen::Lines(_)
            | Screen::TerminalOptions(_)
            | Screen::ImportPreview(_)
            | Screen::Question(..)
            | Screen::Notice(..) => false,
        }
    }

    /// Only into a text, as elsewhere the characters would be commands.
    pub fn paste(&mut self, text: &str) {
        if !self.takes_text() {
            return;
        }
        // A copied line often comes with its end
        let text = text.trim_end_matches(['\r', '\n']);
        if text.contains(char::is_control) {
            let message = "✗ Not pasted: only a single line can be";
            self.flash(message, Color::Yellow);
            return;
        }
        for c in text.chars() {
            self.press(&KeyEvent::new(KeyEventKind::Press, KeyCode::Char(c)));
        }
    }

    fn press_in_main_menu(&mut self, code: KeyCode) {
        if code != KeyCode::Enter {
            let rows = main_menu::rows(self.has_changes(), self.is_installed);
            self.main_choice = menu::moved(&rows, self.main_choice, code);
            return;
        }
        match self.main_choice {
            main_menu::Choice::Lines => self.open_lines(Purpose::Items),
            main_menu::Choice::Colors => self.open_lines(Purpose::Colors),
            main_menu::Choice::Powerline => {
                self.screen = Screen::Powerline(PowerlineSetup::new(&self.settings, self.system));
            }
            main_menu::Choice::TerminalOptions => {
                self.screen = Screen::TerminalOptions(TerminalOptions::default());
            }
            main_menu::Choice::GlobalOverrides => {
                self.screen = Screen::GlobalOverrides(GlobalOverrides::new());
            }
            main_menu::Choice::StatusLine => {
                let claude = ClaudeCode::look_up(self.system);
                self.screen = Screen::StatusLine(StatusLineMenu::new(claude));
            }
            main_menu::Choice::Export => self.ask_for_path(path_prompt::Purpose::Export),
            main_menu::Choice::Import => self.ask_for_path(path_prompt::Purpose::Import),
            main_menu::Choice::Installation => self.ask_about_installation(),
            main_menu::Choice::Save => self.save(true),
            main_menu::Choice::Exit => self.should_exit = true,
            main_menu::Choice::StarOnGithub => self.ask(
                format!(
                    "Open the ccstatusline-rust GitHub repository in your browser?\n\n{GITHUB_URL}"
                ),
                Action::OpenGithub,
            ),
        }
    }

    fn command(&self) -> Option<String> {
        let settings_path = self.has_custom_path().then_some(&*self.path);
        let home = self.system.home_dir();
        installation::command(self.program.as_deref()?, settings_path, home.as_deref())
    }

    fn ask_about_installation(&mut self) {
        let path = installation::claude_settings_path(self.system).unwrap_or_default();
        let path = path.display();
        if self.is_installed {
            let message =
                format!("This will remove ccstatusline-rust and its hooks from {path}. Continue?");
            self.ask(message, Action::Uninstall);
            return;
        }
        let Some(command) = self.command() else {
            let message = match self.program {
                None => {
                    "The program ccstatusline-rust has to be in the same directory as \
                     ccstatusline-rust-config."
                }
                Some(_) => {
                    "The path of ccstatusline-rust or of the settings file has characters that \
                     can't be written into a command."
                }
            };
            self.tell_failure("Install Failed", message.into());
            return;
        };
        let details = format!(
            "Claude settings path: {path}\nFinal statusLine.command: {command}\nHook command \
             behavior: hook-enabled widgets run {command} --hook"
        );
        let message = match claude_settings::status_line(self.system) {
            Some(line) if !line.command.is_empty() => format!(
                "A status line is already configured: \"{}\"\n\n{details}\n\nReplace it?",
                line.command
            ),
            _ => format!("{details}\n\nContinue?"),
        };
        self.ask(message, Action::Install);
    }

    fn install(&mut self) {
        let Some(command) = self.command() else {
            return;
        };
        let can_refresh = ClaudeCode::can_refresh(self.system);
        match installation::install(&command, can_refresh, self.system) {
            Ok(()) => {
                // Those of a file that can't be used aren't the user's
                if self.problem.is_none() {
                    claude_hooks::sync(&self.saved, &self.path, self.system);
                }
                self.flash("✓ Installed to Claude Code", Color::Green);
            }
            Err(reason) => self.tell_failure("Install Failed", reason),
        }
        self.is_installed = is_installed(self.system);
    }

    fn uninstall(&mut self) {
        match installation::uninstall(self.system) {
            Ok(()) => self.flash("✓ Uninstalled from Claude Code", Color::Green),
            Err(reason) => self.tell_failure("Uninstall Failed", reason),
        }
        self.is_installed = is_installed(self.system);
    }

    fn ask_for_path(&mut self, purpose: path_prompt::Purpose) {
        let home = self.system.home_dir().unwrap_or_default();
        self.screen = Screen::Path(PathPrompt::new(purpose, home));
    }

    fn export(&mut self, path: &Path) {
        match transfer::export(path, &self.settings, &self.path) {
            Ok(()) => {
                let text = format!("Config exported to {}", path.display());
                self.flash(&text, Color::Green);
                self.screen = Screen::Main;
            }
            Err(error) => self.tell_failure("Export Failed", error.to_string()),
        }
    }

    fn open_import(&mut self, path: &Path) {
        match Import::read(path) {
            Ok(import) => self.screen = Screen::ImportPreview(ImportPreview::new(import)),
            Err(reason) => self.tell_failure("Import Failed", reason),
        }
    }

    /// Goes back to the screen, so that the path can be corrected.
    fn tell_failure(&mut self, title: &'static str, message: String) {
        let previous = std::mem::replace(&mut self.screen, Screen::Main);
        let notice = Notice {
            title,
            message,
            color: Color::Red,
            then_exit: false,
        };
        self.screen = Screen::Notice(notice, Box::new(previous));
    }

    /// Whether the fonts have to be installed, which `finish_font_install` ends.
    pub fn is_installing_fonts(&self) -> bool {
        matches!(&self.screen, Screen::Powerline(screen) if screen.is_installing_fonts())
    }

    pub fn finish_font_install(&mut self, result: Result<String, String>) {
        if let Screen::Powerline(screen) = &mut self.screen {
            screen.finish_font_install(result);
        }
    }

    fn set_refresh_interval(&mut self, seconds: Option<u64>) {
        match claude_settings::set_refresh_interval(seconds, self.system) {
            Ok(()) => self.flash("✓ Refresh interval updated", Color::Green),
            Err(_) => self.flash("✗ Failed to save refresh interval", Color::Red),
        }
    }

    fn open_lines(&mut self, purpose: Purpose) {
        self.screen = Screen::Lines(LineList::new(purpose, self.line, &self.settings));
    }

    fn ask(&mut self, message: String, action: Action) {
        let screen = std::mem::replace(&mut self.screen, Screen::Main);
        self.screen = Screen::Question(Question::new(message, action), Box::new(screen));
    }

    /// Closes a question or notice.
    fn go_back(&mut self) {
        let screen = std::mem::replace(&mut self.screen, Screen::Main);
        if let Screen::Question(_, previous) | Screen::Notice(_, previous) = screen {
            self.screen = *previous;
        }
    }

    /// Asks first if that replaces a file that can't be used.
    fn save(&mut self, then_exit: bool) {
        match self.problem {
            Some(Problem::Unusable(reason)) => self.ask(
                format!(
                    "{reason} and is preserved on disk. Saving replaces it with the current \
                     configuration. Continue?"
                ),
                Action::Save { then_exit },
            ),
            _ => self.write(then_exit),
        }
    }

    fn write(&mut self, then_exit: bool) {
        if settings_file::save(&self.path, &self.settings, self.problem).is_err() {
            self.flash("✗ Could not save configuration", Color::Red);
            return;
        }
        self.saved = self.settings.clone();
        self.problem = None;
        if self.main_choice == main_menu::Choice::Save {
            // It's no longer in the menu
            self.main_choice = main_menu::Choice::Exit;
        }
        match claude_hooks::sync(&self.settings, &self.path, self.system) {
            Some(Synced::LeftOut { status_command }) => {
                self.flash = None;
                if matches!(self.screen, Screen::Notice(..)) {
                    self.go_back();
                }
                let previous = std::mem::replace(&mut self.screen, Screen::Main);
                let notice = left_out_hooks_notice(&status_command, then_exit);
                self.screen = Screen::Notice(notice, Box::new(previous));
            }
            _ if then_exit => self.should_exit = true,
            _ => self.flash("✓ Configuration saved", Color::Green),
        }
    }

    fn open_github(&mut self) {
        let programs: &[(&str, &[&str])] = match self.system.is_macos() {
            true => &[("open", &[GITHUB_URL])],
            false if cfg!(windows) => &[("cmd.exe", &["/c", "start", "", GITHUB_URL])],
            false => &[("xdg-open", &[GITHUB_URL]), ("gio", &["open", GITHUB_URL])],
        };
        let is_open = programs.iter().any(|(program, args)| {
            let result = self.system.run_bytes(&Invocation::new(program, args));
            // Some go on until the browser is closed
            !matches!(result, Err(RunError::Failed))
        });
        if is_open {
            self.flash("✓ Opened GitHub repository in browser", Color::Green);
        } else {
            let text = format!("✗ Could not open browser. Visit: {GITHUB_URL}");
            self.flash(&text, Color::Red);
        }
    }

    fn flash(&mut self, text: &str, color: Color) {
        self.flash = Some(Flash {
            text: text.to_owned(),
            color,
            shown_at: Instant::now(),
        });
    }

    /// Takes away the message in the title line once its time is up.
    pub fn expire_flash(&mut self) {
        let is_over = |flash: &Flash| flash.shown_at.elapsed() >= FLASH_DURATION;
        if self.flash.as_ref().is_some_and(is_over) {
            self.flash = None;
        }
    }

    /// What to know about the file before saving.
    pub fn warning(&self) -> Option<(String, Color)> {
        match self.problem? {
            Problem::Unusable(reason) => Some((
                format!("⚠ {reason} — showing defaults; saving here overwrites the file."),
                Color::Red,
            )),
            Problem::NotConverted => Some((
                "⚠ settings.json could not be backed up before migrating — showing the migrated \
                 settings; saving here backs up the file first."
                    .into(),
                Color::Yellow,
            )),
        }
    }
}

fn is_installed(system: &dyn System) -> bool {
    let line = claude_settings::status_line(system);
    line.is_some_and(|line| installation::is_ours(&line.command))
}

fn find_program(system: &dyn System) -> Option<PathBuf> {
    let screen = std::env::current_exe().ok()?;
    let search_path = system.env("PATH").unwrap_or_default();
    installation::find_program(&screen, search_path.as_ref())
}

fn left_out_hooks_notice(status_command: &str, then_exit: bool) -> Notice {
    Notice {
        title: "Configuration Saved",
        message: format!(
            "Claude Code hooks for Skills weren't added: the status line command doesn't contain \
             \"ccstatusline\", so it may be another tool.\n\n{status_command}\n\nIf it's a script \
             that runs ccstatusline, put \"ccstatusline\" in its name (e.g. \
             ~/.claude/ccstatusline-wrapper.sh), have it pass its arguments on (ccstatusline \
             \"$@\"), and save again."
        ),
        color: Color::Yellow,
        then_exit,
    }
}

#[cfg(test)]
pub use tests::FakeSystem;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::main_menu::Choice;
    use std::fs;
    use std::sync::Mutex;

    use ccstatusline_rust::http::{Request, Response};
    use serde_json::json;

    /// A machine whose home is a new directory, and whose browser may be missing.
    pub struct FakeSystem {
        pub home: PathBuf,
        results: Mutex<Vec<Result<Vec<u8>, RunError>>>,
        programs: Mutex<Vec<String>>,
    }

    impl FakeSystem {
        pub fn new(name: &str) -> &'static Self {
            let name = format!("ccstatusline-rust-editor-{}-{name}", std::process::id());
            let home = std::env::temp_dir().join(name);
            fs::create_dir_all(&home).unwrap();
            Box::leak(Box::new(FakeSystem {
                home,
                results: Mutex::default(),
                programs: Mutex::default(),
            }))
        }

        fn editor(&'static self) -> Editor {
            let path = settings_file::default_path(&self.home);
            let editable = settings_file::load_to_edit(&path);
            Editor::new(path, editable, self)
        }

        fn write_settings(&self, content: &str) {
            let path = settings_file::default_path(&self.home);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }

        fn saved_settings(&self) -> Value {
            let content = fs::read(settings_file::default_path(&self.home)).unwrap();
            serde_json::from_slice(&content).unwrap()
        }

        fn set_status_command(&self, command: &str) {
            let directory = self.home.join(".claude");
            fs::create_dir_all(&directory).unwrap();
            let settings = json!({"statusLine": {"type": "command", "command": command}});
            fs::write(directory.join("settings.json"), settings.to_string()).unwrap();
        }

        /// What the next programs return.
        pub fn will_return<const N: usize>(&self, results: [Result<&str, RunError>; N]) {
            let results = results.map(|result| result.map(|output| output.into()));
            self.results.lock().unwrap().extend(results);
        }

        pub fn remove(&self) {
            fs::remove_dir_all(&self.home).unwrap();
        }
    }

    impl System for FakeSystem {
        fn run_bytes(&self, invocation: &Invocation) -> Result<Vec<u8>, RunError> {
            let program = format!("{} {}", invocation.program, invocation.args.join(" "));
            self.programs.lock().unwrap().push(program);
            self.results.lock().unwrap().remove(0)
        }

        fn start_self(&self, _: &[&str]) -> bool {
            false
        }

        fn http_get(&self, _: &Request) -> Option<Response> {
            None
        }

        fn now_ms(&self) -> f64 {
            0.0
        }

        fn home_dir(&self) -> Option<PathBuf> {
            Some(self.home.clone())
        }

        fn username(&self) -> Option<String> {
            None
        }

        fn is_macos(&self) -> bool {
            false
        }

        fn env(&self, _: &str) -> Option<String> {
            None
        }
    }

    impl Editor {
        fn press_all(&mut self, codes: &[KeyCode]) {
            for code in codes {
                self.press(&KeyEvent::new(KeyEventKind::Press, *code));
            }
        }

        /// Chooses that from the main menu, wherever it is there.
        fn choose(&mut self, choice: Choice) {
            assert!(matches!(self.screen, Screen::Main));
            self.main_choice = choice;
            self.press_all(&[ENTER]);
        }

        /// Goes on to the next color level in Terminal Options.
        fn change_level(&mut self) {
            self.choose(Choice::TerminalOptions);
            self.press_all(&[ENTER]);
        }

        /// The same, back to the main menu.
        fn change_level_and_close(&mut self) {
            self.change_level();
            self.press_all(&[ESC]);
        }

        fn press_ctrl_s(&mut self) {
            let mut key = KeyEvent::new(KeyEventKind::Press, KeyCode::Char('s'));
            key.modifiers = KeyModifiers::CONTROL;
            self.press(&key);
        }

        fn flash_text(&self) -> &str {
            self.flash.as_ref().map_or("", |flash| &flash.text)
        }
    }

    const ENTER: KeyCode = KeyCode::Enter;
    const ESC: KeyCode = KeyCode::Esc;
    const DOWN: KeyCode = KeyCode::Down;

    const SETTINGS: &str = r#"{"version":4,"colorLevel":2,"lines":[[{"id":"1","type":"skills"}]]}"#;

    #[test]
    fn saves_a_change_and_exits() {
        let system = FakeSystem::new("save");
        let mut editor = system.editor();
        assert!(!editor.has_changes() && !editor.has_custom_path());
        editor.change_level_and_close();
        assert!(matches!(editor.screen, Screen::Main) && editor.has_changes());
        assert_eq!(system.saved_settings()["colorLevel"], 2);
        editor.choose(Choice::Save);
        assert!(editor.should_exit);
        assert_eq!(system.saved_settings()["colorLevel"], 3);
        system.remove();
    }

    #[test]
    fn edits_the_colors_of_a_line() {
        let system = FakeSystem::new("colors");
        system.write_settings(SETTINGS);
        let mut editor = system.editor();
        editor.choose(Choice::Colors);
        editor.press_all(&[ENTER, KeyCode::Right, ESC]);
        assert!(editor.settings["lines"][0][0]["color"].is_string());
        assert!(matches!(&editor.screen, Screen::Lines(lines) if lines.purpose == Purpose::Colors));
        editor.press_all(&[ESC]);
        assert_eq!(editor.main_choice, Choice::Colors);
        // A theme decides on them
        editor.settings["powerline"] = json!({"enabled": true, "theme": "nord"});
        editor.press_all(&[ENTER, ENTER]);
        assert!(matches!(editor.screen, Screen::Main));
        system.remove();
    }

    const PROGRAM: &str = match cfg!(windows) {
        true => "C:/bin/ccstatusline-rust",
        false => "/bin/ccstatusline-rust",
    };

    #[test]
    fn installs_and_uninstalls() {
        let system = FakeSystem::new("installation");
        system.write_settings(SETTINGS);
        system.set_status_command("npx -y ccstatusline@latest");
        let mut editor = system.editor();
        editor.program = None;
        editor.choose(Choice::Installation);
        assert!(
            matches!(&editor.screen, Screen::Notice(notice, _) if notice.title == "Install Failed")
        );
        editor.press_all(&[ENTER]);
        editor.program = Some(PROGRAM.into());
        editor.choose(Choice::Installation);
        let Screen::Question(question, _) = &editor.screen else {
            panic!("no question");
        };
        assert!(
            question.message.starts_with(
                "A status line is already configured: \"npx -y ccstatusline@latest\"\n"
            )
        );
        editor.press_all(&[ESC]);
        assert!(!editor.is_installed);

        system.will_return([Ok("2.1.97 (Claude Code)")]);
        editor.choose(Choice::Installation);
        editor.press_all(&[ENTER]);
        assert!(editor.is_installed);
        assert_eq!(editor.flash_text(), "✓ Installed to Claude Code");
        let line = claude_settings::status_line(system).unwrap();
        assert_eq!(line.command, PROGRAM);
        assert_eq!(line.refresh_interval, Some(10.into()));
        let read = || fs::read_to_string(system.home.join(".claude/settings.json")).unwrap();
        assert!(read().contains("/bin/ccstatusline-rust --hook"));

        editor.choose(Choice::Installation);
        editor.press_all(&[ENTER]);
        assert!(!editor.is_installed);
        assert_eq!(read(), "{}");
        system.remove();
    }

    #[test]
    fn tells_why_it_cannot_install() {
        let system = FakeSystem::new("no-installation");
        system.set_status_command("x");
        fs::write(system.home.join(".claude/settings.json"), "{").unwrap();
        // Windows has two names to try
        system.will_return([Err(RunError::Failed), Err(RunError::Failed)]);
        let mut editor = system.editor();
        editor.program = Some(PROGRAM.into());
        editor.choose(Choice::Installation);
        editor.press_all(&[ENTER]);
        assert!(
            matches!(&editor.screen, Screen::Notice(notice, _) if notice.title == "Install Failed")
        );
        assert!(!editor.is_installed);
        system.remove();
    }

    #[test]
    fn exports_and_imports() {
        let system = FakeSystem::new("transfer");
        let mut editor = system.editor();
        editor.change_level_and_close();
        editor.choose(Choice::Export);
        editor.press_all(&[ENTER]);
        assert!(editor.flash_text().starts_with("Config exported to "));
        assert!(system.home.join("ccstatusline-config.json").exists());
        // The settings themselves aren't saved
        assert!(editor.has_changes());

        // A file is replaced only after a yes
        let exported = system.home.join("ccstatusline-config.json");
        let content = fs::read_to_string(&exported).unwrap();
        fs::write(&exported, "mine").unwrap();
        editor.choose(Choice::Export);
        editor.press_all(&[ENTER, ESC]);
        assert!(matches!(editor.screen, Screen::Path(_)));
        assert_eq!(fs::read_to_string(&exported).unwrap(), "mine");
        editor.press_all(&[ENTER, ENTER]);
        assert!(matches!(editor.screen, Screen::Main));
        assert_eq!(fs::read_to_string(&exported).unwrap(), content);

        let mut editor = system.editor();
        editor.choose(Choice::Import);
        let path: Vec<_> = "~/ccstatusline-config.jso"
            .chars()
            .map(KeyCode::Char)
            .collect();
        editor.press_all(&path);
        editor.press_all(&[ENTER]);
        assert!(
            matches!(&editor.screen, Screen::Notice(notice, _) if notice.title == "Import Failed")
        );
        editor.press_all(&[ENTER, KeyCode::Char('n'), ENTER]);
        assert!(matches!(editor.screen, Screen::ImportPreview(_)) && !editor.has_changes());
        editor.press_ctrl_s();
        assert!(editor.flash_text().starts_with("✗ Not saved"));
        editor.press_all(&[ENTER]);
        assert!(matches!(editor.screen, Screen::Main) && editor.has_changes());
        assert_eq!(editor.settings["colorLevel"], 3);
        assert_eq!(system.saved_settings()["colorLevel"], 2);
        system.remove();
    }

    #[test]
    fn installs_fonts() {
        let system = FakeSystem::new("installed-fonts");
        system.will_return([Ok("")]);
        let mut editor = system.editor();
        editor.choose(Choice::Powerline);
        editor.press_all(&[KeyCode::Char('i')]);
        assert!(!editor.is_installing_fonts());
        editor.press_all(&[ENTER]);
        // Nothing else until it's done
        editor.press_ctrl_s();
        editor.press_all(&[ESC]);
        assert!(editor.is_installing_fonts() && editor.flash.is_none());
        editor.finish_font_install(Ok("Done".into()));
        assert!(!editor.is_installing_fonts());
        editor.press_all(&[ESC]);
        assert!(matches!(editor.screen, Screen::Powerline(_)));
        system.remove();
    }

    #[test]
    fn sets_up_powerline() {
        let system = FakeSystem::new("powerline");
        system.will_return([Ok("")]);
        system.write_settings(SETTINGS);
        let mut editor = system.editor();
        editor.choose(Choice::Powerline);
        editor.press_all(&[KeyCode::Char('t'), ESC]);
        assert_eq!(editor.settings["powerline"]["enabled"], true);
        assert!(matches!(editor.screen, Screen::Main) && editor.has_changes());
        system.remove();
    }

    #[test]
    fn opens_the_global_overrides() {
        let system = FakeSystem::new("overrides");
        let mut editor = system.editor();
        editor.choose(Choice::GlobalOverrides);
        editor.press_all(&[KeyCode::Char('o')]);
        assert_eq!(editor.settings["globalBold"], true);
        editor.press_all(&[ESC]);
        assert!(matches!(editor.screen, Screen::Main) && editor.has_changes());
        system.remove();
    }

    #[test]
    fn configures_the_status_line() {
        let system = FakeSystem::new("status-line");
        system.set_status_command("ccstatusline");
        let mut editor = system.editor();
        let mut open = |version: &str, codes: &[KeyCode]| {
            *system.results.lock().unwrap() = vec![Ok(version.into())];
            editor.choose(Choice::StatusLine);
            editor.press_all(codes);
            assert!(matches!(editor.screen, Screen::Main));
            (editor.flash_text().to_owned(), editor.has_changes())
        };
        let seven = KeyCode::Char('7');
        let updated = "✓ Refresh interval updated".to_owned();
        let changed = open("2.1.97 (Claude Code)\n", &[ENTER, seven, ENTER]);
        // It isn't one of our settings
        assert_eq!(changed, (updated, false));
        let read = || fs::read(system.home.join(".claude/settings.json")).unwrap();
        let claude: Value = serde_json::from_slice(&read()).unwrap();
        assert_eq!(claude["statusLine"]["refreshInterval"], 7);

        // The next choice, as this version has no interval
        for version in ["2.1.96 (Claude Code)", "2.0.100", "x"] {
            let changed = open(version, &[ENTER, KeyCode::Backspace, seven, ENTER]);
            assert_eq!(changed, ("✓ Git cache TTL updated".into(), true));
        }
        assert_eq!(editor.settings["gitCacheTtlSeconds"], 7);

        *system.results.lock().unwrap() = vec![Ok("3.0.0".into())];
        editor.choose(Choice::StatusLine);
        fs::write(system.home.join(".claude/settings.json"), "{").unwrap();
        editor.press_all(&[ENTER, KeyCode::Backspace, seven, ENTER]);
        assert_eq!(editor.flash_text(), "✗ Failed to save refresh interval");
        assert_eq!(read(), b"{");
        system.remove();
    }

    #[test]
    fn exits_without_saving() {
        let system = FakeSystem::new("exit");
        let mut editor = system.editor();
        editor.change_level_and_close();
        editor.choose(Choice::Exit);
        assert!(editor.should_exit);
        assert_eq!(system.saved_settings()["colorLevel"], 2);
        system.remove();
    }

    #[test]
    fn saves_on_any_screen() {
        let system = FakeSystem::new("shortcut");
        let mut editor = system.editor();
        editor.change_level();
        editor.press_ctrl_s();
        assert!(matches!(editor.screen, Screen::TerminalOptions(_)));
        assert!(!editor.has_changes() && !editor.should_exit);
        assert_eq!(editor.flash_text(), "✓ Configuration saved");
        assert_eq!(system.saved_settings()["colorLevel"], 3);
        editor.expire_flash();
        assert_ne!(editor.flash_text(), "");
        let flash = editor.flash.as_mut().unwrap();
        flash.shown_at = Instant::now().checked_sub(FLASH_DURATION).unwrap();
        editor.expire_flash();
        assert_eq!(editor.flash_text(), "");
        system.remove();
    }

    #[test]
    fn keeps_the_highlight_in_the_menu_when_saving_removes_its_choice() {
        let system = FakeSystem::new("highlight");
        let mut editor = system.editor();
        editor.change_level_and_close();
        editor.main_choice = Choice::Save;
        editor.press_ctrl_s();
        assert_eq!(editor.main_choice, Choice::Exit);
        system.remove();
    }

    #[test]
    fn keeps_the_changes_when_it_cannot_save() {
        let system = FakeSystem::new("fail");
        fs::write(system.home.join(".config"), "a file").unwrap();
        let mut editor = system.editor();
        editor.change_level_and_close();
        editor.choose(Choice::Save);
        assert_eq!(editor.flash_text(), "✗ Could not save configuration");
        assert!(editor.has_changes() && !editor.should_exit);
        system.remove();
    }

    #[test]
    fn asks_before_it_replaces_an_unusable_file() {
        let system = FakeSystem::new("unusable");
        system.write_settings("{");
        let mut editor = system.editor();
        let (warning, _) = editor.warning().unwrap();
        assert!(warning.starts_with("⚠ settings.json is not valid JSON — showing defaults"));
        let path = editor.path.clone();
        for no in [&[ESC][..], &[DOWN, ENTER]] {
            editor.press_ctrl_s();
            assert!(matches!(editor.screen, Screen::Question(..)));
            // Not from here
            editor.press_ctrl_s();
            editor.press_all(no);
            assert!(matches!(editor.screen, Screen::Main));
            assert_eq!(fs::read_to_string(&path).unwrap(), "{");
        }
        editor.press_ctrl_s();
        editor.press_all(&[ENTER]);
        assert_eq!(editor.flash_text(), "✓ Configuration saved");
        assert_eq!(editor.warning(), None);
        assert_eq!(system.saved_settings()["colorLevel"], 2);
        system.remove();
    }

    #[test]
    fn exits_after_it_replaced_an_unusable_file() {
        let system = FakeSystem::new("unusable-exit");
        system.write_settings("[]");
        let mut editor = system.editor();
        editor.change_level_and_close();
        editor.choose(Choice::Save);
        assert!(!editor.should_exit);
        editor.press_all(&[ENTER]);
        assert!(editor.should_exit);
        assert_eq!(system.saved_settings()["colorLevel"], 3);
        system.remove();
    }

    #[test]
    fn says_which_hooks_it_left_out() {
        let system = FakeSystem::new("hooks");
        system.write_settings(SETTINGS);
        system.set_status_command("~/line.sh");
        let mut editor = system.editor();
        editor.change_level();
        for _ in 0..2 {
            editor.press_ctrl_s();
            let Screen::Notice(notice, _) = &editor.screen else {
                panic!("no notice");
            };
            assert!(notice.message.contains("\n\n~/line.sh\n\n"));
        }
        editor.press_all(&[ESC]);
        assert!(matches!(editor.screen, Screen::TerminalOptions(_)));
        assert!(!editor.should_exit);

        editor.press_all(&[ENTER, ESC]);
        editor.choose(Choice::Save);
        assert!(matches!(editor.screen, Screen::Notice(..)) && !editor.should_exit);
        editor.press_all(&[ENTER]);
        assert!(editor.should_exit);
        system.remove();
    }

    #[test]
    fn adds_the_hooks_that_widgets_need() {
        let system = FakeSystem::new("sync");
        system.write_settings(SETTINGS);
        system.set_status_command("ccstatusline");
        let mut editor = system.editor();
        editor.press_ctrl_s();
        assert_eq!(editor.flash_text(), "✓ Configuration saved");
        let claude = fs::read(system.home.join(".claude/settings.json")).unwrap();
        let claude: Value = serde_json::from_slice(&claude).unwrap();
        assert_eq!(claude["hooks"].as_object().unwrap().len(), 2);
        system.remove();
    }

    #[cfg(unix)]
    #[test]
    fn opens_the_repository_only_after_a_yes() {
        let system = FakeSystem::new("github");
        let mut editor = system.editor();
        let star = [KeyCode::Up, ENTER];
        editor.press_all(&star);
        editor.press_all(&[ESC]);
        assert_eq!(system.programs.lock().unwrap().len(), 0);

        let failed = Err(RunError::Failed);
        *system.results.lock().unwrap() = vec![
            failed.clone(),
            Err(RunError::TimedOut),
            failed.clone(),
            failed,
        ];
        editor.press_all(&[ENTER, ENTER]);
        assert_eq!(editor.flash_text(), "✓ Opened GitHub repository in browser");
        let programs = [
            format!("xdg-open {GITHUB_URL}"),
            format!("gio open {GITHUB_URL}"),
        ];
        assert_eq!(*system.programs.lock().unwrap(), programs);
        editor.press_all(&[ENTER, ENTER]);
        assert!(editor.flash_text().starts_with("✗ Could not open browser."));
        assert!(matches!(editor.screen, Screen::Main));
        system.remove();
    }

    #[test]
    fn comes_back_to_the_line_it_left() {
        let system = FakeSystem::new("line");
        let mut editor = system.editor();
        editor.press_all(&[ENTER, DOWN, ESC]);
        assert_eq!(editor.line, 1);
        editor.press_all(&[ENTER, DOWN, DOWN, ENTER]);
        assert!(matches!(editor.screen, Screen::Main));
        assert_eq!(editor.line, 2);
        system.remove();
    }

    #[test]
    fn goes_into_a_line_and_back() {
        let system = FakeSystem::new("items");
        let mut editor = system.editor();
        editor.press_all(&[ENTER, DOWN, ENTER, KeyCode::Char('a')]);
        assert!(!editor.has_changes());
        editor.press_all(&[KeyCode::Char('v'), ENTER]);
        assert!(editor.has_changes());
        assert_eq!(editor.settings["lines"][1].as_array().unwrap().len(), 1);
        editor.press_all(&[ESC]);
        let Screen::Lines(lines) = &editor.screen else {
            panic!("not the lines");
        };
        assert_eq!(lines.line(), Some(1));
        system.remove();
    }

    #[test]
    fn pastes_only_into_texts() {
        let system = FakeSystem::new("paste");
        let lines = json!([[{"id": "1", "type": "custom-command"}]]);
        system.write_settings(&json!({"version": 4, "lines": lines}).to_string());
        let mut editor = system.editor();
        editor.press_all(&[ENTER, ENTER]);
        editor.paste("d");
        assert!(!editor.has_changes());
        editor.press_all(&[KeyCode::Char('e')]);
        assert!(editor.takes_text());
        editor.paste("echo a\ncd /x\n");
        assert!(editor.flash_text().starts_with("✗ Not pasted"));
        editor.paste("echo 日本\n");
        assert!(editor.takes_text());
        editor.press_all(&[ENTER]);
        let item = &editor.settings["lines"][0][0];
        assert_eq!(item["commandPath"], "echo 日本");
        system.remove();
    }

    #[test]
    fn leaves_letters_with_alt_alone() {
        let system = FakeSystem::new("alt");
        let mut editor = system.editor();
        editor.press_all(&[ENTER]);
        let mut key = KeyEvent::new(KeyEventKind::Press, KeyCode::Char('a'));
        key.modifiers = KeyModifiers::ALT;
        editor.press(&key);
        assert!(!editor.has_changes());
        editor.press_all(&[KeyCode::Char('a')]);
        assert!(editor.has_changes());
        system.remove();
    }
}
