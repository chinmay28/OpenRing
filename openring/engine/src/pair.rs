//! Pairing: install an auth key on a factory-reset ring, as upstream's
//! `oura pair` does. The key is saved *before* it is installed, so a failure
//! part-way never loses the only copy of a key that may already be live on
//! the ring; an existing key is reused for the same reason.

use oura_link::transport::Transport;
use oura_link::OuraClient;
use serde::Serialize;
use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PairReport {
    pub serial: String,
    /// The data directory already held a key, and that key was installed.
    pub reused_key: bool,
    pub battery_percent: Option<u8>,
}

#[derive(Debug, Error)]
pub enum PairError {
    #[error("no ring set up yet")]
    NoRing,
    #[error("the ring is busy (a sync is running)")]
    Busy,
    #[error("ring: {0}")]
    Link(#[from] oura_link::Error),
    #[error("saving the key: {0}")]
    Save(std::io::Error),
}

/// A fresh key from the OS's random source.
pub fn new_key() -> std::io::Result<[u8; 16]> {
    let mut key = [0u8; 16];
    getrandom::fill(&mut key).map_err(std::io::Error::other)?;
    Ok(key)
}

/// Pair over an open connection. `existing` is the key already on file, if
/// any; `save` persists the key that will be installed.
pub async fn run<T: Transport>(
    client: &OuraClient<T>,
    existing: Option<[u8; 16]>,
    save: impl FnOnce(&[u8; 16]) -> std::io::Result<()>,
) -> Result<PairReport, PairError> {
    let serial = client.serial().await.unwrap_or_else(|_| "unknown".into());
    let (key, reused_key) = match existing {
        Some(k) => (k, true),
        None => (new_key().map_err(PairError::Save)?, false),
    };
    save(&key).map_err(PairError::Save)?;
    client.set_auth_key(&key).await?;
    client.authenticate(&key).await?;
    let battery_percent = client.battery().await.ok().map(|b| b.percent);
    Ok(PairReport {
        serial,
        reused_key,
        battery_percent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeShell, Script};
    use crate::relay::Relay;
    use std::time::Duration;

    async fn pair_with(
        script: Script,
        existing: Option<[u8; 16]>,
    ) -> (Result<PairReport, PairError>, Option<[u8; 16]>) {
        let relay = Relay::default();
        let _shell = FakeShell::attach(&relay, script);
        let t = relay.connect("AA", Duration::from_secs(1)).await.unwrap();
        let client = OuraClient::new(t).with_quiet(Duration::from_millis(20));
        let mut saved = None;
        let r = run(&client, existing, |k| {
            saved = Some(*k);
            Ok(())
        })
        .await;
        (r, saved)
    }

    #[tokio::test]
    async fn installs_a_fresh_key_saved_before_it_is_sent() {
        let (report, saved) = pair_with(crate::fake::reset_ring(), None).await;
        let report = report.unwrap();
        assert_eq!(
            report,
            PairReport {
                serial: "RNGTEST1".into(),
                reused_key: false,
                battery_percent: Some(72)
            }
        );
        let key = saved.expect("saved");
        assert_ne!(key, [0; 16]);
        assert_ne!(new_key().unwrap(), key, "keys are random");
    }

    #[tokio::test]
    async fn reuses_the_key_on_file_and_reports_a_refusal() {
        let script = crate::fake::reset_ring();
        script.on_prefix("2410", &["250101"]); // set_auth_key refused: not reset
        let existing = [9u8; 16];
        let (report, saved) = pair_with(script.clone(), Some(existing)).await;
        assert_eq!(
            saved,
            Some(existing),
            "the key is kept even though install failed"
        );
        assert!(matches!(
            report,
            Err(PairError::Link(oura_link::Error::Auth(_)))
        ));
        let install = script
            .writes()
            .into_iter()
            .find(|w| w.starts_with("2410"))
            .unwrap();
        assert_eq!(install, format!("2410{}", hex::encode(existing)));
    }
}
