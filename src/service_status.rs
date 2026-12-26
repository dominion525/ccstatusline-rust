//! Whether Claude is up, as its status page says. The answer is kept in the
//! files the original keeps it in.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::http::{Request, extra_certificates, proxy_url};
use crate::system::System;
use crate::{cache_file, js, json, node};

pub const PAGE_URL: &str = "https://status.claude.com";
const HOST: &str = "status.claude.com";
const STATUS_URL: &str = "https://status.claude.com/api/v2/status.json";
const INCIDENTS_URL: &str = "https://status.claude.com/api/v2/incidents.json";
const TIMEOUT: Duration = Duration::from_secs(5);

/// How long an answer is current, in seconds.
const MAX_AGE: f64 = 300.0;
/// How long one stands in while there is no newer.
const MAX_STALE_AGE: f64 = 3600.0;
/// How long to wait after a failure, or for another render that is asking.
const BACKOFF: f64 = 30.0;

/// The history has the last 48 hours.
const BUCKETS: usize = 8;
const BUCKET_MS: f64 = 6.0 * 60.0 * 60.0 * 1000.0;

/// From the least to the worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Impact {
    Minor,
    Major,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Incident {
    impact: Impact,
    #[serde(serialize_with = "serialize_ms")]
    start_ms: f64,
    /// `None` while it goes on.
    #[serde(
        serialize_with = "serialize_end",
        deserialize_with = "Option::deserialize"
    )]
    end_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceStatus {
    #[serde(serialize_with = "serialize_ms")]
    fetched_at: f64,
    pub indicator: Option<String>,
    incidents: Option<Vec<Incident>>,
    /// Whether the incidents were asked for.
    incidents_queried: bool,
}

fn serialize_ms<S: serde::Serializer>(ms: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    json::number(*ms).serialize(serializer)
}

fn serialize_end<S: serde::Serializer>(ms: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
    ms.map(json::number).serialize(serializer)
}

impl ServiceStatus {
    /// Of a time when Claude is up, after incidents of each impact.
    pub fn sample(now_ms: f64) -> Self {
        let incident = |(impact, bucket): (Impact, usize)| {
            let start_ms = now_ms - (BUCKETS - bucket) as f64 * BUCKET_MS;
            Incident {
                impact,
                start_ms,
                end_ms: Some(start_ms + BUCKET_MS),
            }
        };
        let incidents = [
            (Impact::Minor, 2),
            (Impact::Major, 4),
            (Impact::Critical, 6),
        ];
        ServiceStatus {
            fetched_at: now_ms,
            indicator: Some("none".into()),
            incidents: Some(incidents.map(incident).into()),
            incidents_queried: true,
        }
    }

    /// The worst impact in each part of the last 48 hours, the oldest first.
    pub fn history(&self, now_ms: f64) -> [Option<Impact>; BUCKETS] {
        let incidents = self.incidents.as_deref().unwrap_or_default();
        std::array::from_fn(|index| {
            let start = now_ms - (BUCKETS - index) as f64 * BUCKET_MS;
            let end = start + BUCKET_MS;
            let overlapping = incidents.iter().filter(|incident| {
                incident.start_ms < end && incident.end_ms.unwrap_or(now_ms) > start
            });
            overlapping.map(|incident| incident.impact).max()
        })
    }
}

/// The status that an earlier render was told, while it is current.
pub fn known(system: &dyn System, needs_incidents: bool) -> Option<ServiceStatus> {
    Lookup::new(system, needs_incidents)?.read_within(MAX_AGE)
}

/// The status, from an earlier render or the page. `None` while that fails and
/// what is known is too old.
pub fn load(system: &dyn System, needs_incidents: bool) -> Option<ServiceStatus> {
    let lookup = Lookup::new(system, needs_incidents)?;
    lookup
        .read_within(MAX_AGE)
        .or_else(|| lookup.ask())
        .or_else(|| lookup.read_within(MAX_STALE_AGE))
}

struct Lookup<'a> {
    system: &'a dyn System,
    needs_incidents: bool,
    directory: PathBuf,
    now_ms: f64,
}

impl<'a> Lookup<'a> {
    fn new(system: &'a dyn System, needs_incidents: bool) -> Option<Self> {
        Some(Lookup {
            system,
            needs_incidents,
            directory: system.cache_dir()?,
            now_ms: system.now_ms(),
        })
    }

    fn path(&self, extension: &str) -> PathBuf {
        self.directory.join(format!("claude-status.{extension}"))
    }

    /// The kept status, if it has all that is needed.
    fn read(&self) -> Option<ServiceStatus> {
        let status = json::read(&self.path("json"))?;
        // Serde would read either from an array too
        let incidents = status
            .as_object()?
            .get("incidents")
            .and_then(Value::as_array);
        if !incidents.is_none_or(|incidents| incidents.iter().all(Value::is_object)) {
            return None;
        }
        let status: ServiceStatus = serde_json::from_value(status).ok()?;
        (status.incidents_queried || !self.needs_incidents).then_some(status)
    }

    /// Clocks that share a home directory can be a little apart, so a time ahead
    /// of now counts too.
    fn is_near(&self, ms: f64, seconds: f64) -> bool {
        ((self.now_ms / 1000.0).floor() - (ms / 1000.0).floor()).abs() < seconds
    }

    fn read_within(&self, seconds: f64) -> Option<ServiceStatus> {
        self.read()
            .filter(|status| self.is_near(status.fetched_at, seconds))
    }

    fn is_recent(&self, path: &Path) -> bool {
        node::mtime_ms(path).is_some_and(|ms| self.is_near(ms, BACKOFF))
    }

    /// Asks the page, unless that failed lately or another render is at it.
    fn ask(&self) -> Option<ServiceStatus> {
        if self.is_recent(&self.path("lock")) {
            return None;
        }
        let claim = self.claim()?;
        let status = self.ask_with_claim();
        self.release(&claim);
        status
    }

    fn ask_with_claim(&self) -> Option<ServiceStatus> {
        // Another render may have finished meanwhile
        let latest = self.read_within(MAX_AGE);
        if latest.is_some() || self.is_recent(&self.path("lock")) {
            return latest;
        }
        let status = self.fetch();
        match &status {
            Some(status) => {
                // Failing to only costs asking again
                if let Ok(content) = serde_json::to_string(status) {
                    cache_file::replace(&self.path("json"), &content, self.now_ms);
                }
            }
            None => {
                let _ = fs::write(self.path("lock"), "");
            }
        }
        status
    }

    fn fetch(&self) -> Option<ServiceStatus> {
        let proxy = proxy_url(self.system, HOST);
        let extra_certificates = extra_certificates(self.system);
        let request = |url| Request {
            url,
            headers: &[],
            proxy: proxy.as_deref(),
            extra_certificates: extra_certificates.as_deref(),
            timeout: TIMEOUT,
        };
        let mut requests = vec![request(STATUS_URL)];
        if self.needs_incidents {
            requests.push(request(INCIDENTS_URL));
        }
        let mut bodies = (self.system.http_get_all(&requests).into_iter()).map(|response| {
            response
                .filter(|response| response.status == 200)
                .map(|response| response.body)
        });
        let indicator = parse_status(&bodies.next()??)?;
        let incidents = match bodies.next() {
            Some(body) => Some(parse_incidents(&body?)?),
            None => None,
        };
        Some(ServiceStatus {
            fetched_at: self.now_ms,
            indicator: Some(indicator),
            incidents,
            incidents_queried: self.needs_incidents,
        })
    }

    /// Takes the right to ask, by the name that `release` needs. A directory
    /// can't be renamed onto one that isn't empty, so only one render gets it.
    fn claim(&self) -> Option<String> {
        let _ = fs::create_dir_all(&self.directory);
        let name = format!("claude-status.inflight-{}", node::random_hex());
        let staged = self.directory.join(&name);
        fs::create_dir(&staged).ok()?;
        let is_claimed = fs::write(staged.join(&name), "").is_ok() && self.publish(&staged);
        if !is_claimed {
            let _ = fs::remove_file(staged.join(&name));
            let _ = fs::remove_dir(&staged);
        }
        is_claimed.then_some(name)
    }

    fn publish(&self, staged: &Path) -> bool {
        let path = self.path("inflight");
        for _ in 0..2 {
            match fs::rename(staged, &path) {
                Ok(()) => return true,
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::AlreadyExists | ErrorKind::DirectoryNotEmpty
                    ) => {}
                Err(_) => return false,
            }
            let holder = fs::read_dir(&path)
                .ok()
                .and_then(|mut entries| entries.next()?.ok());
            let Some(holder) = holder else {
                return false;
            };
            let claimed_at = node::mtime_ms(&holder.path());
            if claimed_at.is_none_or(|ms| self.is_near(ms, BACKOFF)) {
                return false;
            }
            self.release(&holder.file_name().to_string_lossy());
        }
        false
    }

    /// Leaves a newer claim in place, as that has another name.
    fn release(&self, name: &str) {
        let path = self.path("inflight");
        if fs::remove_file(path.join(name)).is_ok() {
            let _ = fs::remove_dir(path);
        }
    }
}

fn parse_status(body: &str) -> Option<String> {
    let body = json::parse(body).ok()?;
    let indicator = body.get("status")?.get("indicator")?.as_str()?;
    Some(indicator.to_owned())
}

/// The incidents with an impact and a start. `None` if any value is of a wrong
/// type.
fn parse_incidents(body: &str) -> Option<Vec<Incident>> {
    let Value::Object(body) = json::parse(body).ok()? else {
        return None;
    };
    let Some(incidents) = json::optional(&body, "incidents", Value::as_array)? else {
        return Some(Vec::new());
    };
    let parsed: Option<Vec<_>> = incidents
        .iter()
        .map(|incident| parse_incident(incident.as_object()?))
        .collect();
    Some(parsed?.into_iter().flatten().collect())
}

fn parse_incident(incident: &Map<String, Value>) -> Option<Option<Incident>> {
    let text = |key| json::optional(incident, key, Value::as_str);
    let impact = match text("impact")? {
        Some("minor") => Some(Impact::Minor),
        Some("major") => Some(Impact::Major),
        Some("critical") => Some(Impact::Critical),
        _ => None,
    };
    let time = |key| Some(text(key)?.and_then(js::parse_date));
    let (started, created, end_ms) = (
        time("started_at")?,
        time("created_at")?,
        time("resolved_at")?,
    );
    Some(
        impact
            .zip(started.or(created))
            .map(|(impact, start_ms)| Incident {
                impact,
                start_ms,
                end_ms,
            }),
    )
}

/// Ported from src/utils/__tests__/claude-service-status.test.ts and
/// claude-service-status-cache.test.ts.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, set_mtime};
    use Impact::{Critical, Major, Minor};

    const NOW: f64 = 2_200_000_000.0;
    const HOUR: f64 = 3_600_000.0;
    const UP: &str = r#"{"status":{"indicator":"none"}}"#;

    fn system() -> FakeSystem {
        let system = FakeSystem::new([]);
        system.set_now(NOW * 1000.0);
        fs::create_dir_all(system.cache_dir().unwrap()).unwrap();
        system
    }

    fn path(system: &FakeSystem, name: &str) -> PathBuf {
        system.cache_dir().unwrap().join(name)
    }

    /// Keeps a status that is as old as given, in seconds.
    fn keep(system: &FakeSystem, age: f64, rest: &str) {
        let status = format!(
            r#"{{"fetchedAt":{},"indicator":"minor",{rest}}}"#,
            (NOW - age) * 1000.0
        );
        fs::write(path(system, "claude-status.json"), status).unwrap();
    }

    fn indicator(system: &FakeSystem) -> Option<String> {
        load(system, false)?.indicator
    }

    fn with_incidents(incidents: &[(Impact, f64, Option<f64>)]) -> ServiceStatus {
        let ago = |hours: f64| NOW * 1000.0 - hours * HOUR;
        ServiceStatus {
            fetched_at: 0.0,
            indicator: None,
            incidents: Some(
                (incidents.iter())
                    .map(|&(impact, start, end)| Incident {
                        impact,
                        start_ms: ago(start),
                        end_ms: end.map(ago),
                    })
                    .collect(),
            ),
            incidents_queried: true,
        }
    }

    #[test]
    fn finds_the_worst_impact_of_each_part_of_the_history() {
        let none = None;
        for (incidents, expected) in [
            (vec![], [none; 8]),
            (
                vec![(Minor, 13.0, Some(8.0))],
                [none, none, none, none, none, Some(Minor), Some(Minor), none],
            ),
            (
                vec![(Major, 7.0, None)],
                [none, none, none, none, none, none, Some(Major), Some(Major)],
            ),
            (
                vec![
                    (Minor, 5.0, Some(1.0)),
                    (Critical, 4.0, Some(3.0)),
                    (Major, 2.0, None),
                ],
                [none, none, none, none, none, none, none, Some(Critical)],
            ),
            (
                vec![(Critical, 72.0, Some(49.0)), (Major, -1.0, None)],
                [none; 8],
            ),
            // Touches both of its neighbors
            (
                vec![(Minor, 12.0, Some(6.0))],
                [none, none, none, none, none, none, Some(Minor), none],
            ),
        ] {
            let status = with_incidents(&incidents);
            assert_eq!(status.history(NOW * 1000.0), expected, "{incidents:?}");
        }
    }

    #[test]
    fn reads_the_answers_of_the_page() {
        assert_eq!(parse_status(UP).as_deref(), Some("none"));
        for body in [
            "not json",
            "{}",
            r#"{"status":null}"#,
            r#"{"status":{"indicator":1}}"#,
        ] {
            assert_eq!(parse_status(body), None, "{body}");
        }

        let body = r#"{"incidents":[
            {"impact":"major","started_at":"2026-08-14T22:00:00Z","created_at":"2026-08-15T00:00:00Z","resolved_at":"2026-08-15T02:00:00Z"},
            {"impact":"minor","created_at":"2026-08-15T03:00:00.000-07:00","resolved_at":null},
            {"impact":"critical","started_at":"garbage","created_at":"2026-08-15T03:00:00Z"},
            {"impact":"critical","started_at":"garbage","created_at":null},
            {"impact":"none","created_at":"2026-08-15T04:00:00Z"},
            {"impact":"catastrophic","created_at":"2026-08-15T04:00:00Z"},
            {}]}"#;
        let time = |text| js::parse_date(text).unwrap();
        let incident = |impact, start, end_ms| Incident {
            impact,
            start_ms: time(start),
            end_ms,
        };
        assert_eq!(
            parse_incidents(body).unwrap(),
            [
                incident(
                    Major,
                    "2026-08-14T22:00:00Z",
                    Some(time("2026-08-15T02:00:00Z"))
                ),
                incident(Minor, "2026-08-15T10:00:00Z", None),
                incident(Critical, "2026-08-15T03:00:00Z", None),
            ]
        );
        for body in ["{}", r#"{"incidents":null}"#] {
            assert_eq!(parse_incidents(body), Some(Vec::new()));
        }
        for body in [
            "not json",
            "[]",
            r#"{"incidents":{}}"#,
            r#"{"incidents":[{"impact":1}]}"#,
        ] {
            assert_eq!(parse_incidents(body), None, "{body}");
        }
    }

    #[test]
    fn asks_the_page_and_keeps_the_answer() {
        let mut system = system();
        system.set_env("HTTPS_PROXY", "proxy:1");
        system.reply(200, None, UP);
        assert_eq!(indicator(&system).as_deref(), Some("none"));
        assert_eq!(indicator(&system).as_deref(), Some("none"));
        assert_eq!(
            *system.requests(),
            [format!("{STATUS_URL}  via http://proxy:1")]
        );
        assert_eq!(
            node::read_text(&path(&system, "claude-status.json")).unwrap(),
            r#"{"fetchedAt":2200000000000,"indicator":"none","incidents":null,"incidentsQueried":false}"#
        );

        // That has no incidents
        system.set_env("NO_PROXY", "claude.com");
        system.reply(200, None, UP);
        let incidents = r#"{"incidents":[{"impact":"major","started_at":"2039-09-18T22:00:00Z"}]}"#;
        system.reply(200, None, incidents);
        let status = load(&system, true).unwrap();
        assert_eq!(
            system.requests()[1..],
            [format!("{STATUS_URL} "), format!("{INCIDENTS_URL} ")]
        );
        assert_eq!(load(&system, true), Some(status));
        // Neither a claim nor a lock is left
        assert_eq!(
            fs::read_dir(system.cache_dir().unwrap()).unwrap().count(),
            1
        );
    }

    #[test]
    fn asks_again_after_five_minutes() {
        for (age, is_current) in [
            (0.0, true),
            (299.0, true),
            (300.0, false),
            (-299.0, true),
            (-300.0, false),
        ] {
            let system = system();
            keep(&system, age, r#""incidentsQueried":true"#);
            if !is_current {
                system.reply(200, None, UP);
            }
            let expected = if is_current { "minor" } else { "none" };
            assert_eq!(indicator(&system).as_deref(), Some(expected), "{age}");
        }
    }

    #[test]
    fn makes_do_with_an_old_status_for_an_hour() {
        for (age, is_usable) in [(3599.0, true), (3600.0, false), (-3600.0, false)] {
            let system = system();
            keep(&system, age, r#""incidentsQueried":false"#);
            system.fail_request();
            assert_eq!(indicator(&system).is_some(), is_usable, "{age}");
            assert_eq!(
                node::read_text(&path(&system, "claude-status.lock")).unwrap(),
                ""
            );
        }
    }

    #[test]
    fn waits_after_a_failure() {
        for (status, body) in [(500, UP), (200, ""), (200, "{}")] {
            let system = system();
            system.reply(status, None, body);
            assert_eq!(indicator(&system), None);
            assert!(!path(&system, "claude-status.inflight").exists());
            let lock = path(&system, "claude-status.lock");
            set_mtime(&lock, Duration::from_secs(NOW as u64 - 29));
            assert_eq!(indicator(&system), None);
            set_mtime(&lock, Duration::from_secs(NOW as u64 - 30));
            system.reply(200, None, UP);
            assert_eq!(indicator(&system).as_deref(), Some("none"));
        }
        // One of the two answers isn't enough
        let system = system();
        system.reply(200, None, UP);
        system.fail_request();
        assert_eq!(load(&system, true), None);
    }

    #[test]
    fn leaves_asking_to_the_render_with_the_claim() {
        for (age, is_held) in [(Some(29), true), (Some(30), false), (None, false)] {
            let system = system();
            let claim = path(&system, "claude-status.inflight");
            fs::create_dir(&claim).unwrap();
            if let Some(age) = age {
                fs::write(claim.join("x"), "").unwrap();
                set_mtime(&claim.join("x"), Duration::from_secs(NOW as u64 - age));
            }
            if !is_held {
                system.reply(200, None, UP);
            }
            assert_eq!(indicator(&system).is_none(), is_held, "{age:?}");
            assert_eq!(claim.join("x").exists(), is_held);
            let left = fs::read_dir(system.cache_dir().unwrap()).unwrap();
            // The claim or the answer, and nothing else
            assert_eq!(left.count(), 1);
        }
    }

    #[test]
    fn ignores_a_malformed_cache() {
        for rest in [
            r#""incidentsQueried":1"#,
            r#""incidents":[{"impact":"minor","startMs":1}],"incidentsQueried":true"#,
            r#""incidents":[{"impact":"none","startMs":1,"endMs":2}],"incidentsQueried":true"#,
            r#""incidents":[["minor",1,2]],"incidentsQueried":true"#,
        ] {
            let system = system();
            keep(&system, 0.0, rest);
            system.reply(200, None, UP);
            assert_eq!(indicator(&system).as_deref(), Some("none"), "{rest}");
        }
    }
}
