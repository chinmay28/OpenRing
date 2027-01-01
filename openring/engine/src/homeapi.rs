//! Copying the nights to a HomeAPI server (github.com/chinmay28/homeapi).
//!
//! HomeAPI keeps key/value entries in categories. Open Ring writes one entry
//! per night (`openring-night-<id>`, the night's summary) and per daytime nap
//! (`openring-nap-<id>`, the same shape), one for the ring
//! and its latest night (`openring-latest`), and one to set the ring up again
//! from (`openring-ring`: its address and name, and its key only if the user
//! opted in), all in one category (`openring` unless configured otherwise).
//! It writes only what changed since the last push: an idle push writes
//! nothing, which keeps HomeAPI's own peer sync quiet.
//!
//! [`restore`] reads `openring-ring` back, so a new install (a new phone, a
//! wiped one) talks to the same ring without a factory reset. HomeAPI has no
//! auth: whoever can reach it can read the key, which is why copying the key
//! is opt-in ([`Config::backup_key`]).
//!
//! The pieces, each with a narrow job:
//!
//! - [`Target`]: the server's address, with any `user:password@` taken out
//!   (sent as Basic auth, never shown back);
//! - [`Config`]: where, which category, how often; validated;
//! - [`entries`]: what to write, a pure function of the nights, the naps and
//!   the ring;
//! - [`Remote`]: HomeAPI's API as Open Ring uses it; [`HttpRemote`] over HTTP;
//! - [`push`]: write the entries that changed, remembering what was written
//!   ([`Pushed`]);
//! - [`restore`]: the ring's setup, read back.
//!
//! When it runs (after each ring sync, and on the configured interval) is
//! the engine's business.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

use crate::nights::Summary;

/// The default category for Open Ring's entries.
pub const CATEGORY: &str = "openring";
/// Nights and naps older than this are not written (the first push of a
/// long history would otherwise be hundreds of entries).
pub const HISTORY_DAYS: i64 = 90;
pub const KEY_LATEST: &str = "openring-latest";
pub const KEY_RING: &str = "openring-ring";
pub const KEY_NIGHT_PREFIX: &str = "openring-night-";
/// Naps have their own keys: whoever reads the nights never meets one.
/// (Before naps were told apart they were written as nights; those entries
/// stay where they are, HomeAPI's to keep.)
pub const KEY_NAP_PREFIX: &str = "openring-nap-";

/// A HomeAPI server's address: `http(s)://[user:password@]host[:port][/path]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// Scheme, host, port and path, without credentials or a trailing `/`.
    pub base: String,
    /// From the address's `user:password@`, for a server behind a proxy.
    pub basic_auth: Option<(String, String)>,
}

impl Target {
    pub fn parse(url: &str) -> Result<Target, String> {
        let url = url.trim();
        let (scheme, rest) = url
            .split_once("://")
            .ok_or("the address needs http:// or https://")?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err("the address needs http:// or https://".into());
        }
        if rest.contains(['?', '#']) || rest.chars().any(char::is_whitespace) {
            return Err("the address can't have spaces, a query or a fragment".into());
        }
        let (authority, path) = match rest.find('/') {
            Some(i) => rest.split_at(i),
            None => (rest, ""),
        };
        let (userinfo, host) = match authority.rsplit_once('@') {
            Some((u, h)) => (Some(u), h),
            None => (None, authority),
        };
        if host.is_empty() || host.starts_with(':') {
            return Err("the address has no host".into());
        }
        let basic_auth = userinfo.map(|u| match u.split_once(':') {
            Some((user, pass)) => (user.to_string(), pass.to_string()),
            None => (u.to_string(), String::new()),
        });
        Ok(Target {
            base: format!("{scheme}://{host}{}", path.trim_end_matches('/')),
            basic_auth,
        })
    }

    /// The address to show: the password, if any, replaced.
    pub fn redacted(&self) -> String {
        match &self.basic_auth {
            None => self.base.clone(),
            Some((user, _)) => {
                let (scheme, rest) = self.base.split_once("://").expect("parsed");
                format!("{scheme}://{user}:•••@{rest}")
            }
        }
    }
}

/// What the user set: where, which category, how often.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub url: String,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default = "default_every")]
    pub every_minutes: u32,
    /// Copy the ring's key too, so a new install can talk to the ring
    /// without a factory reset. Off unless asked: HomeAPI has no auth.
    #[serde(default)]
    pub backup_key: bool,
}

fn default_category() -> String {
    CATEGORY.into()
}

fn default_every() -> u32 {
    60
}

impl Config {
    pub const MIN_EVERY: u32 = 15;
    pub const MAX_EVERY: u32 = 24 * 60;

    pub fn validate(&self) -> Result<Target, String> {
        let target = Target::parse(&self.url)?;
        let c = self.category.trim();
        if c.is_empty() || c.len() > 200 || c != self.category {
            return Err(
                "the category must be 1 to 200 characters, without surrounding spaces".into(),
            );
        }
        if !(Self::MIN_EVERY..=Self::MAX_EVERY).contains(&self.every_minutes) {
            return Err(format!(
                "every_minutes must be between {} and {}",
                Self::MIN_EVERY,
                Self::MAX_EVERY
            ));
        }
        Ok(target)
    }

    /// What decides which entries are already there: a new server or
    /// category starts from nothing.
    fn destination(&self, target: &Target) -> String {
        format!("{} {}", target.base, self.category)
    }
}

/// What the ring entry says about the ring.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RingFacts {
    pub serial: Option<String>,
    pub firmware: Option<String>,
    pub battery_percent: Option<u8>,
    pub last_sync_unix: Option<i64>,
}

/// What sets the ring up again: `openring-ring`'s value.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingBackup {
    pub address: Option<String>,
    pub name: Option<String>,
    /// The auth key, hex; only with [`Config::backup_key`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// The entries to write: `(key, value)`, keys unique, in a stable order.
/// `backup` is `None` until a ring is set up.
pub fn entries(
    nights: &[Summary],
    naps: &[Summary],
    ring: &RingFacts,
    backup: Option<&RingBackup>,
) -> Vec<(String, Value)> {
    let newest = nights.iter().chain(naps).map(|n| n.start_unix).max();
    let recent = |prefix: &'static str, all: &[Summary]| -> Vec<(String, Value)> {
        all.iter()
            .filter(|n| newest.is_some_and(|t| n.start_unix > t - HISTORY_DAYS * 86_400))
            .map(|n| {
                (
                    format!("{prefix}{}", n.id),
                    serde_json::to_value(n).expect("a summary serializes"),
                )
            })
            .collect()
    };
    let mut out = recent(KEY_NIGHT_PREFIX, nights);
    out.extend(recent(KEY_NAP_PREFIX, naps));
    out.push((
        KEY_LATEST.into(),
        json!({
            "ring": ring,
            "night": nights.iter().max_by_key(|n| n.start_unix),
        }),
    ));
    if let Some(b) = backup {
        out.push((
            KEY_RING.into(),
            serde_json::to_value(b).expect("serializes"),
        ));
    }
    out
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RestoreError {
    #[error("{0}")]
    Remote(#[from] RemoteError),
    #[error("HomeAPI has no Open Ring setup in {0:?}")]
    Missing(String),
    #[error("HomeAPI's Open Ring setup is unreadable: {0}")]
    Invalid(String),
}

/// The ring's setup as last copied to `category`.
pub fn restore(remote: &dyn Remote, category: &str) -> Result<RingBackup, RestoreError> {
    let missing = || RestoreError::Missing(category.into());
    let (found_in, value) = remote.get(KEY_RING)?.ok_or_else(missing)?;
    if found_in != category {
        return Err(missing());
    }
    let b: RingBackup =
        serde_json::from_value(value).map_err(|e| RestoreError::Invalid(e.to_string()))?;
    if b.address.is_none() && b.name.is_none() {
        return Err(RestoreError::Invalid("no ring address or name".into()));
    }
    if let Some(k) = &b.key {
        crate::data::parse_key(k).map_err(RestoreError::Invalid)?;
    }
    Ok(b)
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RemoteError {
    /// The server could not be reached, or answered something unexpected.
    #[error("{0}")]
    Unreachable(String),
    /// The server refused this entry (`status`, its message).
    #[error("HomeAPI refused {key}: {status} {message}")]
    Refused {
        key: String,
        status: u16,
        message: String,
    },
}

/// HomeAPI's API, as much as Open Ring uses.
pub trait Remote {
    /// `GET /api/health`: its version, if it is a HomeAPI.
    fn health(&self) -> Result<String, RemoteError>;
    /// Create or replace the entry `key` in `category`.
    fn upsert(&self, category: &str, key: &str, value: &Value) -> Result<(), RemoteError>;
    /// The entry `key` (HomeAPI's keys are global): its category and value.
    fn get(&self, key: &str) -> Result<Option<(String, Value)>, RemoteError>;
}

/// What a push left behind, kept between pushes (`homeapi-state.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pushed {
    /// Server and category the digests below are for.
    pub destination: String,
    /// Each written entry's value digest.
    pub digests: BTreeMap<String, u64>,
    pub last_attempt_unix: Option<i64>,
    pub last_success_unix: Option<i64>,
    pub last_error: Option<String>,
    pub last_report: Option<PushReport>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushReport {
    pub written: usize,
    pub unchanged: usize,
}

/// Write each entry whose value changed since it was last written; stop at
/// the first failure (the rest go next time). `state` is updated either way.
pub fn push(
    remote: &dyn Remote,
    config: &Config,
    target: &Target,
    entries: &[(String, Value)],
    state: &mut Pushed,
    now_unix: i64,
) -> Result<PushReport, RemoteError> {
    let destination = config.destination(target);
    if state.destination != destination {
        state.destination = destination;
        state.digests.clear();
    }
    state.last_attempt_unix = Some(now_unix);
    let mut report = PushReport::default();
    for (key, value) in entries {
        let digest = fnv1a(value.to_string().as_bytes());
        if state.digests.get(key) == Some(&digest) {
            report.unchanged += 1;
            continue;
        }
        if let Err(e) = remote.upsert(&config.category, key, value) {
            state.last_error = Some(e.to_string());
            return Err(e);
        }
        state.digests.insert(key.clone(), digest);
        report.written += 1;
    }
    state.last_success_unix = Some(now_unix);
    state.last_error = None;
    state.last_report = Some(report);
    Ok(report)
}

/// FNV-1a, 64 bit: a digest that stays the same across Rust releases (std's
/// hasher does not promise to), and needs no dependency.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// [`Remote`] over HTTP (blocking: call it off the async runtime).
pub struct HttpRemote {
    target: Target,
    agent: ureq::Agent,
}

impl HttpRemote {
    pub fn new(target: Target) -> HttpRemote {
        // ring is deprecated in rustls only for lacking post-quantum key
        // exchange; aws-lc, which has it, needs cmake to cross-compile for
        // Android. Classic TLS to a home server is what this needs.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let tls = ureq::tls::TlsConfig::builder()
            .unversioned_rustls_crypto_provider(Arc::new(provider))
            .build();
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            // A HomeAPI is on the LAN or a tailnet: never through a proxy.
            .proxy(None)
            .tls_config(tls)
            .build();
        HttpRemote {
            target,
            agent: ureq::Agent::new_with_config(config),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.target.base)
    }

    fn auth<B>(&self, req: ureq::RequestBuilder<B>) -> ureq::RequestBuilder<B> {
        match &self.target.basic_auth {
            None => req,
            Some((u, p)) => {
                let token = base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}"));
                req.header("Authorization", format!("Basic {token}"))
            }
        }
    }

    /// Send, then read the status and body; any transport failure is `Unreachable`.
    fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, String), RemoteError> {
        let url = self.url(path);
        let unreachable =
            |e: ureq::Error| RemoteError::Unreachable(format!("{}: {e}", self.target.redacted()));
        let res = match (method, body) {
            ("GET", _) => self.auth(self.agent.get(&url)).call(),
            ("PUT", Some(b)) => self
                .auth(self.agent.put(&url))
                .content_type("application/json")
                .send(b.to_string()),
            ("POST", Some(b)) => self
                .auth(self.agent.post(&url))
                .content_type("application/json")
                .send(b.to_string()),
            _ => unreachable!("no such call"),
        };
        let mut res = res.map_err(unreachable)?;
        let status = res.status().as_u16();
        let text = res.body_mut().read_to_string().unwrap_or_default();
        Ok((status, text))
    }
}

fn message(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.get("error")?.as_str().map(String::from))
        .unwrap_or_else(|| body.chars().take(200).collect())
}

impl Remote for HttpRemote {
    fn health(&self) -> Result<String, RemoteError> {
        let (status, body) = self.send("GET", "/api/health", None)?;
        let v: Option<Value> = serde_json::from_str(&body).ok();
        match v {
            Some(v) if status == 200 && v["status"] == "ok" => {
                Ok(v["version"].as_str().unwrap_or("").to_string())
            }
            _ => Err(RemoteError::Unreachable(format!(
                "{} doesn't answer like a HomeAPI (status {status})",
                self.target.redacted()
            ))),
        }
    }

    fn upsert(&self, category: &str, key: &str, value: &Value) -> Result<(), RemoteError> {
        let body = json!({ "category": category, "key": key, "value": value });
        // Keys are HomeAPI's global identifiers: update by key, create when
        // it has none. Our keys are [a-z0-9-], safe in a path as they are.
        let path = format!("/api/entries/{key}");
        let (mut status, mut text) = self.send("PUT", &path, Some(&body))?;
        if status == 404 {
            (status, text) = self.send("POST", "/api/entries", Some(&body))?;
            if status == 409 {
                // Created between our two calls: update it after all.
                (status, text) = self.send("PUT", &path, Some(&body))?;
            }
        }
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(RemoteError::Refused {
                key: key.into(),
                status,
                message: message(&text),
            })
        }
    }

    fn get(&self, key: &str) -> Result<Option<(String, Value)>, RemoteError> {
        let (status, text) = self.send("GET", &format!("/api/entries/{key}"), None)?;
        match status {
            404 => Ok(None),
            200 => {
                let v: Value = serde_json::from_str(&text).map_err(|e| {
                    RemoteError::Unreachable(format!("{}: {e}", self.target.redacted()))
                })?;
                let category = v["category"].as_str().unwrap_or("").to_string();
                Ok(Some((category, v["value"].clone())))
            }
            _ => Err(RemoteError::Refused {
                key: key.into(),
                status,
                message: message(&text),
            }),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::nights::Baselines;
    use std::cell::RefCell;

    #[test]
    fn addresses() {
        let t = Target::parse(" HTTP://nas.local:9999/ ").unwrap();
        assert_eq!(
            t,
            Target {
                base: "http://nas.local:9999".into(),
                basic_auth: None
            }
        );
        let t = Target::parse("https://me:p@ss:w@home.example.org/homeapi/").unwrap();
        assert_eq!(t.base, "https://home.example.org/homeapi");
        // The last @ ends the credentials; the first : splits them.
        assert_eq!(t.basic_auth, Some(("me".to_string(), "p@ss:w".to_string())));
        assert_eq!(t.redacted(), "https://me:•••@home.example.org/homeapi");
        for bad in [
            "nas.local:9999",
            "ftp://x",
            "http://",
            "http://:80",
            "http://x/?a=1",
            "http://a b",
        ] {
            assert!(Target::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn configs() {
        let ok = Config {
            url: "http://h:9999".into(),
            category: "openring".into(),
            every_minutes: 60,
            backup_key: false,
        };
        assert!(ok.validate().is_ok());
        let parsed: Config = serde_json::from_str(r#"{"url":"http://h"}"#).unwrap();
        assert_eq!(
            (parsed.category.as_str(), parsed.every_minutes),
            ("openring", 60)
        );
        for bad in [
            Config {
                category: "".into(),
                ..ok.clone()
            },
            Config {
                category: " x".into(),
                ..ok.clone()
            },
            Config {
                every_minutes: 5,
                ..ok.clone()
            },
            Config {
                every_minutes: 2000,
                ..ok.clone()
            },
            Config {
                url: "h:9999".into(),
                ..ok.clone()
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }

    pub(crate) fn summary(day: i64) -> Summary {
        let start = 1_764_630_000 + day * 86_400;
        Summary {
            id: start,
            kind: Default::default(),
            source: "ring",
            start_unix: start,
            end_unix: start + 28_800,
            time_in_bed_s: 28_800,
            total_sleep_s: Some(27_000),
            efficiency: Some(0.94),
            stages_source: Some("ring"),
            deep_s: Some(5_400),
            light_s: Some(14_400),
            rem_s: Some(7_200),
            awake_s: Some(1_800),
            sleep_score: Some(84),
            readiness_score: Some(80),
            hr_lowest: Some(48.0),
            hr_average: Some(52.0),
            hrv_average: Some(60.0),
            temperature: Some(35.4),
            temperature_deviation: None,
            spo2_average: None,
            breathing_dips_per_hour: None,
            baselines: Baselines::default(),
        }
    }

    #[test]
    fn one_entry_a_night_within_the_history_and_the_latest() {
        let nights = [summary(0), summary(100), summary(150), summary(189)];
        let ring = RingFacts {
            serial: Some("RNG".into()),
            battery_percent: Some(72),
            ..Default::default()
        };
        let e = entries(&nights, &[], &ring, None);
        let keys: Vec<&str> = e.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                format!("openring-night-{}", summary(100).id).as_str(),
                &format!("openring-night-{}", summary(150).id),
                &format!("openring-night-{}", summary(189).id),
                "openring-latest",
            ]
        );
        assert_eq!(e[0].1["hrv_average"], 60.0);
        assert_eq!(e[3].1["ring"]["battery_percent"], 72);
        assert_eq!(e[3].1["night"]["id"], summary(189).id);
        // Nothing yet: still the ring.
        let e = entries(&[], &[], &ring, None);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].1["night"], Value::Null);
    }

    #[test]
    fn naps_have_their_own_entries_and_are_never_the_latest_night() {
        let nap = |day: i64| Summary {
            kind: crate::naps::Kind::Nap,
            ..summary(day)
        };
        // The newest sleep is a nap: it sets the history's end, not the latest night.
        let e = entries(
            &[summary(100)],
            &[nap(0), nap(110), nap(195)],
            &RingFacts::default(),
            None,
        );
        let keys: Vec<&str> = e.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                format!("openring-nap-{}", nap(110).id).as_str(),
                &format!("openring-nap-{}", nap(195).id),
                "openring-latest",
            ],
            "the night is over 90 days before the newest nap"
        );
        assert_eq!(e[0].1["kind"], "nap");
        assert_eq!(e[2].1["night"]["id"], summary(100).id);
    }

    /// A HomeAPI in memory: entries by key, a log of calls, and a key to refuse.
    #[derive(Default)]
    pub(crate) struct Memory {
        pub entries: RefCell<BTreeMap<String, (String, Value)>>,
        pub calls: RefCell<Vec<String>>,
        pub refuse: Option<String>,
    }

    impl Remote for Memory {
        fn health(&self) -> Result<String, RemoteError> {
            Ok("v2026.12.1".into())
        }
        fn upsert(&self, category: &str, key: &str, value: &Value) -> Result<(), RemoteError> {
            self.calls.borrow_mut().push(key.into());
            if self.refuse.as_deref() == Some(key) {
                return Err(RemoteError::Refused {
                    key: key.into(),
                    status: 400,
                    message: "no".into(),
                });
            }
            self.entries
                .borrow_mut()
                .insert(key.into(), (category.into(), value.clone()));
            Ok(())
        }
        fn get(&self, key: &str) -> Result<Option<(String, Value)>, RemoteError> {
            Ok(self.entries.borrow().get(key).cloned())
        }
    }

    #[test]
    fn writes_only_what_changed() {
        let cfg = Config {
            url: "http://h".into(),
            category: "openring".into(),
            every_minutes: 60,
            backup_key: false,
        };
        let target = cfg.validate().unwrap();
        let remote = Memory::default();
        let mut state = Pushed::default();
        let ring = RingFacts::default();
        let mut nights = vec![summary(0), summary(1)];

        let r = push(
            &remote,
            &cfg,
            &target,
            &entries(&nights, &[], &ring, None),
            &mut state,
            10,
        )
        .unwrap();
        assert_eq!(
            r,
            PushReport {
                written: 3,
                unchanged: 0
            }
        );
        assert_eq!(remote.entries.borrow()["openring-latest"].0, "openring");

        // Nothing new: nothing written.
        remote.calls.borrow_mut().clear();
        let r = push(
            &remote,
            &cfg,
            &target,
            &entries(&nights, &[], &ring, None),
            &mut state,
            20,
        )
        .unwrap();
        assert_eq!(
            r,
            PushReport {
                written: 0,
                unchanged: 3
            }
        );
        assert!(remote.calls.borrow().is_empty());

        // A new night: it, and the latest entry.
        nights.push(summary(2));
        let r = push(
            &remote,
            &cfg,
            &target,
            &entries(&nights, &[], &ring, None),
            &mut state,
            30,
        )
        .unwrap();
        assert_eq!(
            r,
            PushReport {
                written: 2,
                unchanged: 2
            }
        );
        assert_eq!(state.last_success_unix, Some(30));

        // Another category is another destination: everything again.
        let other = Config {
            category: "health".into(),
            ..cfg.clone()
        };
        let r = push(
            &remote,
            &other,
            &target,
            &entries(&nights, &[], &ring, None),
            &mut state,
            40,
        )
        .unwrap();
        assert_eq!(r.written, 4);
    }

    #[test]
    fn a_failure_keeps_the_rest_for_next_time() {
        let cfg = Config {
            url: "http://h".into(),
            category: "openring".into(),
            every_minutes: 60,
            backup_key: false,
        };
        let target = cfg.validate().unwrap();
        let nights = [summary(0), summary(1)];
        let refused = format!("openring-night-{}", summary(1).id);
        let remote = Memory {
            refuse: Some(refused.clone()),
            ..Default::default()
        };
        let mut state = Pushed::default();
        let err = push(
            &remote,
            &cfg,
            &target,
            &entries(&nights, &[], &RingFacts::default(), None),
            &mut state,
            10,
        )
        .unwrap_err();
        assert!(matches!(err, RemoteError::Refused { status: 400, .. }));
        assert_eq!(state.digests.len(), 1, "the first night was written");
        assert_eq!(state.last_success_unix, None);
        assert!(state.last_error.as_deref().unwrap().contains(&refused));

        let remote = Memory::default();
        let r = push(
            &remote,
            &cfg,
            &target,
            &entries(&nights, &[], &RingFacts::default(), None),
            &mut state,
            20,
        )
        .unwrap();
        assert_eq!(
            r,
            PushReport {
                written: 2,
                unchanged: 1
            }
        );
        assert_eq!(state.last_error, None);
    }

    #[test]
    fn the_ring_is_set_up_again_from_its_entry() {
        let cfg = Config {
            url: "http://h".into(),
            category: "openring".into(),
            every_minutes: 60,
            backup_key: true,
        };
        let target = cfg.validate().unwrap();
        let remote = Memory::default();
        assert_eq!(
            restore(&remote, "openring"),
            Err(RestoreError::Missing("openring".into()))
        );
        let backup = RingBackup {
            address: Some("A0:38:F8:00:11:22".into()),
            name: None,
            key: Some(crate::fake::KEY_HEX.into()),
        };
        let e = entries(&[], &[], &RingFacts::default(), Some(&backup));
        assert_eq!(e.last().unwrap().0, KEY_RING);
        push(&remote, &cfg, &target, &e, &mut Pushed::default(), 1).unwrap();
        assert_eq!(restore(&remote, "openring"), Ok(backup.clone()));
        // Another category's entry is not ours.
        assert!(matches!(
            restore(&remote, "health"),
            Err(RestoreError::Missing(_))
        ));

        // Without the key, the entry has no key field at all.
        let no_key = RingBackup {
            key: None,
            ..backup
        };
        let e = entries(&[], &[], &RingFacts::default(), Some(&no_key));
        assert_eq!(
            e.last().unwrap().1,
            json!({ "address": "A0:38:F8:00:11:22", "name": null })
        );

        for bad in [
            json!({ "address": null, "name": null }),
            json!({ "address": "AA", "key": "abc" }),
            json!("x"),
        ] {
            remote
                .entries
                .borrow_mut()
                .insert(KEY_RING.into(), ("openring".into(), bad.clone()));
            assert!(
                matches!(restore(&remote, "openring"), Err(RestoreError::Invalid(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_digest_is_fixed() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
