//! Whether there is a newer version of this port. The original has nothing like it.
//!
//! A render only shows what is in the cache file, and once a day starts this program
//! again to ask crates.io.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use crate::cache_file::{self, with_suffix};
use crate::http::{Request, extra_certificates, proxy_url};
use crate::node;
use crate::system::System;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// The argument that starts a refresh.
pub const REFRESH_FLAG: &str = "--internal-refresh-latest-version";

const HOST: &str = "index.crates.io";
/// Has a line of JSON for each version.
const INDEX_URL: &str = "https://index.crates.io/cc/st/ccstatusline-rust";
const TIMEOUT: Duration = Duration::from_secs(10);

/// How long an answer is current.
const MAX_AGE_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;

/// How long to wait for a refresh, and after one that failed, which leaves its lock.
const BACKOFF_MS: f64 = 60.0 * 60.0 * 1000.0;

type Version = [u64; 3];

/// The latest version, if an earlier refresh found one that is newer than this.
/// Starts the next refresh if it is time for that.
pub fn newer(system: &dyn System) -> Option<String> {
    let path = cache_path(system)?;
    let now_ms = system.now_ms();
    // One dated ahead was written by a wrong clock
    let is_current = node::mtime_ms(&path).is_some_and(|ms| (now_ms - ms).abs() < MAX_AGE_MS);
    if !is_current && cache_file::take_lock(&lock_path(system)?, now_ms, BACKOFF_MS) {
        system.start_self(&[REFRESH_FLAG]);
    }
    let latest = node::read_text(&path)?;
    (parse(&latest)? > parse(CURRENT)?).then_some(latest)
}

/// Asks for the latest version, for later renders.
pub fn refresh(system: &dyn System) {
    let (Some(path), Some(lock)) = (cache_path(system), lock_path(system)) else {
        return;
    };
    if let Some(latest) = ask(system) {
        cache_file::replace(&path, &latest, system.now_ms());
        let _ = fs::remove_file(lock);
    }
}

fn cache_path(system: &dyn System) -> Option<PathBuf> {
    Some(system.cache_dir()?.join("ccstatusline-rust-latest-version"))
}

fn lock_path(system: &dyn System) -> Option<PathBuf> {
    Some(with_suffix(&cache_path(system)?, ".lock"))
}

fn ask(system: &dyn System) -> Option<String> {
    let response = system.http_get(&Request {
        url: INDEX_URL,
        headers: &[("User-Agent", "ccstatusline-rust")],
        proxy: proxy_url(system, HOST).as_deref(),
        extra_certificates: extra_certificates(system).as_deref(),
        timeout: TIMEOUT,
    })?;
    (response.status == 200)
        .then(|| latest(&response.body))
        .flatten()
}

/// The highest version in the index that is neither yanked nor a prerelease.
fn latest(index: &str) -> Option<String> {
    let versions = index.lines().filter_map(|line| {
        let entry: Value = serde_json::from_str(line).ok()?;
        let is_yanked = entry["yanked"].as_bool()?;
        let version = entry["vers"].as_str().and_then(parse)?;
        (!is_yanked).then_some(version)
    });
    let [major, minor, patch] = versions.max()?;
    Some(format!("{major}.{minor}.{patch}"))
}

/// `None` for prereleases too.
fn parse(version: &str) -> Option<Version> {
    // What Cargo adds after a plus sign says nothing about the order
    let version = version.split_once('+').map_or(version, |(start, _)| start);
    let numbers: Option<Vec<_>> = (version.split('.'))
        .map(|number| number.parse().ok())
        .collect();
    numbers?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, set_mtime};

    const NOW_MS: f64 = 1_793_196_000_000.0;
    const START: &str = "self --internal-refresh-latest-version";
    const NEWER: &str = r#"{"name":"ccstatusline-rust","vers":"999.0.0","yanked":false}"#;

    fn system() -> FakeSystem {
        let system = FakeSystem::new([]);
        system.set_now(NOW_MS);
        system
    }

    /// Leaves a file as of that long ago.
    fn leave(path: PathBuf, content: &str, age_ms: f64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        set_mtime(&path, Duration::from_millis((NOW_MS - age_ms) as u64));
    }

    fn leave_answer(system: &FakeSystem, latest: &str, age_ms: f64) {
        leave(cache_path(system).unwrap(), latest, age_ms);
    }

    #[test]
    fn finds_the_latest_version_in_the_index() {
        let entry = |version: &str, yanked: bool| {
            format!(r#"{{"name":"ccstatusline-rust","vers":"{version}","yanked":{yanked}}}"#)
        };
        let index = [
            entry("1.9.0", false),
            entry("1.10.0+build.1", false),
            entry("1.2.0", false),
            entry("2.0.0-rc.1", false),
            entry("3.0.0", true),
            "not JSON".into(),
        ];
        assert_eq!(latest(&index.join("\n")).as_deref(), Some("1.10.0"));
        for index in ["", "<html>", &entry("1.0.0", true)] {
            assert_eq!(latest(index), None, "{index}");
        }
    }

    #[test]
    fn asks_once_a_day_without_waiting_for_the_answer() {
        let system = system();
        assert_eq!(newer(&system), None);
        assert_eq!(newer(&system), None);
        assert_eq!(system.commands(), [START]);
        assert!(system.requests().is_empty());

        system.reply(200, None, NEWER);
        refresh(&system);
        assert_eq!(
            *system.requests(),
            ["https://index.crates.io/cc/st/ccstatusline-rust User-Agent: ccstatusline-rust"]
        );
        assert!(!lock_path(&system).unwrap().exists());
        leave_answer(&system, "999.0.0", MAX_AGE_MS - 1000.0);
        assert_eq!(newer(&system).as_deref(), Some("999.0.0"));
        assert_eq!(system.commands(), [START]);

        // Shown while the next answer is on its way
        leave_answer(&system, "999.0.0", MAX_AGE_MS);
        assert_eq!(newer(&system).as_deref(), Some("999.0.0"));
        assert_eq!(system.commands(), [START, START]);
    }

    #[test]
    fn asks_again_after_an_hour_when_that_failed() {
        for fail in [
            |system: &FakeSystem| system.fail_request(),
            |system: &FakeSystem| system.reply(503, None, NEWER),
            |system: &FakeSystem| system.reply(200, None, "<html>"),
        ] {
            let system = system();
            newer(&system);
            fail(&system);
            refresh(&system);
            assert_eq!(newer(&system), None);
            assert_eq!(system.commands(), [START]);

            leave(lock_path(&system).unwrap(), "", BACKOFF_MS + 1000.0);
            assert_eq!(newer(&system), None);
            assert_eq!(system.commands(), [START, START]);
        }
    }

    #[test]
    fn mentions_only_versions_newer_than_this() {
        for latest in [CURRENT, "0.0.1", "", "soon", "999.0.0-rc.1", "999.0"] {
            let system = system();
            leave_answer(&system, latest, 0.0);
            assert_eq!(newer(&system), None, "{latest}");
        }
    }

    #[test]
    fn asks_again_when_the_answer_is_dated_ahead() {
        let system = system();
        leave_answer(&system, CURRENT, -2.0 * MAX_AGE_MS);
        newer(&system);
        assert_eq!(system.commands(), [START]);
    }
}
