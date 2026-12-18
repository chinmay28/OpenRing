//! The composition root: the data directory, the way to the ring and the sync
//! job, put together once. Both binaries build exactly this; the API only
//! calls into it.

use std::sync::Arc;
use std::time::Duration;

use oura_link::OuraClient;
use oura_store::Store;
use rusqlite::OptionalExtension;
use serde::Serialize;

use crate::data::DataDir;
use crate::jobs::{AlreadyRunning, Progress, SyncJobs};
use crate::link::{Link, LinkStatus};
use crate::pair::{self, PairError, PairReport};
use crate::relay::Relay;
use crate::sync::{self, Phase, SyncError, SyncReport};

#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

struct Inner {
    data: DataDir,
    link: Arc<dyn Link>,
    /// The relay the shell attaches to, when the link is the relay.
    relay: Option<Relay>,
    jobs: SyncJobs,
    /// Held by whatever is talking to the ring (a sync, a pairing), so two
    /// never share a connection.
    ring_busy: tokio::sync::Mutex<()>,
    /// Override of the client's response window (tests use a short one).
    quiet: Option<Duration>,
}

/// What `/api/ring` reports.
#[derive(Debug, Serialize)]
pub struct RingSummary {
    pub configured: bool,
    pub has_key: bool,
    pub address: Option<String>,
    pub link: LinkStatus,
    pub device: Option<Device>,
    pub battery: Option<BatteryReading>,
    pub events: EventTotals,
    pub sync: crate::jobs::JobStatus,
}

#[derive(Debug, Serialize)]
pub struct Device {
    pub serial: String,
    pub hardware_id: String,
    pub firmware: String,
    pub api_version: String,
    pub last_sync_unix: i64,
    pub cursor: i64,
}

#[derive(Debug, Serialize)]
pub struct BatteryReading {
    pub percent: u8,
    pub captured_unix: i64,
}

#[derive(Debug, Default, Serialize)]
pub struct EventTotals {
    pub total: usize,
    pub decoded: usize,
}

impl Engine {
    pub fn new(data: DataDir, link: Arc<dyn Link>, relay: Option<Relay>) -> Engine {
        Engine {
            inner: Arc::new(Inner {
                data,
                link,
                relay,
                jobs: SyncJobs::default(),
                ring_busy: tokio::sync::Mutex::new(()),
                quiet: None,
            }),
        }
    }

    /// Use a shorter response window than upstream's default (tests only).
    pub fn with_quiet(self, quiet: Duration) -> Engine {
        let i = Arc::try_unwrap(self.inner)
            .ok()
            .expect("with_quiet before the engine is shared");
        Engine {
            inner: Arc::new(Inner {
                quiet: Some(quiet),
                ..i
            }),
        }
    }

    pub fn data(&self) -> &DataDir {
        &self.inner.data
    }

    pub fn relay(&self) -> Option<&Relay> {
        self.inner.relay.as_ref()
    }

    pub fn link_status(&self) -> LinkStatus {
        self.inner.link.status()
    }

    pub fn sync_status(&self) -> crate::jobs::JobStatus {
        self.inner.jobs.status()
    }

    /// Start a sync in the background.
    pub fn start_sync(&self) -> Result<tokio::task::JoinHandle<()>, AlreadyRunning> {
        let inner = self.inner.clone();
        self.inner
            .jobs
            .start(move |progress| sync_once(inner, progress))
    }

    /// Install a key on the configured, factory-reset ring (the key on file
    /// if there is one, else a new one). Refused while a sync runs.
    pub async fn pair(&self) -> Result<PairReport, PairError> {
        let inner = &self.inner;
        let _busy = inner.ring_busy.try_lock().map_err(|_| PairError::Busy)?;
        let ring = inner
            .data
            .ring()
            .map_err(PairError::Save)?
            .ok_or(PairError::NoRing)?;
        let existing = inner.data.key().map_err(PairError::Save)?;
        let conn = inner.link.open(&ring).await?;
        let client = match inner.quiet {
            Some(q) => OuraClient::new(conn).with_quiet(q),
            None => OuraClient::new(conn),
        };
        let result = pair::run(&client, existing, |k| inner.data.save_key(k)).await;
        client.transport().close().await;
        result
    }

    /// What is known about the ring, from the files and the database. Reads
    /// only; never touches the ring.
    pub fn ring_summary(&self) -> std::io::Result<RingSummary> {
        let data = &self.inner.data;
        let ring = data.ring()?;
        let mut summary = RingSummary {
            configured: ring.is_some(),
            has_key: data.key()?.is_some(),
            address: ring.and_then(|r| r.address),
            link: self.link_status(),
            device: None,
            battery: None,
            events: EventTotals::default(),
            sync: self.sync_status(),
        };
        if !data.db_path().exists() {
            return Ok(summary);
        }
        let store = Store::open_read_only(data.db_path()).map_err(std::io::Error::other)?;
        if let Some((
            serial,
            hardware_id,
            firmware,
            api_version,
            _mac,
            _updated,
            last_sync_unix,
            cursor,
        )) = store.device_info().map_err(std::io::Error::other)?
        {
            let (total, decoded) = store
                .serial_event_totals(&serial)
                .map_err(std::io::Error::other)?;
            summary.events = EventTotals { total, decoded };
            summary.battery = latest_battery(data, &serial).map_err(std::io::Error::other)?;
            summary.device = Some(Device {
                serial,
                hardware_id,
                firmware,
                api_version,
                last_sync_unix,
                cursor,
            });
        }
        Ok(summary)
    }
}

/// The newest battery reading. oura-store writes these (`insert_battery`) but
/// has no reader for them, so this reads its `readings` table directly; the
/// engine test pins it against a real sync.
fn latest_battery(data: &DataDir, serial: &str) -> rusqlite::Result<Option<BatteryReading>> {
    let conn = rusqlite::Connection::open_with_flags(
        data.db_path(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    conn.query_row(
        "SELECT value, captured_unix FROM readings
         WHERE serial = ?1 AND kind = 'battery_percent' ORDER BY id DESC LIMIT 1",
        [serial],
        |r| {
            Ok(BatteryReading {
                percent: r.get::<_, f64>(0)?.round() as u8,
                captured_unix: r.get(1)?,
            })
        },
    )
    .optional()
}

async fn sync_once(inner: Arc<Inner>, progress: Progress) -> Result<SyncReport, SyncError> {
    let ring = inner
        .data
        .ring()
        .map_err(|e| SyncError::Engine(e.to_string()))?
        .ok_or(SyncError::NoRing)?;
    let key = inner
        .data
        .key()
        .map_err(|e| SyncError::Engine(e.to_string()))?
        .ok_or(SyncError::NoKey)?;
    let _busy = inner.ring_busy.lock().await;
    progress.report(Phase::Connecting);
    let conn = inner.link.open(&ring).await?;
    let db = inner.data.db_path();
    let quiet = inner.quiet;

    // oura-store's Store is not Sync, so a future holding it across an await
    // cannot move between threads. Run the sync on a blocking thread, driving
    // it there; the relay's channels and timers are the runtime's all the same.
    let handle = tokio::runtime::Handle::current();
    let result = tokio::task::spawn_blocking(move || {
        handle.block_on(async move {
            let client = match quiet {
                Some(q) => OuraClient::new(conn).with_quiet(q),
                None => OuraClient::new(conn),
            };
            let result = async {
                let store = Store::open(&db)?;
                sync::run(&client, &store, &key, &mut |p| progress.report(p)).await
            }
            .await;
            client.transport().close().await;
            result
        })
    })
    .await;
    result.map_err(|e| SyncError::Engine(format!("sync thread: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::RingConfig;
    use crate::fake::FakeShell;
    use crate::jobs::JobState;
    use crate::link::RelayLink;
    use crate::sync::tests::{gen3_ring, key};

    fn engine(dir: &std::path::Path) -> (Engine, Relay) {
        let relay = Relay::default();
        let link = Arc::new(RelayLink::new(relay.clone(), Duration::from_secs(1)));
        let e = Engine::new(DataDir::open(dir).unwrap(), link, Some(relay.clone()))
            .with_quiet(Duration::from_millis(20));
        (e, relay)
    }

    #[tokio::test]
    async fn a_sync_needs_a_ring_and_a_key() {
        let dir = tempfile::tempdir().unwrap();
        let (e, _relay) = engine(dir.path());
        e.start_sync().unwrap().await.unwrap();
        assert_eq!(e.sync_status().error.as_deref(), Some("no ring set up yet"));
        e.data()
            .save_ring(&RingConfig {
                address: Some("AA".into()),
                name: None,
            })
            .unwrap();
        e.start_sync().unwrap().await.unwrap();
        assert_eq!(
            e.sync_status().error.as_deref(),
            Some("no auth key for the ring yet")
        );
        e.data().save_key(&key()).unwrap();
        e.start_sync().unwrap().await.unwrap();
        let err = e.sync_status().error.unwrap();
        assert!(err.contains("no shell"), "{err}");
    }

    #[tokio::test]
    async fn syncs_through_the_relay_and_summarises_the_ring() {
        let dir = tempfile::tempdir().unwrap();
        let (e, relay) = engine(dir.path());
        let before = e.ring_summary().unwrap();
        assert!(!before.configured && before.device.is_none());

        e.data()
            .save_ring(&RingConfig {
                address: Some("AA".into()),
                name: None,
            })
            .unwrap();
        e.data().save_key(&key()).unwrap();
        let _shell = FakeShell::attach(&relay, gen3_ring());
        e.start_sync().unwrap().await.unwrap();

        let s = e.ring_summary().unwrap();
        assert_eq!(s.sync.state, JobState::Succeeded, "{:?}", s.sync.error);
        let device = s.device.unwrap();
        assert_eq!(
            (
                device.serial.as_str(),
                device.firmware.as_str(),
                device.cursor
            ),
            ("RNGTEST1", "3.4.3", 3)
        );
        assert_eq!(s.battery.unwrap().percent, 72);
        assert_eq!(s.events.total, 2);
        assert!(s.configured && s.has_key);
        // The sync hung up afterwards.
        let mut watch = relay.watch();
        tokio::time::timeout(
            Duration::from_secs(1),
            watch.wait_for(|s| s.ring == crate::relay::LinkState::Disconnected),
        )
        .await
        .unwrap()
        .unwrap();
    }
}
