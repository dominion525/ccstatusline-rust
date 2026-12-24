//! The login that Claude Code saved: in the keychain on macOS, else in a file.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::Error;
use crate::js;
use crate::json;
use crate::node;
use crate::system::{Invocation, RunError, System};

const KEYCHAIN_SERVICE: &str = "Claude Code-credentials";

/// The most output taken from a dump of the whole keychain.
const MAX_DUMP_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credentials {
    pub access_token: String,
    pub refresh_token: Option<String>,
}

/// Where the credentials of the user's Claude Code profile are.
#[derive(Debug, PartialEq, Eq)]
pub struct Store {
    pub config_dir: String,
    /// The keychain service of a profile with a config directory of its own.
    pub profile_service: Option<String>,
}

impl Store {
    pub fn locate(system: &dyn System) -> Result<Self, Error> {
        let config_dir = config_dir(system).ok_or(Error::UnsupportedConfigDir)?;
        Ok(Store {
            config_dir: config_dir.to_string_lossy().into_owned(),
            profile_service: profile_service(system)?,
        })
    }

    pub fn credentials(&self, system: &dyn System) -> Option<Credentials> {
        if system.is_macos()
            && let Ok(credentials) = self.read_keychain(system)
        {
            return Some(credentials);
        }
        let path = Path::new(&self.config_dir).join(".credentials.json");
        parse_credentials(&node::read_text(&path)?)
    }

    /// Fails with `TimedOut` as soon as one lookup does: the keychain may be
    /// waiting for the user to unlock it, and so would the next lookups.
    fn read_keychain(&self, system: &dyn System) -> Result<Credentials, RunError> {
        // Without its own item, the others belong to other profiles
        if let Some(service) = &self.profile_service {
            return read_service(system, service, None);
        }

        let plain = read_service(system, KEYCHAIN_SERVICE, None);
        if plain != Err(RunError::Failed) {
            return plain;
        }
        // Several items can share the service. Claude Code's own is under the
        // user's name.
        if let Some(username) = system.username() {
            let own = read_service(system, KEYCHAIN_SERVICE, Some(&username));
            if own != Err(RunError::Failed) {
                return own;
            }
        }
        let dump = system.run(&Invocation {
            max_output_bytes: MAX_DUMP_BYTES,
            ..Invocation::new("security", &["dump-keychain"])
        })?;
        for service in profile_services(&dump) {
            let found = read_service(system, &service, None);
            if found != Err(RunError::Failed) {
                return found;
            }
        }
        Err(RunError::Failed)
    }
}

/// Claude Code's config directory.
pub fn config_dir(system: &dyn System) -> Option<PathBuf> {
    let current = std::env::current_dir().unwrap_or_default();
    if let Some(configured) = system.env("CLAUDE_CONFIG_DIR")
        && !configured.is_empty()
    {
        let resolved = node::resolve(&current, &configured);
        // One yet to be made counts, but not a file
        if resolved.is_dir() || !resolved.exists() {
            return Some(resolved);
        }
    }
    let home = system.home_dir()?;
    Some(node::resolve(&current, home.to_str()?).join(".claude"))
}

/// Claude Code names the service after the variable's value as it stands, in
/// Unicode's composed form (NFC).
fn profile_service(system: &dyn System) -> Result<Option<String>, Error> {
    let directory = system
        .env("CLAUDE_SECURESTORAGE_CONFIG_DIR")
        .or_else(|| system.env("CLAUDE_CONFIG_DIR"))
        .unwrap_or_default();
    if directory.is_empty() {
        return Ok(None);
    }
    // Elsewhere, the name only tells one profile from another
    if system.is_macos() && !directory.chars().all(is_surely_composed) {
        return Err(Error::UnsupportedConfigDir);
    }
    let suffix = node::sha256_hex(&directory, 8);
    Ok(Some(format!("{KEYCHAIN_SERVICE}-{suffix}")))
}

/// Whether text of such characters is in NFC already. The ranges have all of
/// Latin, kana without combining marks, common kanji and Hangul syllables.
fn is_surely_composed(c: char) -> bool {
    matches!(c,
        '\0'..='\u{2ff}'
        | '\u{3040}'..='\u{3098}'
        | '\u{309b}'..='\u{30ff}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7a3}')
}

fn read_service(
    system: &dyn System,
    service: &str,
    account: Option<&str>,
) -> Result<Credentials, RunError> {
    let mut args = vec!["find-generic-password", "-s", service];
    if let Some(account) = account {
        args.extend(["-a", account]);
    }
    args.push("-w");
    let secret = system.run(&Invocation::new("security", &args))?;
    parse_credentials(js::trim(&secret)).ok_or(RunError::Failed)
}

fn parse_credentials(text: &str) -> Option<Credentials> {
    let root = json::parse(text).ok()?;
    let login = root.as_object()?.get("claudeAiOauth")?.as_object()?;
    let token = |key| match login.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(token)) => Some(Some(token.clone()).filter(|t| !t.is_empty())),
        Some(_) => None,
    };
    let refresh_token = token("refreshToken")?;
    Some(Credentials {
        access_token: token("accessToken")??,
        refresh_token,
    })
}

/// The services of other profiles in what `security dump-keychain` prints, the
/// last modified first.
fn profile_services(dump: &str) -> Vec<String> {
    // By service, when it was modified and where it was listed
    let mut found: HashMap<&str, (Reverse<Option<String>>, usize)> = HashMap::new();
    let mut count = 0;
    for item in keychain_items(dump) {
        let Some(service) = attribute_values(item, "\"svce\"<blob>=").find_map(quoted) else {
            continue;
        };
        if !service.starts_with(KEYCHAIN_SERVICE) || service == KEYCHAIN_SERVICE {
            continue;
        }
        let rank = (Reverse(modified_at(item)), count);
        count += 1;
        found
            .entry(service)
            .and_modify(|best| *best = rank.clone().min(best.clone()))
            .or_insert(rank);
    }
    let mut services: Vec<_> = found.into_iter().collect();
    services.sort_by(|(_, a), (_, b)| a.cmp(b));
    services.into_iter().map(|(s, _)| s.to_owned()).collect()
}

/// The dump, cut before each line that starts with `keychain:` and a space.
fn keychain_items(dump: &str) -> impl Iterator<Item = &str> {
    const START: &str = "keychain:";
    let mut starts: Vec<usize> = dump
        .match_indices(START)
        .map(|(index, _)| index)
        .filter(|&index| {
            dump[..index].ends_with(js::is_line_terminator)
                && dump[index + START.len()..].starts_with(js::is_whitespace)
        })
        .collect();
    starts.insert(0, 0);
    starts.push(dump.len());
    (1..starts.len()).map(move |i| &dump[starts[i - 1]..starts[i]])
}

/// What follows each occurrence of the attribute's name.
fn attribute_values<'a>(item: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> {
    item.match_indices(name)
        .map(move |(index, _)| &item[index + name.len()..])
}

/// The text in the quotes that the value starts with, unless it is empty.
fn quoted(value: &str) -> Option<&str> {
    let (text, _) = value.strip_prefix('"')?.split_once('"')?;
    (!text.is_empty()).then_some(text)
}

/// `security` prints the time in hexadecimal, as text or as both.
fn modified_at(item: &str) -> Option<String> {
    fn hex_digits(value: &str) -> Option<(&str, &str)> {
        let digits = value.strip_prefix("0x")?;
        let rest = digits.trim_start_matches(|c: char| c.is_ascii_hexdigit());
        let digits = &digits[..digits.len() - rest.len()];
        (!digits.is_empty()).then_some((digits, rest))
    }

    let values = || attribute_values(item, "\"mdat\"<timedate>=");
    let as_text = values().find_map(|value| {
        quoted(value).or_else(|| {
            let (_, rest) = hex_digits(value)?;
            let text = rest.trim_start_matches(js::is_whitespace);
            (text.len() < rest.len()).then(|| quoted(text))?
        })
    });
    as_text.and_then(parse_time).or_else(|| {
        let (digits, _) = values().find_map(hex_digits)?;
        if digits.len() % 2 != 0 {
            return None;
        }
        let bytes = (0..digits.len()).step_by(2);
        let decoded: Option<String> = bytes
            .map(|i| {
                u8::from_str_radix(&digits[i..i + 2], 16)
                    .ok()
                    .map(char::from)
            })
            .collect();
        parse_time(&decoded?)
    })
}

/// A time such as `20240101010101Z`, which sorts as text.
fn parse_time(text: &str) -> Option<String> {
    let text = text.replace("\\000", "").replace('\0', "");
    let text = js::trim(&text);
    let digits = text.strip_suffix('Z')?;
    (digits.len() == 14 && digits.bytes().all(|b| b.is_ascii_digit())).then(|| text.to_owned())
}

/// Ported from src/utils/__tests__/usage-token.test.ts.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::FakeSystem;

    const FIND: &str = "security find-generic-password -s Claude Code-credentials -w";
    const FIND_OWN: &str =
        "security find-generic-password -s Claude Code-credentials -a testuser -w";
    const DUMP: &str = "security dump-keychain";
    const MISS: Result<&str, RunError> = Err(RunError::Failed);
    const TIMEOUT: Result<&str, RunError> = Err(RunError::TimedOut);

    fn payload(token: &str) -> String {
        format!(
            r#"{{"claudeAiOauth":{{"accessToken":"{token}","refreshToken":"{token}-refresh"}}}}"#
        )
    }

    fn item(service: &str, modified: &str) -> String {
        format!(
            "keychain: \"/k/login.keychain-db\"\nversion: 512\nclass: \"genp\"\nattributes:\n    \"svce\"<blob>=\"{service}\"\n{modified}\n"
        )
    }

    fn quoted_time(time: &str) -> String {
        format!("    \"mdat\"<timedate>=\"{time}\"")
    }

    fn mac<const N: usize>(results: [Result<&str, RunError>; N]) -> FakeSystem {
        let mut system = FakeSystem::with_results(results);
        system.set_macos("testuser");
        system
    }

    /// The access token found, after checking the refresh token beside it.
    fn token(system: &FakeSystem) -> Option<String> {
        let found = Store::locate(system).unwrap().credentials(system)?;
        assert_eq!(
            found.refresh_token,
            Some(format!("{}-refresh", found.access_token))
        );
        Some(found.access_token)
    }

    fn write_file(system: &FakeSystem, content: &str) {
        let directory = PathBuf::from(Store::locate(system).unwrap().config_dir);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join(".credentials.json"), content).unwrap();
    }

    #[test]
    fn lists_services_by_their_last_change() {
        let dump = [
            item(KEYCHAIN_SERVICE, &quoted_time("20240101010101Z")),
            item(
                "Claude Code-credentials-old",
                &quoted_time("20240201010101Z"),
            ),
            item(
                "Claude Code-credentials-new",
                &quoted_time("20240301010101Z"),
            ),
            item("Another", &quoted_time("20240401010101Z")),
        ]
        .concat();
        assert_eq!(
            profile_services(&dump),
            ["Claude Code-credentials-new", "Claude Code-credentials-old"]
        );
    }

    #[test]
    fn lists_services_without_a_time_last_in_their_order() {
        let dump = [
            item("Claude Code-credentials-first", ""),
            item(
                "Claude Code-credentials-second",
                "    \"mdat\"<timedate>=0x32303234303430313031303130315A00",
            ),
            item("Claude Code-credentials-third", ""),
            item("Claude Code-credentials-first", ""),
        ]
        .concat();
        assert_eq!(
            profile_services(&dump),
            [
                "Claude Code-credentials-second",
                "Claude Code-credentials-first",
                "Claude Code-credentials-third"
            ]
        );
    }

    #[test]
    fn ranks_a_repeated_service_by_its_latest_change() {
        let dump = [
            item("Claude Code-credentials-a", &quoted_time("20240101010101Z")),
            item("Claude Code-credentials-b", &quoted_time("20240201010101Z")),
            item("Claude Code-credentials-a", &quoted_time("20240301010101Z")),
        ]
        .concat();
        assert_eq!(
            profile_services(&dump),
            ["Claude Code-credentials-a", "Claude Code-credentials-b"]
        );
    }

    #[test]
    fn reads_every_form_of_a_time() {
        let hex = "0x32303234303430313031303130315A00";
        for (value, expected) in [
            ("\"20240401010101Z\\000\"".to_owned(), true),
            (format!("{hex}  \"20240401010101Z\\000\""), true),
            (hex.to_owned(), true),
            // Falls back on the number when the text is no time
            (format!("{hex} \"x\""), true),
            ("\"2024\"".to_owned(), false),
            ("0x323".to_owned(), false),
            ("<NULL>".to_owned(), false),
        ] {
            let found = modified_at(&format!("\"mdat\"<timedate>={value}\n"));
            let expected = expected.then(|| "20240401010101Z".to_owned());
            assert_eq!(found, expected, "{value}");
        }
    }

    #[test]
    fn prefers_the_plain_service() {
        let system = mac([Ok(&payload("exact"))]);
        write_file(&system, &payload("file"));
        assert_eq!(token(&system).as_deref(), Some("exact"));
        assert_eq!(system.commands(), [FIND]);
    }

    #[test]
    fn reads_the_users_own_item_when_the_first_has_no_login() {
        let system = mac([Ok(r#"{"mcpOAuth":{"some":"value"}}"#), Ok(&payload("own"))]);
        assert_eq!(token(&system).as_deref(), Some("own"));
        assert_eq!(system.commands(), [FIND, FIND_OWN]);
    }

    #[test]
    fn skips_the_users_own_item_when_the_name_is_unknown() {
        let mut system = FakeSystem::with_results([MISS, Ok("")]);
        system.set_macos("");
        write_file(&system, &payload("file"));
        assert_eq!(token(&system).as_deref(), Some("file"));
        assert_eq!(system.commands(), [FIND, DUMP]);
    }

    #[test]
    fn tries_the_services_of_other_profiles_then_the_file() {
        let dump = item("Claude Code-credentials-x", "");
        let find_other = "security find-generic-password -s Claude Code-credentials-x -w";
        for (other, expected) in [(payload("other"), "other"), ("not-json".to_owned(), "file")] {
            let system = mac([MISS, MISS, Ok(&dump), Ok(&other)]);
            write_file(&system, &payload("file"));
            assert_eq!(token(&system).as_deref(), Some(expected));
            assert_eq!(system.commands(), [FIND, FIND_OWN, DUMP, find_other]);
        }
    }

    #[test]
    fn goes_to_the_file_once_a_lookup_times_out() {
        let dump = item("Claude Code-credentials-x", "") + &item("Claude Code-credentials-y", "");
        let systems = [
            (mac([TIMEOUT]), 1),
            (mac([MISS, TIMEOUT]), 2),
            (mac([MISS, MISS, TIMEOUT]), 3),
            (mac([MISS, MISS, Ok(&dump), TIMEOUT]), 4),
        ];
        for (system, calls) in systems {
            write_file(&system, &payload("file"));
            assert_eq!(token(&system).as_deref(), Some("file"));
            assert_eq!(system.calls().len(), calls);
        }
    }

    #[test]
    fn uses_only_the_file_elsewhere() {
        let system = FakeSystem::new([]);
        assert_eq!(token(&system), None);
        write_file(&system, &payload("file"));
        assert_eq!(token(&system).as_deref(), Some("file"));
    }

    #[test]
    fn reads_only_its_own_item_for_a_profile() {
        for (result, expected) in [
            (Ok(payload("profile")), "profile"),
            (Err(RunError::Failed), "file"),
            (Err(RunError::TimedOut), "file"),
        ] {
            let mut system = mac([result.as_deref().map_err(|error| *error)]);
            let directory = system.home_dir().unwrap().join("profile");
            let directory = directory.to_str().unwrap();
            system.set_env("CLAUDE_CONFIG_DIR", directory);
            write_file(&system, &payload("file"));
            assert_eq!(token(&system).as_deref(), Some(expected));
            let suffix = node::sha256_hex(directory, 8);
            assert_eq!(
                system.commands(),
                [format!(
                    "security find-generic-password -s Claude Code-credentials-{suffix} -w"
                )]
            );
        }
    }

    // The suffix is from Node:
    // createHash('sha256').update('/fake/claude').digest('hex').slice(0, 8)
    #[test]
    fn names_the_service_after_the_variables() {
        let service = |variables: &[(&'static str, &str)]| {
            let mut system = FakeSystem::new([]);
            system.set_macos("user");
            for (name, value) in variables {
                system.set_env(name, value);
            }
            profile_service(&system)
        };
        let named = |suffix: &str| Ok(Some(format!("Claude Code-credentials-{suffix}")));
        assert_eq!(service(&[]), Ok(None));
        assert_eq!(service(&[("CLAUDE_CONFIG_DIR", "")]), Ok(None));
        assert_eq!(
            service(&[("CLAUDE_CONFIG_DIR", "/fake/claude")]),
            named("453595d3")
        );
        assert_eq!(
            service(&[
                ("CLAUDE_SECURESTORAGE_CONFIG_DIR", "/fake/claude"),
                ("CLAUDE_CONFIG_DIR", "/x")
            ]),
            named("453595d3")
        );
        assert_eq!(
            service(&[
                ("CLAUDE_SECURESTORAGE_CONFIG_DIR", ""),
                ("CLAUDE_CONFIG_DIR", "/x")
            ]),
            Ok(None)
        );
        assert_eq!(
            service(&[("CLAUDE_CONFIG_DIR", "/設定/ガ")]),
            named("036670bb")
        );
        // Decomposed, which the original composes
        assert_eq!(
            service(&[("CLAUDE_CONFIG_DIR", "/カ\u{3099}")]),
            Err(Error::UnsupportedConfigDir)
        );
        // There is no keychain to ask
        let mut elsewhere = FakeSystem::new([]);
        elsewhere.set_env("CLAUDE_CONFIG_DIR", "/カ\u{3099}");
        assert!(profile_service(&elsewhere).is_ok());
    }

    #[test]
    fn finds_the_config_directory() {
        let mut system = FakeSystem::new([]);
        let home = system.home_dir().unwrap();
        let default = home.join(".claude");
        std::fs::write(home.join("file"), "").unwrap();
        for (configured, expected) in [
            (String::new(), default.clone()),
            (format!("{}/x/../new/", home.display()), home.join("new")),
            (home.display().to_string(), home.clone()),
            (home.join("file").display().to_string(), default.clone()),
        ] {
            system.set_env("CLAUDE_CONFIG_DIR", &configured);
            assert_eq!(config_dir(&system), Some(expected), "{configured}");
        }
    }

    #[test]
    fn rejects_malformed_credentials() {
        for text in [
            "",
            "[]",
            "{}",
            r#"{"claudeAiOauth":null}"#,
            r#"{"claudeAiOauth":{}}"#,
            r#"{"claudeAiOauth":{"accessToken":""}}"#,
            r#"{"claudeAiOauth":{"accessToken":null}}"#,
            r#"{"claudeAiOauth":{"accessToken":1}}"#,
            r#"{"claudeAiOauth":{"accessToken":"a","refreshToken":1}}"#,
        ] {
            assert_eq!(parse_credentials(text), None, "{text}");
        }
        for refresh in ["", r#","refreshToken":null"#, r#","refreshToken":"""#] {
            let text = format!(r#"{{"claudeAiOauth":{{"accessToken":"a"{refresh}}}}}"#);
            let expected = Credentials {
                access_token: "a".into(),
                refresh_token: None,
            };
            assert_eq!(parse_credentials(&text), Some(expected), "{text}");
        }
    }
}
