//! What a widget can draw on.

use std::cell::{OnceCell, RefCell};
use std::path::Path;

use crate::Error;
use crate::claude_settings;
use crate::custom_command::{Outcome, Request, Results};
use crate::git::Git;
use crate::service_status::{self, ServiceStatus};
use crate::settings::Settings;
use crate::status::StatusJson;
use crate::system::System;
use crate::terminal_width;
use crate::transcript::{self, Compactions, SpeedLog, TokenMetrics, Transcript, Wanted};
use crate::usage::{self, Usage};
use crate::usage_account;
use crate::usage_cache::{self, Login};
use crate::widgets::{claude_status, speed};

pub struct Context<'a> {
    pub status: &'a StatusJson,
    pub settings: &'a Settings,
    pub system: &'a dyn System,
    /// The directory the session is in, if the status names one.
    pub cwd: Option<&'a str>,
    pub git: Git<'a>,
    /// The usage limits, if a widget shows them.
    pub usage: Option<Usage>,
    /// The email address of the account, if a widget shows it and it is known.
    pub account_email: Option<String>,
    /// Whether Claude is up, if a widget shows it and it is known.
    pub service_status: Option<ServiceStatus>,
    transcript: OnceCell<Option<Transcript>>,
    terminal_columns: OnceCell<Option<usize>>,
    command_results: RefCell<Results>,
}

impl<'a> Context<'a> {
    pub fn new(
        status: &'a StatusJson,
        settings: &'a Settings,
        system: &'a dyn System,
    ) -> Result<Self, Error> {
        let cwd = status.working_directory();
        let login = OnceCell::new();
        Ok(Context {
            status,
            settings,
            system,
            cwd,
            git: Git::new(system, cwd, settings.git_cache_ttl_seconds),
            usage: usage::load(settings, status, system, &login)?,
            account_email: account_email(settings, system, &login)?,
            service_status: service_status(settings, system),
            transcript: OnceCell::new(),
            terminal_columns: OnceCell::new(),
            command_results: RefCell::default(),
        })
    }

    /// The width of the terminal, if one is found. Looked for on first use.
    pub fn terminal_columns(&self) -> Option<usize> {
        let detect = || terminal_width::detect(self.system, std::process::id());
        *self.terminal_columns.get_or_init(detect)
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
            let path = self.status.transcript_path.as_deref()?;
            let items = self.settings.lines.iter().flatten();
            let mut speeds = items.filter(|item| speed::is_speed(&item.kind)).peekable();
            let wanted = Wanted {
                speed: speeds.peek().is_some(),
                speed_windows: speeds.any(|item| speed::window_seconds(item).is_some()),
            };
            (!path.is_empty()).then(|| transcript::read(Path::new(path), wanted))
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

fn account_email(
    settings: &Settings,
    system: &dyn System,
    login: &OnceCell<Option<Login>>,
) -> Result<Option<String>, Error> {
    let mut items = settings.lines.iter().flatten();
    if !items.any(|item| item.kind == "claude-account-email") {
        return Ok(None);
    }
    Ok(match usage_cache::login_once(system, login)? {
        // While that fails, not the last login's, which may be to another account
        Some(login) => usage_account::look_up_email(system, login),
        None => claude_settings::last_login_email(system),
    })
}

fn service_status(settings: &Settings, system: &dyn System) -> Option<ServiceStatus> {
    let items = settings.lines.iter().flatten();
    let mut items = items.filter(|item| item.kind == "claude-status").peekable();
    items.peek()?;
    service_status::load(system, items.any(claude_status::shows_history))
}
