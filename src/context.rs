//! What a widget can draw on.

use std::cell::{OnceCell, RefCell};
use std::thread;

use crate::Error;
use crate::claude_settings;
use crate::custom_command::{Outcome, Request, Results};
use crate::git::Git;
use crate::git_review::{self, Review};
use crate::jj::Jj;
use crate::service_status::{self, ServiceStatus};
use crate::settings::Settings;
use crate::status::StatusJson;
use crate::system::System;
use crate::terminal_width;
use crate::transcript::{self, Compactions, SpeedLog, TokenMetrics, Transcript, Wanted};
use crate::usage::{self, Usage};
use crate::usage_account;
use crate::usage_cache::{self, KnownLogin};
use crate::widgets::{claude_status, speed};

pub struct Context<'a> {
    pub status: &'a StatusJson,
    pub settings: &'a Settings,
    pub system: &'a dyn System,
    /// Whether widgets show samples, for the configuration screen.
    pub is_preview: bool,
    /// The directory the session is in, if the status names one.
    pub cwd: Option<&'a str>,
    pub git: Git<'a>,
    pub jj: Jj<'a>,
    /// The usage limits, if a widget shows them.
    pub usage: Option<Usage>,
    /// The email address of the account, if a widget shows it and it is known.
    pub account_email: Option<String>,
    /// Whether Claude is up, if a widget shows it and it is known.
    pub service_status: Option<ServiceStatus>,
    transcript: OnceCell<Option<Transcript>>,
    terminal_columns: OnceCell<Option<usize>>,
    review: OnceCell<Option<Review>>,
    command_results: RefCell<Results>,
}

impl<'a> Context<'a> {
    pub fn new(
        status: &'a StatusJson,
        settings: &'a Settings,
        system: &'a dyn System,
    ) -> Result<Self, Error> {
        let (usage, account_email, service_status) = fetch(status, settings, system)?;
        Ok(Context {
            usage,
            account_email,
            service_status,
            ..Context::offline(status, settings, system)
        })
    }

    /// Without what comes from the network.
    fn offline(status: &'a StatusJson, settings: &'a Settings, system: &'a dyn System) -> Self {
        let cwd = status.working_directory();
        Context {
            status,
            settings,
            system,
            is_preview: false,
            cwd,
            git: Git::new(system, cwd, settings.git_cache_ttl_seconds),
            jj: Jj::new(system, cwd),
            usage: None,
            account_email: None,
            service_status: None,
            transcript: OnceCell::new(),
            terminal_columns: OnceCell::new(),
            review: OnceCell::new(),
            command_results: RefCell::default(),
        }
    }

    /// For samples in a terminal that wide.
    pub fn preview(
        status: &'a StatusJson,
        settings: &'a Settings,
        system: &'a dyn System,
        transcript: Transcript,
        columns: Option<usize>,
    ) -> Self {
        Context {
            is_preview: true,
            transcript: OnceCell::from(Some(transcript)),
            terminal_columns: OnceCell::from(columns),
            ..Context::offline(status, settings, system)
        }
    }

    /// The width of the terminal, if one is found. Looked for on first use.
    pub fn terminal_columns(&self) -> Option<usize> {
        let detect = || terminal_width::detect(self.system, std::process::id());
        *self.terminal_columns.get_or_init(detect)
    }

    /// The pull request of the branch, if an earlier lookup found one. Read once, as
    /// a lookup that ends meanwhile would have the widgets disagree.
    pub fn review(&self) -> Option<&Review> {
        self.review.get_or_init(|| git_review::find(self)).as_ref()
    }

    /// Runs a command of the user's, or reuses its result as the settings say.
    pub fn run_command(&self, request: &Request) -> Outcome {
        let max_age_ms = self.settings.custom_command_cache_ttl_seconds * 1000.0;
        let mut results = self.command_results.borrow_mut();
        results.run(request, max_age_ms, self.system)
    }

    /// The session's transcript, if the status names one. Read on first use, as
    /// a long session's takes a while.
    fn transcript(&self) -> Option<&Transcript> {
        let read = || {
            let path = self.status.transcript_path()?;
            let items = self.settings.items();
            let mut speeds = items.filter(|item| speed::is_speed(&item.kind)).peekable();
            let wanted = Wanted {
                speed: speeds.peek().is_some(),
                speed_windows: speeds.any(|item| speed::window_seconds(item).is_some()),
            };
            Some(transcript::read(path, wanted))
        };
        self.transcript.get_or_init(read).as_ref()
    }

    /// The token counts of the session's transcript, if the status names one.
    pub fn token_metrics(&self) -> Option<TokenMetrics> {
        Some(self.transcript()?.tokens)
    }

    /// The compactions of the session, none without a transcript.
    pub fn compactions(&self) -> Compactions {
        self.transcript()
            .map_or_else(Compactions::default, |transcript| transcript.compactions)
    }

    /// The responses of the session, if a widget shows a speed.
    pub fn speed_log(&self) -> Option<&SpeedLog> {
        self.transcript()?.speed.as_ref()
    }
}

type Fetched = (Option<Usage>, Option<String>, Option<ServiceStatus>);

/// What widgets show from the network: the usage, the account's email address
/// and whether Claude is up. Asks for them at the same time, as each can take
/// seconds, but starts no thread for what earlier renders were told.
fn fetch(status: &StatusJson, settings: &Settings, system: &dyn System) -> Result<Fetched, Error> {
    let known_login = KnownLogin::new();
    // While its email address can't be had, not the last login's, which may be
    // to another account
    let (login, last_email) = match settings.shows("claude-account-email") {
        false => (None, None),
        true => match usage_cache::login_once(system, &known_login)? {
            None => (None, claude_settings::last_login_email(system)),
            login => (login, None),
        },
    };
    let known_email = login.and_then(|login| usage_account::known_email(system, login));
    let unknown_login = login.filter(|_| known_email.is_none());
    let ask_email = || usage_account::look_up_email(system, unknown_login?);
    // That is in the answer to what today's spending asks, too
    let asks_email_later = settings.shows("extra-usage-today");

    let mut items = settings.items();
    let shows_history =
        items.any(|item| item.kind == "claude-status" && claude_status::shows_history(item));
    let known_status = settings
        .shows("claude-status")
        .then(|| service_status::known(system, shows_history))
        .flatten();
    let asks_status = settings.shows("claude-status") && known_status.is_none();

    let (usage, asked_email, asked_status) = thread::scope(|scope| {
        let status_thread =
            asks_status.then(|| scope.spawn(|| service_status::load(system, shows_history)));
        let email_thread =
            (unknown_login.is_some() && !asks_email_later).then(|| scope.spawn(ask_email));
        let usage = usage::load(settings, status, system, &known_login);
        let email = match email_thread {
            Some(thread) => thread.join().ok().flatten(),
            None => ask_email(),
        };
        let status = status_thread.and_then(|thread| thread.join().ok().flatten());
        (usage, email, status)
    });
    Ok((
        usage?,
        known_email.or(asked_email).or(last_email),
        known_status.or(asked_status),
    ))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Condvar, Mutex};
    use std::time::Duration;

    use super::*;
    use crate::http;
    use crate::system::{Invocation, RunError};
    use crate::test_support::FakeSystem;

    const EMAIL: &str = r#"{"type":"claude-account-email"}"#;

    fn logged_in() -> FakeSystem {
        let system = FakeSystem::new([]);
        let directory = system.home_dir().unwrap().join(".claude");
        std::fs::create_dir_all(&directory).unwrap();
        let login = r#"{"claudeAiOauth":{"accessToken":"a","refreshToken":"r"}}"#;
        std::fs::write(directory.join(".credentials.json"), login).unwrap();
        system
    }

    fn fetch_for(items: &str, system: &dyn System) -> Fetched {
        let settings = format!(r#"{{"version":4,"lines":[[{items}]]}}"#);
        let settings = Settings::parse(&settings).unwrap();
        fetch(&StatusJson::parse("{}").unwrap(), &settings, system).unwrap()
    }

    /// Answers no request before a number of them were made.
    struct Meeting {
        system: FakeSystem,
        arrived: Mutex<usize>,
        changed: Condvar,
        expected: usize,
        is_missed: Mutex<bool>,
    }

    impl System for Meeting {
        fn run_bytes(&self, invocation: &Invocation) -> Result<Vec<u8>, RunError> {
            self.system.run_bytes(invocation)
        }

        fn start_self(&self, _: &[&str]) -> bool {
            false
        }

        fn http_get(&self, _: &http::Request) -> Option<http::Response> {
            let mut arrived = self.arrived.lock().unwrap();
            *arrived += 1;
            self.changed.notify_all();
            let wait = Duration::from_secs(5);
            let is_early = |arrived: &mut usize| *arrived < self.expected;
            let (_arrived, result) = (self.changed)
                .wait_timeout_while(arrived, wait, is_early)
                .unwrap();
            *self.is_missed.lock().unwrap() |= result.timed_out();
            None
        }

        fn now_ms(&self) -> f64 {
            self.system.now_ms()
        }

        fn home_dir(&self) -> Option<PathBuf> {
            self.system.home_dir()
        }

        fn username(&self) -> Option<String> {
            self.system.username()
        }

        fn is_macos(&self) -> bool {
            false
        }

        fn env(&self, _: &str) -> Option<String> {
            None
        }
    }

    #[test]
    fn asks_for_everything_at_the_same_time() {
        let meeting = Meeting {
            system: logged_in(),
            arrived: Mutex::default(),
            changed: Condvar::new(),
            expected: 3,
            is_missed: Mutex::default(),
        };
        let items = format!(r#"{EMAIL},{{"type":"weekly-usage"}},{{"type":"claude-status"}}"#);
        let (_, email, status) = fetch_for(&items, &meeting);
        assert_eq!((email, status), (None, None));
        assert!(!*meeting.is_missed.lock().unwrap());
        assert_eq!(*meeting.arrived.lock().unwrap(), 3);
    }

    #[test]
    fn learns_the_email_from_what_the_spending_of_today_asks() {
        let system = logged_in();
        let usage =
            r#"{"five_hour":{"utilization":1},"extra_usage":{"is_enabled":true,"used_credits":5}}"#;
        system.reply(200, None, usage);
        let profile =
            r#"{"account":{"uuid":"a","email":"a@example.com"},"organization":{"uuid":"o"}}"#;
        system.reply(200, None, profile);
        let items = format!(r#"{EMAIL},{{"type":"extra-usage-today"}}"#);
        let (_, email, _) = fetch_for(&items, &system);
        assert_eq!(email.as_deref(), Some("a@example.com"));
        assert_eq!(system.requests().len(), 2);
    }
}
