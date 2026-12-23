//! What a widget can draw on.

use std::cell::OnceCell;
use std::path::Path;

use crate::Error;
use crate::git::Git;
use crate::settings::Settings;
use crate::status::StatusJson;
use crate::system::System;
use crate::transcript::{self, TokenMetrics};
use crate::usage::{self, Usage};

pub struct Context<'a> {
    pub status: &'a StatusJson,
    pub settings: &'a Settings,
    pub system: &'a dyn System,
    /// The directory the session is in, if the status names one.
    pub cwd: Option<&'a str>,
    pub git: Git<'a>,
    /// The usage limits, if a widget shows them.
    pub usage: Option<Usage>,
    token_metrics: OnceCell<Option<TokenMetrics>>,
}

impl<'a> Context<'a> {
    pub fn new(
        status: &'a StatusJson,
        settings: &'a Settings,
        system: &'a dyn System,
    ) -> Result<Self, Error> {
        let cwd = status.working_directory();
        Ok(Context {
            status,
            settings,
            system,
            cwd,
            git: Git::new(system, cwd, settings.git_cache_ttl_seconds),
            usage: usage::load(settings, status, system)?,
            token_metrics: OnceCell::new(),
        })
    }

    /// The token counts of the session's transcript, if the status names one. Read
    /// on first use, as a long session's transcript takes a while.
    pub fn token_metrics(&self) -> Option<TokenMetrics> {
        *self.token_metrics.get_or_init(|| {
            let path = self.status.transcript_path.as_deref()?;
            (!path.is_empty()).then(|| transcript::read_token_metrics(Path::new(path)))
        })
    }
}
