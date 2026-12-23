//! What a widget can draw on.

use crate::git::Git;
use crate::settings::Settings;
use crate::status::StatusJson;
use crate::system::System;

pub struct Context<'a> {
    pub status: &'a StatusJson,
    pub system: &'a dyn System,
    /// The directory the session is in, if the status names one.
    pub cwd: Option<&'a str>,
    pub git: Git<'a>,
}

impl<'a> Context<'a> {
    pub fn new(status: &'a StatusJson, settings: &Settings, system: &'a dyn System) -> Self {
        let cwd = status.working_directory();
        Context {
            status,
            system,
            cwd,
            git: Git::new(system, cwd, settings.git_cache_ttl_seconds),
        }
    }
}
