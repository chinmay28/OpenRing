//! One sync: drain the ring's history into `oura-store`.
//!
//! The same steps, in the same order, as upstream's `oura sync` (oura-cli),
//! which is the reference for what a ring expects: authenticate, the app-style
//! stream setup, align the clock, ask for sleep postprocessing, then drain,
//! committing each batch's events together with its cursor. A sync that dies
//! part-way therefore loses nothing: the next one resumes at the last batch.
//!
//! Generic over the transport, so it runs the same over the relay, btleplug
//! or a test script.

use std::time::{SystemTime, UNIX_EPOCH};

use oura_link::transport::Transport;
use oura_link::OuraClient;
use oura_store::Store;
use serde::Serialize;
use thiserror::Error;

/// Where a sync is, for progress reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Phase {
    Connecting,
    Authenticating,
    Preparing,
    Draining { events_synced: u32, bytes_left: u32 },
    Finishing,
}

/// What a finished sync did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SyncReport {
    pub serial: String,
    /// Events the ring sent.
    pub events_synced: u32,
    /// Rows added (a re-sent event is not added twice).
    pub inserted: u32,
    pub next_cursor: u32,
    /// Battery read after the drain; `None` if the ring did not answer.
    pub battery_percent: Option<u8>,
}

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("no ring set up yet")]
    NoRing,
    #[error("no auth key for the ring yet")]
    NoKey,
    #[error("ring: {0}")]
    Link(#[from] oura_link::Error),
    #[error("database: {0}")]
    Store(#[from] oura_store::Error),
    /// Storing a batch failed. Earlier batches (and their cursor) are kept.
    #[error("database, storing a batch ({}): {source}", if *.cursor_advanced { "earlier batches kept" } else { "nothing stored" })]
    StoreDuringDrain {
        source: oura_store::Error,
        cursor_advanced: bool,
    },
    #[error("{0}")]
    Engine(String),
}

/// Run one sync over an open, not yet authenticated connection.
pub async fn run<T: Transport>(
    client: &OuraClient<T>,
    store: &Store,
    key: &[u8; 16],
    progress: &mut (dyn FnMut(Phase) + Send),
) -> Result<SyncReport, SyncError> {
    progress(Phase::Authenticating);
    client.authenticate(key).await?;

    progress(Phase::Preparing);
    client.setup_app_stream().await?;
    // The anchor this writes is what dates the history, but a ring that
    // refuses is worth a warning, not a failed sync. The app's form first,
    // then the older one, as upstream does.
    if let Err(e) = client.sync_time_app().await {
        tracing::debug!("app-style time sync failed ({e}); trying the legacy form");
        if let Err(e) = client.sync_time().await {
            tracing::warn!("could not align the ring clock ({e}); recent nights may stay undated");
        }
    }
    // So a finished night's bedtime_period lands in this sync, not the next.
    let _ = client.check_sleep_analysis(false).await;

    let serial = client.serial().await.unwrap_or_else(|_| "unknown".into());
    let hardware = client.hardware_id().await.ok();
    let info = client.firmware().await.ok();
    store.upsert_device(&serial, hardware.as_deref(), info.as_ref())?;

    let cursor = store.cursor(&serial)?;
    progress(Phase::Draining {
        events_synced: 0,
        bytes_left: 0,
    });

    // Both callbacks touch the batch being built, hence the RefCell.
    let pending = std::cell::RefCell::new(Vec::new());
    let mut inserted = 0u32;
    let mut db_err = None;
    let mut cursor_advanced = false;
    let outcome = client
        .drain_events(
            cursor,
            |ev| {
                pending.borrow_mut().push(ev.clone());
                true
            },
            |p| match store.commit_batch(&serial, &pending.take(), p.next_cursor) {
                Ok(n) => {
                    inserted += n;
                    cursor_advanced = true;
                    progress(Phase::Draining {
                        events_synced: p.events_synced,
                        bytes_left: p.bytes_left,
                    });
                    true
                }
                Err(e) => {
                    db_err = Some(e);
                    false
                }
            },
        )
        .await;
    if let Some(source) = db_err {
        return Err(SyncError::StoreDuringDrain {
            source,
            cursor_advanced,
        });
    }
    let outcome = outcome?;

    progress(Phase::Finishing);
    store.set_cursor(&serial, outcome.next_cursor)?;
    // Pair the newest drained ring time with this clock, so a reader can date
    // events across a later ring clock reset. Costs only that point if it fails.
    if outcome.events_synced > 0 && outcome.next_cursor > 0 {
        if let Ok(now) = u32::try_from(unix_now()) {
            if let Err(e) = store.insert_phone_anchor(&serial, outcome.next_cursor - 1, now) {
                tracing::warn!("phone anchor not saved: {e}");
            }
        }
    }
    let battery = match client.battery().await {
        Ok(b) => {
            store.insert_battery(&serial, &b)?;
            Some(b.percent)
        }
        Err(e) => {
            tracing::debug!("battery not read after sync: {e}");
            None
        }
    };

    Ok(SyncReport {
        serial,
        events_synced: outcome.events_synced,
        inserted,
        next_cursor: outcome.next_cursor,
        battery_percent: battery,
    })
}

pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::fake::{FakeShell, Script};
    use crate::relay::Relay;
    use std::time::Duration;

    pub use crate::fake::{gen3_ring, key};

    async fn sync_with(script: Script, store: &Store) -> Result<SyncReport, SyncError> {
        let relay = Relay::default();
        let _shell = FakeShell::attach(&relay, script);
        let t = relay.connect("AA", Duration::from_secs(1)).await.unwrap();
        let client = OuraClient::new(t).with_quiet(Duration::from_millis(20));
        let mut phases = Vec::new();
        let r = run(&client, store, &key(), &mut |p| phases.push(p)).await;
        if r.is_ok() {
            assert_eq!(phases.first(), Some(&Phase::Authenticating));
            assert_eq!(phases.last(), Some(&Phase::Finishing));
        }
        r
    }

    #[tokio::test]
    async fn drains_into_the_store_and_resumes_from_the_cursor() {
        let store = Store::open_in_memory().unwrap();
        let report = sync_with(gen3_ring(), &store).await.unwrap();
        assert_eq!(
            report,
            SyncReport {
                serial: "RNGTEST1".into(),
                events_synced: 2,
                inserted: 2,
                next_cursor: 3,
                battery_percent: Some(72),
            }
        );
        assert_eq!(store.cursor("RNGTEST1").unwrap(), 3);
        assert_eq!(store.serial_event_totals("RNGTEST1").unwrap().0, 2);
        let device = store.device_info().unwrap().unwrap();
        assert_eq!(
            (device.0.as_str(), device.2.as_str()),
            ("RNGTEST1", "3.4.3")
        );

        // The second sync starts at cursor 3, which the script answers with
        // "nothing left": no events, no new rows.
        let again = sync_with(gen3_ring(), &store).await.unwrap();
        assert_eq!(
            (again.events_synced, again.inserted, again.next_cursor),
            (0, 0, 3)
        );
    }

    #[tokio::test]
    async fn a_rejected_key_fails_before_anything_is_stored() {
        let script = gen3_ring();
        script.on("2f112da38a8772d3acb6db5c2b516dd56987c8", &["2f022e01"]);
        let store = Store::open_in_memory().unwrap();
        let err = sync_with(script, &store).await.unwrap_err();
        assert!(
            matches!(err, SyncError::Link(oura_link::Error::Auth(_))),
            "{err}"
        );
        assert!(store.device_info().unwrap().is_none());
    }
}
