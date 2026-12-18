//! What the owner may change on the ring itself, over an authenticated
//! connection: which measurements it takes, and a factory reset.
//!
//! Measurements are upstream's capture features ([`CAPTURE_FEATURES`]:
//! daytime and exercise heart rate, steps, SpO2, resting heart rate, the PPG
//! sampler), each off or automatic, written with upstream's
//! `set_capture_modes` and read back. Nothing else is writable here.
//!
//! A factory reset erases the ring's key, its bonds and the events it hasn't
//! synced yet. It goes only with the ring's serial typed back
//! ([`confirms`]); the request bytes are built here, as upstream's CLI does,
//! because oura-protocol deliberately has no way to emit them.

use std::time::Duration;

use oura_link::transport::Transport;
use oura_link::OuraClient;
use oura_protocol::protocol::CAPTURE_FEATURES;
use serde::{Deserialize, Serialize};

/// The ring's factory reset (tag `0x1a`), as upstream's `oura factory-reset`.
const FACTORY_RESET: [u8; 2] = [0x1a, 0x00];

/// One measurement and its mode on the ring.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Feature {
    pub id: u8,
    pub name: String,
    /// 0 off, 1 automatic, 2 requested, 3 live; `None` if the ring didn't say.
    pub mode: Option<u8>,
    /// On, in any mode but off.
    pub on: Option<bool>,
}

/// The measurements as last read from the ring (cached in `features.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Features {
    #[serde(default)]
    pub read_unix: Option<i64>,
    #[serde(default)]
    pub features: Vec<Feature>,
}

/// A change asked for: a measurement on or off.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub struct Change {
    pub id: u8,
    pub on: bool,
}

impl Features {
    pub fn of(read: Vec<oura_link::CaptureFeature>, read_unix: i64) -> Features {
        Features {
            read_unix: Some(read_unix),
            features: read
                .into_iter()
                .map(|f| Feature {
                    id: f.id,
                    name: f.name.to_string(),
                    mode: f.mode,
                    on: f.mode.map(|m| m != 0),
                })
                .collect(),
        }
    }
}

/// Refuse anything but upstream's capture features, each named once.
pub fn validate(changes: &[Change]) -> Result<Vec<(u8, u8)>, String> {
    if changes.is_empty() {
        return Err("no change asked for".into());
    }
    let mut out: Vec<(u8, u8)> = Vec::new();
    for c in changes {
        if !CAPTURE_FEATURES.iter().any(|f| f.0 == c.id) {
            return Err(format!(
                "{:#04x} is not a measurement that can be switched",
                c.id
            ));
        }
        if out.iter().any(|o| o.0 == c.id) {
            return Err(format!("{:#04x} is named twice", c.id));
        }
        out.push((c.id, c.on as u8));
    }
    Ok(out)
}

/// Read every measurement's mode. Writes nothing.
pub async fn read<T: Transport>(client: &OuraClient<T>, now: i64) -> Features {
    Features::of(client.capture_features().await, now)
}

/// Switch measurements, then read them all back.
pub async fn write<T: Transport>(
    client: &OuraClient<T>,
    changes: &[(u8, u8)],
    now: i64,
) -> oura_link::Result<Features> {
    Ok(Features::of(client.set_capture_modes(changes).await?, now))
}

/// Whether `typed` confirms a reset of the ring with `serial`: the serial,
/// or its last four characters, ignoring case and spaces.
pub fn confirms(typed: &str, serial: &str) -> bool {
    let typed: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
    let typed = typed.to_uppercase();
    let serial = serial.to_uppercase();
    if typed.len() < 4 || serial.len() < 4 {
        return false;
    }
    typed == serial || (typed.len() == 4 && serial.ends_with(&typed))
}

/// Wipe the ring. The ring usually resets without answering.
pub async fn factory_reset<T: Transport>(client: &OuraClient<T>) -> oura_link::Result<()> {
    oura_link::transport::transact(client.transport(), &FACTORY_RESET, Duration::from_secs(3))
        .await
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{gen3_ring, FakeShell};
    use crate::relay::Relay;

    #[test]
    fn only_capture_features_switch() {
        let ok = validate(&[
            Change {
                id: 0x02,
                on: false,
            },
            Change { id: 0x04, on: true },
        ]);
        assert_eq!(ok, Ok(vec![(0x02, 0), (0x04, 1)]));
        assert!(validate(&[]).is_err());
        assert!(
            validate(&[Change { id: 0x01, on: true }]).is_err(),
            "research data is not one"
        );
        assert!(validate(&[
            Change { id: 0x02, on: true },
            Change {
                id: 0x02,
                on: false
            }
        ])
        .is_err());
    }

    #[test]
    fn a_reset_is_confirmed_by_the_serial() {
        assert!(confirms("rngtest1", "RNGTEST1"));
        assert!(confirms(" est1 ", "RNGTEST1"));
        assert!(!confirms("", "RNGTEST1"));
        assert!(!confirms("yes", "RNGTEST1"));
        assert!(!confirms("TEST", "RNGTEST1"));
        assert!(!confirms("RNGTEST", "RNGTEST1"));
    }

    #[test]
    fn the_cache_reads_what_an_older_file_left_out() {
        let f: Features = serde_json::from_str("{}").unwrap();
        assert_eq!(f, Features::default());
    }

    #[tokio::test]
    async fn reads_and_switches_measurements() {
        let ring = gen3_ring();
        // Daytime HR automatic; SpO2 off; the rest don't answer.
        ring.on("2f022002", &["2f0621020100000000"])
            .on("2f022004", &["2f0621040000000000"])
            .on("2f03220400", &["2f03230400"])
            .on("2f03220201", &["2f03230200"]);
        let relay = Relay::default();
        let _shell = FakeShell::attach(&relay, ring.clone());
        let t = relay.connect("AA", Duration::from_secs(1)).await.unwrap();
        let client = OuraClient::new(t).with_quiet(Duration::from_millis(20));

        let before = read(&client, 7).await;
        assert_eq!(before.read_unix, Some(7));
        let by_id = |f: &Features, id: u8| f.features.iter().find(|x| x.id == id).cloned().unwrap();
        assert_eq!(by_id(&before, 0x02).on, Some(true));
        assert_eq!(by_id(&before, 0x04).on, Some(false));
        assert_eq!(by_id(&before, 0x08).on, None, "no answer, no guess");

        write(&client, &[(0x04, 0), (0x02, 1)], 8).await.unwrap();
        let writes = ring.writes();
        assert!(writes.contains(&"2f03220400".to_string()));
        assert!(writes.contains(&"2f03220201".to_string()));
    }

    #[tokio::test]
    async fn a_reset_sends_the_reset_and_nothing_else() {
        let ring = gen3_ring();
        let relay = Relay::default();
        let _shell = FakeShell::attach(&relay, ring.clone());
        let t = relay.connect("AA", Duration::from_secs(1)).await.unwrap();
        let client = OuraClient::new(t).with_quiet(Duration::from_millis(20));
        factory_reset(&client).await.unwrap();
        assert_eq!(ring.writes(), vec!["1a00".to_string()]);
    }
}
