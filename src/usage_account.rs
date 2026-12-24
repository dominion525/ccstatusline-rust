//! Which account a login is to. Claude Code gets new tokens a few times a day,
//! while the account stays the same.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cache_file;
use crate::json;
use crate::node;
use crate::system::System;
use crate::usage_api::{self, Reply};
use crate::usage_cache::{BACKOFF, Login, MAX_LOCK_HORIZON};

/// How many logins to remember.
const MAX_LOGINS: usize = 32;

#[derive(Debug, PartialEq, Eq)]
pub struct Account {
    pub key: String,
    /// The hashes of the logins known to be to it, the newest first.
    pub logins: Vec<String>,
}

/// An entry of the file the original remembers logins in.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    token_hash: String,
    account_key: String,
}

/// Held while asking, so that no other render does too.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Lease {
    owner: String,
    expires_at: f64,
}

/// What the API says of a login, as far as it does.
#[derive(Default)]
struct Profile {
    email: Option<String>,
    account_key: Option<String>,
}

/// The account, from an earlier lookup or the API. `None` while that fails.
pub fn look_up(system: &dyn System, login: &Login) -> Option<Account> {
    let lookup = Lookup::new(system, login)?;
    lookup.find().or_else(|| {
        let is_known = || lookup.find().is_some();
        let profile = lookup.ask(is_known, |profile| profile.account_key.is_some());
        // Has the account's other logins, or what another render was told
        lookup.find().or_else(|| {
            Some(Account {
                key: profile?.account_key?,
                logins: vec![login.hash.clone()],
            })
        })
    })
}

/// The account's email address, from an earlier lookup.
pub fn known_email(system: &dyn System, login: &Login) -> Option<String> {
    Lookup::new(system, login)?.find_email()
}

/// The account's email address, from an earlier lookup or the API. `None` while
/// that fails.
pub fn look_up_email(system: &dyn System, login: &Login) -> Option<String> {
    let lookup = Lookup::new(system, login)?;
    lookup.find_email().or_else(|| {
        let is_known = || lookup.find_email().is_some();
        match lookup.ask(is_known, |profile| profile.email.is_some()) {
            Some(profile) => profile.email,
            // Another render may have been told
            None => lookup.find_email(),
        }
    })
}

struct Lookup<'a> {
    system: &'a dyn System,
    login: &'a Login,
    directory: PathBuf,
}

impl<'a> Lookup<'a> {
    fn new(system: &'a dyn System, login: &'a Login) -> Option<Self> {
        Some(Lookup {
            system,
            login,
            directory: system.cache_dir()?,
        })
    }

    fn now(&self) -> f64 {
        (self.system.now_ms() / 1000.0).floor()
    }

    fn accounts_path(&self) -> PathBuf {
        self.directory.join("usage-account.json")
    }

    /// A file for this login.
    fn path(&self, extension: &str) -> PathBuf {
        let hash = &self.login.hash;
        self.directory
            .join(format!("account-email-{hash}.{extension}"))
    }

    fn find(&self) -> Option<Account> {
        let entries = self.read_entries();
        let own = |entry: &&Entry| entry.token_hash == self.login.hash;
        let key = entries.iter().find(own)?.account_key.clone();
        let logins = entries
            .into_iter()
            .filter(|entry| entry.account_key == key)
            .map(|entry| entry.token_hash)
            .collect();
        Some(Account { key, logins })
    }

    fn read_entries(&self) -> Vec<Entry> {
        let parse = || {
            let entries = json::parse(&node::read_text(&self.accounts_path())?).ok()?;
            // Serde would read an entry from an array too
            if !entries.as_array()?.iter().all(Value::is_object) {
                return None;
            }
            serde_json::from_value(entries).ok()
        };
        parse()
            .filter(|entries: &Vec<Entry>| entries.iter().all(|e| !e.account_key.is_empty()))
            .unwrap_or_default()
    }

    fn find_email(&self) -> Option<String> {
        let read = |path: &Path| json::parse(&node::read_text(path)?).ok();
        // The email of an entry for this login, `None` for a malformed one
        let email_of = |entry: &Value| {
            let hash = entry.get("tokenHash")?.as_str()?;
            let email = entry
                .get("email")?
                .as_str()
                .filter(|email| !email.is_empty())?;
            Some((hash == self.login.hash).then(|| email.to_owned()))
        };
        let own = read(&self.path("json")).and_then(|entry| email_of(&entry)?);
        own.or_else(|| {
            // Where older versions kept those of all logins
            let entries = read(&self.directory.join("account-email.json"))?;
            let emails: Option<Vec<_>> = entries.as_array()?.iter().map(email_of).collect();
            emails?.into_iter().flatten().next()
        })
    }

    /// Asks the API, unless it is not to be asked now or the answer is known by
    /// then. Holds off the next time if what is wanted isn't in the answer.
    fn ask(
        &self,
        is_known: impl Fn() -> bool,
        has_wanted: impl Fn(&Profile) -> bool,
    ) -> Option<Profile> {
        if self.is_held_off() {
            return None;
        }
        let owner = self.acquire_lease()?;
        let profile = self.ask_as(&owner, is_known, has_wanted);
        if self.owns_lease(&owner) {
            let _ = fs::remove_file(self.path("inflight"));
        }
        profile
    }

    fn ask_as(
        &self,
        owner: &str,
        is_known: impl Fn() -> bool,
        has_wanted: impl Fn(&Profile) -> bool,
    ) -> Option<Profile> {
        // Another render may have been told meanwhile
        if is_known() || self.is_held_off() {
            return None;
        }
        let reply = usage_api::ask(
            self.system,
            usage_api::PROFILE_URL,
            &self.login.access_token,
        );
        if !self.owns_lease(owner) {
            return None;
        }
        let profile = match &reply {
            Reply::Body(body) => parse_profile(body),
            _ => Profile::default(),
        };
        // Failing to keep either only costs asking again
        if let Some(email) = &profile.email {
            self.keep_email(email, owner);
        }
        if let Some(key) = &profile.account_key {
            self.keep_account(key);
        }
        if !has_wanted(&profile) {
            self.hold_off(match reply {
                Reply::RateLimited(seconds) => seconds.min(MAX_LOCK_HORIZON),
                _ => BACKOFF,
            });
        }
        Some(profile)
    }

    fn keep_email(&self, email: &str, owner: &str) {
        let path = self.path("json");
        let temporary = cache_file::with_suffix(&path, &format!(".{owner}.tmp"));
        let hash = Value::from(self.login.hash.as_str());
        let content = format!(r#"{{"tokenHash":{hash},"email":{}}}"#, Value::from(email));
        let written = cache_file::create_private(&temporary, &content)
            .and_then(|()| fs::rename(&temporary, path));
        if written.is_err() {
            let _ = fs::remove_file(temporary);
        }
    }

    fn keep_account(&self, key: &str) {
        let path = self.accounts_path();
        cache_file::update(&path, self.system.now_ms(), || {
            let mut entries = self.read_entries();
            entries.retain(|entry| entry.token_hash != self.login.hash);
            let own = Entry {
                token_hash: self.login.hash.clone(),
                account_key: key.to_owned(),
            };
            entries.insert(0, own);
            entries.truncate(MAX_LOGINS);
            if let Ok(content) = serde_json::to_string(&entries) {
                cache_file::replace(&path, &content, self.system.now_ms());
            }
        });
    }

    /// Until when the API is not to be asked about this login.
    fn held_off_until(&self) -> Option<f64> {
        let lock = json::parse(&node::read_text(&self.path("lock"))?).ok()?;
        let until = lock.get("blockedUntil")?.as_f64()?;
        let now = self.now();
        let is_own = lock.get("tokenHash")?.as_str()? == self.login.hash;
        (is_own && until > now && until <= now + MAX_LOCK_HORIZON).then_some(until)
    }

    fn is_held_off(&self) -> bool {
        self.held_off_until().is_some()
    }

    fn hold_off(&self, seconds: f64) {
        let until = self.now() + seconds;
        let until = until.max(self.held_off_until().unwrap_or(0.0));
        let lock = format!(
            r#"{{"blockedUntil":{},"tokenHash":"{}"}}"#,
            json::number(until),
            self.login.hash
        );
        let _ = fs::write(self.path("lock"), lock);
    }

    /// The name this render holds the lease under, unless another has it.
    fn acquire_lease(&self) -> Option<String> {
        let path = self.path("inflight");
        let _ = fs::create_dir_all(&self.directory);
        let now = self.now();
        let is_stale = match self.read_lease() {
            Some(lease) => lease.expires_at <= now || lease.expires_at > now + BACKOFF,
            None => node::mtime_ms(&path).is_some_and(|ms| (now - ms / 1000.0).abs() > BACKOFF),
        };
        if is_stale {
            let _ = fs::remove_file(&path);
        }
        let owner = node::random_hex() + &node::random_hex();
        let lease = format!(
            r#"{{"owner":"{owner}","expiresAt":{}}}"#,
            json::number(now + BACKOFF)
        );
        cache_file::create_private(&path, &lease).ok()?;
        Some(owner)
    }

    fn read_lease(&self) -> Option<Lease> {
        let lease = json::parse(&node::read_text(&self.path("inflight"))?).ok()?;
        serde_json::from_value(lease).ok()
    }

    fn owns_lease(&self, owner: &str) -> bool {
        self.read_lease()
            .is_some_and(|lease| lease.owner == owner && lease.expires_at > self.now())
    }
}

/// Each organization of an account has a usage of its own, and so a key.
fn parse_profile(body: &str) -> Profile {
    let Ok(profile) = json::parse(body) else {
        return Profile::default();
    };
    let text = |object: &str, key: &str| {
        let text = profile.get(object)?.get(key)?.as_str()?;
        (!text.is_empty()).then(|| text.to_owned())
    };
    let key = || {
        let organization = text("organization", "uuid")?;
        let account = text("account", "uuid")?;
        // Hashed so that no file names them
        let hash = node::sha256_hex(&format!("{organization}/{account}"), 16);
        Some(format!("account:{hash}"))
    };
    Profile {
        email: text("account", "email"),
        account_key: key(),
    }
}

/// Ported from the tests of lookUpUsageAccount in
/// src/utils/__tests__/usage-fetch.test.ts.
#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::test_support::{FakeSystem, set_mtime};

    const NOW: f64 = 2_200_000_000.0;
    const PROFILE: &str =
        r#"{"account":{"uuid":"a","email":"user@example.com"},"organization":{"uuid":"o"}}"#;

    fn login(hash: &str) -> Login {
        Login {
            hash: hash.to_owned(),
            access_token: format!("access-{hash}"),
        }
    }

    fn system() -> FakeSystem {
        let system = FakeSystem::new([]);
        system.set_now(NOW * 1000.0);
        fs::create_dir_all(system.cache_dir().unwrap()).unwrap();
        system
    }

    fn path(system: &FakeSystem, name: &str) -> PathBuf {
        system.cache_dir().unwrap().join(name)
    }

    fn lock(system: &FakeSystem) -> Option<String> {
        node::read_text(&path(system, "account-email-a.lock"))
    }

    fn lock_until(until: f64) -> Option<String> {
        Some(format!(r#"{{"blockedUntil":{until},"tokenHash":"a"}}"#))
    }

    #[test]
    fn asks_once_for_each_login() {
        let system = system();
        system.reply(200, None, PROFILE);
        let first = look_up(&system, &login("a")).unwrap();
        let key = format!("account:{}", node::sha256_hex("o/a", 16));
        assert_eq!((&first.key, &first.logins[..]), (&key, &["a".into()][..]));
        assert_eq!(look_up(&system, &login("a")), Some(first));
        let request = "https://api.anthropic.com/api/oauth/profile Authorization: Bearer access-a";
        assert_eq!(system.requests().len(), 1);
        assert!(system.requests()[0].starts_with(request));

        // After a refresh of the tokens
        system.reply(200, None, PROFILE);
        let refreshed = look_up(&system, &login("b")).unwrap();
        assert_eq!(
            (refreshed.key, refreshed.logins),
            (key, vec!["b".into(), "a".into()])
        );

        assert_eq!(
            node::read_text(&path(&system, "account-email-a.json")).unwrap(),
            r#"{"tokenHash":"a","email":"user@example.com"}"#
        );
        let entries = fs::read_dir(system.cache_dir().unwrap()).unwrap();
        // Two emails and the accounts, without leases, locks or temporary files
        assert_eq!(entries.count(), 3);
    }

    #[test]
    fn tells_accounts_and_organizations_apart() {
        let key = |account: &str, organization: &str| {
            let profile = format!(
                r#"{{"account":{{"uuid":"{account}"}},"organization":{{"uuid":"{organization}"}}}}"#
            );
            parse_profile(&profile).account_key.unwrap()
        };
        assert_ne!(key("a", "o"), key("a", "p"));
        assert_ne!(key("a", "o"), key("b", "o"));
    }

    #[test]
    fn holds_off_after_a_failure() {
        for (status, retry_after, body, seconds) in [
            (401, None, "", 30.0),
            (200, None, "{", 30.0),
            (200, None, r#"{"account":{"uuid":"a"}}"#, 30.0),
            (
                200,
                None,
                r#"{"account":{"uuid":"a"},"organization":{"uuid":""}}"#,
                30.0,
            ),
            (429, Some("120"), "", 120.0),
            (429, Some("172800"), "", 86_400.0),
        ] {
            let system = system();
            system.reply(status, retry_after, body);
            assert_eq!(look_up(&system, &login("a")), None);
            assert_eq!(lock(&system), lock_until(NOW + seconds));
            system.set_now((NOW + seconds - 1.0) * 1000.0);
            assert_eq!(look_up(&system, &login("a")), None);
            // Another login is asked about, and this one after a while
            system.reply(200, None, PROFILE);
            assert!(look_up(&system, &login("b")).is_some());
            system.set_now((NOW + seconds) * 1000.0);
            system.reply(200, None, PROFILE);
            assert!(look_up(&system, &login("a")).is_some());
        }
    }

    #[test]
    fn keeps_the_email_without_an_account() {
        let system = system();
        system.reply(200, None, r#"{"account":{"email":"user@example.com"}}"#);
        assert_eq!(look_up(&system, &login("a")), None);
        assert!(path(&system, "account-email-a.json").exists());
        assert_eq!(lock(&system), lock_until(NOW + 30.0));
    }

    #[test]
    fn answers_the_email_and_the_account_from_one_request() {
        for asks_email_first in [true, false] {
            let system = system();
            system.reply(200, None, PROFILE);
            if asks_email_first {
                look_up_email(&system, &login("a")).unwrap();
            }
            assert!(look_up(&system, &login("a")).is_some());
            let email = look_up_email(&system, &login("a"));
            assert_eq!(email.as_deref(), Some("user@example.com"));
            assert_eq!(system.requests().len(), 1);
        }
    }

    #[test]
    fn needs_no_account_for_the_email() {
        let system = system();
        system.reply(200, None, r#"{"account":{"email":"user@example.com"}}"#);
        let email = look_up_email(&system, &login("a"));
        assert_eq!(email.as_deref(), Some("user@example.com"));
        assert_eq!(lock(&system), None);
    }

    #[test]
    fn asks_again_for_an_email_that_is_missing() {
        for (status, retry_after, body, seconds) in [
            (401, None, "", 30.0),
            (200, None, r#"{"account":{"email":""}}"#, 30.0),
            (200, None, r#"{"account":null}"#, 30.0),
            (429, Some("120"), "", 120.0),
        ] {
            let system = system();
            system.reply(status, retry_after, body);
            assert_eq!(look_up_email(&system, &login("a")), None);
            assert_eq!(lock(&system), lock_until(NOW + seconds));
            assert_eq!(look_up_email(&system, &login("a")), None);
            system.set_now((NOW + seconds) * 1000.0);
            system.reply(200, None, PROFILE);
            assert!(look_up_email(&system, &login("a")).is_some());
        }
    }

    #[test]
    fn finds_the_email_that_an_older_version_kept() {
        let system = system();
        let old = path(&system, "account-email.json");
        let entries = r#"[{"tokenHash":"b","email":"b@example.com"},{"tokenHash":"a","email":"a@example.com"}]"#;
        fs::write(&old, entries).unwrap();
        // One of another login doesn't count
        fs::write(
            path(&system, "account-email-a.json"),
            r#"{"tokenHash":"b","email":"c"}"#,
        )
        .unwrap();
        let email = look_up_email(&system, &login("a"));
        assert_eq!(email.as_deref(), Some("a@example.com"));
        assert_eq!(node::read_text(&old).unwrap(), entries);
        fs::write(&old, r#"[{"tokenHash":"a","email":"a@example.com"},{}]"#).unwrap();
        system.reply(200, None, PROFILE);
        let email = look_up_email(&system, &login("a"));
        assert_eq!(email.as_deref(), Some("user@example.com"));
    }

    #[test]
    fn ignores_a_lock_too_far_ahead() {
        let system = system();
        let lock = lock_until(NOW + 172_800.0).unwrap();
        fs::write(path(&system, "account-email-a.lock"), lock).unwrap();
        system.reply(200, None, PROFILE);
        assert!(look_up(&system, &login("a")).is_some());
    }

    #[test]
    fn leaves_asking_to_the_render_with_the_lease() {
        for (lease, age, is_held) in [
            (r#"{"owner":"x","expiresAt":2200000030}"#, 99, true),
            (r#"{"owner":"x","expiresAt":2200000031}"#, 0, false),
            (r#"{"owner":"x","expiresAt":2200000000}"#, 0, false),
            ("", 30, true),
            ("", 31, false),
        ] {
            let system = system();
            let path = path(&system, "account-email-a.inflight");
            fs::write(&path, lease).unwrap();
            set_mtime(&path, Duration::from_secs(NOW as u64 - age));
            if !is_held {
                system.reply(200, None, PROFILE);
            }
            assert_eq!(look_up(&system, &login("a")).is_none(), is_held, "{lease}");
            assert_eq!(path.exists(), is_held);
        }
    }

    #[test]
    fn remembers_a_number_of_logins() {
        let system = system();
        let entry = |i| format!(r#"{{"tokenHash":"{i}","accountKey":"k"}}"#);
        let entries: Vec<_> = (0..32).map(entry).collect();
        let accounts = path(&system, "usage-account.json");
        fs::write(&accounts, format!("[{}]", entries.join(","))).unwrap();
        assert_eq!(look_up(&system, &login("3")).unwrap().logins.len(), 32);
        system.reply(200, None, PROFILE);
        look_up(&system, &login("a")).unwrap();
        let kept = node::read_text(&accounts).unwrap();
        assert!(kept.starts_with(r#"[{"tokenHash":"a","accountKey":"account:"#));
        assert!(kept.ends_with(r#"{"tokenHash":"30","accountKey":"k"}]"#));
    }
}
