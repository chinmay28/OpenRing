//! The composition root: the data directory, the way to the ring and the sync
//! job, put together once. Both binaries build exactly this; the API only
//! calls into it.

use std::sync::Arc;
use std::time::Duration;

use oura_link::OuraClient;
use oura_store::Store;
use rusqlite::OptionalExtension;
use serde::Serialize;

use crate::analysis::Analysis;
use crate::data::DataDir;
use crate::homeapi::{self, Remote as _};
use crate::jobs::JobState;
use crate::jobs::{AlreadyRunning, Progress, SyncJobs};
use crate::link::{Link, LinkStatus};
use crate::live::{self, Limits, LiveHub, LiveState, Session, Subscription};
use crate::nights::Timeline;
use crate::pair::{self, PairError, PairReport};
use crate::relay::Relay;
use crate::ringops::{self, Change, Features};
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
    analysis: Analysis,
    live: LiveHub,
    live_limits: Limits,
    /// Held while a HomeAPI push or restore runs: one at a time.
    homeapi_busy: std::sync::Mutex<()>,
    /// Held while the phone's step file is read and rewritten.
    phone_steps: std::sync::Mutex<()>,
    /// Held while Oura's kept export is read and rewritten.
    oura_busy: std::sync::Mutex<()>,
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
                analysis: Analysis::default(),
                live: LiveHub::default(),
                live_limits: Limits::default(),
                phone_steps: std::sync::Mutex::new(()),
                oura_busy: std::sync::Mutex::new(()),
                homeapi_busy: std::sync::Mutex::new(()),
            }),
        }
    }

    fn configure(self, f: impl FnOnce(&mut Inner)) -> Engine {
        let mut i = Arc::try_unwrap(self.inner)
            .ok()
            .expect("configure the engine before it is shared");
        f(&mut i);
        Engine { inner: Arc::new(i) }
    }

    /// Use a shorter response window than upstream's default (tests only).
    pub fn with_quiet(self, quiet: Duration) -> Engine {
        self.configure(|i| i.quiet = Some(quiet))
    }

    /// How often live streams check whether to stop, and their cap (tests use short ones).
    pub fn with_live_limits(self, limits: Limits) -> Engine {
        self.configure(|i| i.live_limits = limits)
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
        if let Ok(report) = &result {
            // Only a factory-reset ring takes a key, and a reset can restart
            // the ring's clock: a cursor from before would then sit past
            // every time it can report, and no sync would bring anything.
            let (db, serial) = (inner.data.db_path(), report.serial.clone());
            let restarted = blocking_io(move || restart_cursor(&db, &serial)).await;
            if let Err(e) = restarted {
                tracing::warn!("restarting the sync cursor after pairing: {e}");
            }
        }
        result
    }

    /// Tell the configured ring to reset to factory settings, for the first
    /// screen: a ring that was set up before only pairs once it is reset.
    /// With the key on file it is authenticated first, as the ring expects;
    /// without one (the key was lost with an earlier install) the command is
    /// sent as it is, which a ring may ignore: `authenticated` says which.
    /// The shell confirms with the owner; there may be no serial to type.
    pub async fn reset_ring(&self) -> Result<ResetReport, RingOpError> {
        let inner = &self.inner;
        let ring = inner.data.ring()?.ok_or(RingOpError::NoRing)?;
        let key = inner.data.key()?;
        let _busy = inner.ring_busy.try_lock().map_err(|_| RingOpError::Busy)?;
        let conn = inner.link.open(&ring).await?;
        let client = match inner.quiet {
            Some(q) => OuraClient::new(conn).with_quiet(q),
            None => OuraClient::new(conn),
        };
        let authenticated = match key {
            Some(k) => client.authenticate(&k).await.is_ok(),
            None => false,
        };
        let result = ringops::factory_reset(&client).await;
        client.transport().close().await;
        inner.data.remove_json(FEATURES_FILE)?;
        result?;
        Ok(ResetReport { authenticated })
    }

    /// The measurements as last read from the ring (never touches it).
    pub fn cached_features(&self) -> std::io::Result<Features> {
        Ok(self
            .inner
            .data
            .read_json::<Features>(FEATURES_FILE)?
            .unwrap_or_default())
    }

    /// Read the measurements from the ring, and keep them for next time.
    pub async fn read_features(&self) -> Result<Features, RingOpError> {
        let (_busy, client) = self.connect().await?;
        let features = ringops::read(&client, crate::sync::unix_now() as i64).await;
        client.transport().close().await;
        self.inner.data.write_json(FEATURES_FILE, &features)?;
        Ok(features)
    }

    /// Switch measurements on or off, then read them all back.
    pub async fn set_features(&self, changes: &[Change]) -> Result<Features, RingOpError> {
        let changes = ringops::validate(changes).map_err(RingOpError::Invalid)?;
        let (_busy, client) = self.connect().await?;
        let result = ringops::write(&client, &changes, crate::sync::unix_now() as i64).await;
        client.transport().close().await;
        let features = result?;
        self.inner.data.write_json(FEATURES_FILE, &features)?;
        Ok(features)
    }

    /// Wipe the ring, if `confirm` is its serial (or the serial's last four).
    /// The key on file is kept: pairing the reset ring installs it again.
    pub async fn factory_reset(&self, confirm: &str) -> Result<(), RingOpError> {
        let serial = self
            .ring_summary()?
            .device
            .map(|d| d.serial)
            .ok_or_else(|| {
                RingOpError::Invalid("sync the ring once first: its serial confirms a reset".into())
            })?;
        if !ringops::confirms(confirm, &serial) {
            return Err(RingOpError::Invalid(format!(
                "type the ring's serial ({serial}) to confirm"
            )));
        }
        let (_busy, client) = self.connect().await?;
        let result = ringops::factory_reset(&client).await;
        client.transport().close().await;
        self.inner.data.remove_json(FEATURES_FILE)?;
        Ok(result?)
    }

    /// Decode every stored event again with this build's decoders (as
    /// upstream's `oura redecode`). Holds the ring meanwhile.
    /// `(decoded, total)` rows.
    pub async fn redecode(&self) -> Result<(usize, usize), RingOpError> {
        let _busy = self
            .inner
            .ring_busy
            .try_lock()
            .map_err(|_| RingOpError::Busy)?;
        let db = self.inner.data.db_path();
        if !db.exists() {
            return Err(RingOpError::Invalid(
                "nothing stored yet: sync the ring first".into(),
            ));
        }
        blocking_io(move || {
            Store::open(&db)
                .and_then(|s| s.redecode())
                .map_err(std::io::Error::other)
        })
        .await
        .map_err(RingOpError::Engine)
    }

    /// The ring, open and authenticated, held against syncs and live streams.
    async fn connect(
        &self,
    ) -> Result<
        (
            tokio::sync::MutexGuard<'_, ()>,
            OuraClient<crate::link::Opened>,
        ),
        RingOpError,
    > {
        let inner = &self.inner;
        let ring = inner.data.ring()?.ok_or(RingOpError::NoRing)?;
        let key = inner.data.key()?.ok_or(RingOpError::NoKey)?;
        let busy = inner.ring_busy.try_lock().map_err(|_| RingOpError::Busy)?;
        let conn = inner.link.open(&ring).await?;
        let client = match inner.quiet {
            Some(q) => OuraClient::new(conn).with_quiet(q),
            None => OuraClient::new(conn),
        };
        if let Err(e) = client.authenticate(&key).await {
            client.transport().close().await;
            return Err(e.into());
        }
        Ok((busy, client))
    }

    /// The nights in the database, recomputed only when it has changed.
    /// Nights still to be staged start being staged in the background:
    /// each shows its stages once done.
    pub async fn nights(&self) -> Result<Arc<Timeline>, String> {
        let inner = self.inner.clone();
        let t = tokio::task::spawn_blocking(move || inner.analysis.timeline(&inner.data.db_path()))
            .await
            .map_err(|e| format!("analysis thread: {e}"))??;
        if !t.pending.is_empty() {
            stage_in_background(&self.inner);
        }
        Ok(t)
    }

    /// Stages every pending night now (tests; the engine does it by itself).
    pub async fn stage_nights(&self) -> Result<usize, String> {
        let inner = self.inner.clone();
        tokio::task::spawn_blocking(move || inner.analysis.stage_pending(&inner.data.db_path()))
            .await
            .map_err(|e| format!("staging thread: {e}"))?
    }

    /// The ring's events: counts by kind and the newest, recomputed only when
    /// the database has changed.
    pub async fn events(&self) -> Result<Arc<crate::events::EventLog>, String> {
        let inner = self.inner.clone();
        tokio::task::spawn_blocking(move || inner.analysis.events(&inner.data.db_path()))
            .await
            .map_err(|e| format!("analysis thread: {e}"))?
    }

    /// Activity: totals by the quarter hour and workouts, recomputed only
    /// when the database has changed.
    /// With the phone's step count averaged in, when the shell sent one.
    pub async fn activity(&self) -> Result<crate::activity::Activity, String> {
        let inner = self.inner.clone();
        let ring =
            tokio::task::spawn_blocking(move || inner.analysis.activity(&inner.data.db_path()))
                .await
                .map_err(|e| format!("analysis thread: {e}"))??;
        let phone = self.phone_steps().map_err(|e| e.to_string())?;
        let health = self.health().map_err(|e| e.to_string())?;
        Ok(ring.serve(&phone, &health))
    }

    /// Weights over time: Health Connect's measurements, and the ring
    /// profile's newest (what the ring computes with).
    pub async fn body(&self) -> Result<Body, String> {
        let ring = self.activity().await?.ring.weight;
        let health = self.health().map_err(|e| e.to_string())?;
        Ok(Body {
            weights: health.weights,
            ring_weight: ring.map(|(t, kg)| crate::health::Weight {
                time: if t == i64::MIN { 0 } else { t },
                kg,
            }),
        })
    }

    /// VO2 max: Health Connect's measurement when fresh, else the estimate
    /// from resting heart rate and the ring profile's age.
    pub async fn vo2max(&self) -> Result<crate::vo2max::Vo2Max, String> {
        let nights = self.nights().await?;
        let inner = self.inner.clone();
        let profile =
            tokio::task::spawn_blocking(move || inner.analysis.profile(&inner.data.db_path()))
                .await
                .map_err(|e| format!("analysis thread: {e}"))??;
        let health = self.health().map_err(|e| e.to_string())?;
        let summaries: Vec<_> = nights.nights.iter().map(|n| n.summary.clone()).collect();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        Ok(crate::vo2max::compute(
            &summaries,
            profile.as_ref(),
            &health.vo2max,
            now,
        ))
    }

    /// Daytime stress and recovery, and resilience over two weeks.
    pub async fn stress(&self) -> Result<Arc<crate::stress::Stress>, String> {
        // The nights' stages feed the scores that sleep recovery reads.
        self.nights().await?;
        let inner = self.inner.clone();
        tokio::task::spawn_blocking(move || inner.analysis.stress(&inner.data.db_path()))
            .await
            .map_err(|e| format!("analysis thread: {e}"))?
    }

    /// What Health Connect sent, beyond steps.
    pub fn health(&self) -> std::io::Result<crate::health::HealthData> {
        Ok(self
            .inner
            .data
            .read_json(crate::health::FILE)?
            .unwrap_or_default())
    }

    /// Take the shell's update from Health Connect.
    pub fn merge_health(
        &self,
        update: &crate::health::HealthUpdate,
    ) -> Result<(), PhoneStepsError> {
        let _guard = self
            .inner
            .phone_steps
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let mut data = self.health()?;
        data.merge(update).map_err(PhoneStepsError::Invalid)?;
        Ok(self.inner.data.write_json(crate::health::FILE, &data)?)
    }

    /// The owner stopped sharing Health Connect: forget what it sent.
    pub fn clear_health(&self) -> std::io::Result<()> {
        let _guard = self
            .inner
            .phone_steps
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        self.inner.data.remove_json(crate::health::FILE)
    }

    /// The phone's step count by the hour, as the shell last sent it.
    pub fn phone_steps(&self) -> std::io::Result<crate::steps::PhoneSteps> {
        Ok(self
            .inner
            .data
            .read_json(crate::steps::PHONE_FILE)?
            .unwrap_or_default())
    }

    /// Take the shell's hours of the phone's count (Health Connect).
    pub fn merge_phone_steps(
        &self,
        hours: &[crate::steps::PhoneHour],
    ) -> Result<(), PhoneStepsError> {
        let _guard = self
            .inner
            .phone_steps
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let mut phone = self.phone_steps()?;
        phone.merge(hours).map_err(PhoneStepsError::Invalid)?;
        Ok(self
            .inner
            .data
            .write_json(crate::steps::PHONE_FILE, &phone)?)
    }

    /// The owner stopped sharing the phone's count: forget it.
    pub fn clear_phone_steps(&self) -> std::io::Result<()> {
        let _guard = self
            .inner
            .phone_steps
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        self.inner.data.remove_json(crate::steps::PHONE_FILE)
    }

    /// Copy the database for the owner to take away (`None` before the first
    /// sync). Replaces the previous export.
    pub async fn export_database(&self) -> Result<Option<crate::export::Export>, String> {
        let inner = self.inner.clone();
        blocking_io(move || {
            crate::export::write(
                &inner.data.db_path(),
                &inner.data.root().join(crate::export::DIR),
                crate::sync::unix_now() as i64,
            )
        })
        .await
    }

    /// A place for an upload to wait for [`Engine::import_database`].
    pub fn import_upload(&self) -> std::io::Result<std::path::PathBuf> {
        crate::import::upload_path(&self.inner.data.root().join(crate::import::DIR))
    }

    /// Add the records of the export at `upload` to the database (see
    /// [`crate::import`]). Holds the ring meanwhile, so no sync writes
    /// alongside. The upload is removed either way.
    pub async fn import_database(
        &self,
        upload: std::path::PathBuf,
    ) -> Result<crate::import::Report, RingOpError> {
        use crate::import::{self, ImportError};
        let Ok(_busy) = self.inner.ring_busy.try_lock() else {
            import::discard(&upload);
            return Err(RingOpError::Busy);
        };
        let db = self.inner.data.db_path();
        tokio::task::spawn_blocking(move || {
            let result = import::merge(&upload, &db);
            import::discard(&upload);
            result
        })
        .await
        .map_err(|e| RingOpError::Engine(format!("engine thread: {e}")))?
        .map_err(|e| match e {
            ImportError::NotAnExport(_) => RingOpError::Invalid(e.to_string()),
            ImportError::Failed(e) => RingOpError::Engine(e),
        })
    }

    /// What is kept of Oura's exports (see [`crate::oura`]).
    pub fn oura_status(&self) -> crate::oura::Status {
        self.inner
            .analysis
            .oura(&self.inner.data.db_path())
            .status()
    }

    /// Add Oura's data export at `upload` (its zip, or one CSV file of it)
    /// to what is kept of them. The ring's records are not touched. The
    /// upload is removed either way.
    pub async fn import_oura(
        &self,
        upload: std::path::PathBuf,
    ) -> Result<crate::oura::Report, RingOpError> {
        use crate::oura::{self, OuraError};
        let inner = self.inner.clone();
        tokio::task::spawn_blocking(move || {
            let export = oura::read(&upload);
            crate::import::discard(&upload);
            let export = export.map_err(|e| match e {
                OuraError::NotAnExport(_) => RingOpError::Invalid(e.to_string()),
                OuraError::Failed(e) => RingOpError::Engine(e),
            })?;
            let _guard = inner.oura_busy.lock().unwrap_or_else(|p| p.into_inner());
            let mut kept: oura::OuraData = inner.data.read_json(oura::FILE)?.unwrap_or_default();
            let report = kept.merge(&export);
            inner.data.write_json(oura::FILE, &kept)?;
            inner.analysis.oura_changed();
            Ok(report)
        })
        .await
        .map_err(|e| RingOpError::Engine(format!("engine thread: {e}")))?
    }

    /// Forget Oura's exports: the nights only they had go, the ring's stay.
    pub fn clear_oura(&self) -> std::io::Result<()> {
        let _guard = self
            .inner
            .oura_busy
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        self.inner.data.remove_json(crate::oura::FILE)?;
        self.inner.analysis.oura_changed();
        Ok(())
    }

    /// The export called `name`, if it is one and still there.
    pub fn export_file(&self, name: &str) -> Option<std::path::PathBuf> {
        crate::export::find(&self.inner.data.root().join(crate::export::DIR), name)
    }

    /// What runs beside the API for the engine's life: the decoder upgrade,
    /// once, then the HomeAPI schedule. Both binaries call this.
    pub fn spawn_background(&self) {
        // An upload a stopped engine left behind is of no use to this one.
        crate::import::sweep(&self.inner.data.root().join(crate::import::DIR));
        let engine = self.clone();
        tokio::spawn(async move {
            match engine.upgrade_decodes().await {
                Ok(true) => tracing::info!("stored events re-decoded with this build's decoders"),
                Ok(false) => {}
                Err(e) => tracing::warn!("re-decoding stored events: {e}"),
            }
        });
        self.spawn_homeapi_loop();
    }

    /// Bring stored events up to this build's decoders, if an update brought
    /// newer ones (oura-store's own resumable migration, which otherwise runs
    /// only when a sync opens the database). Holds the ring meanwhile, so no
    /// sync writes alongside. True when it migrated anything.
    pub async fn upgrade_decodes(&self) -> Result<bool, String> {
        let inner = self.inner.clone();
        let _busy = self.inner.ring_busy.lock().await;
        blocking_io(move || {
            Store::migrate_if_writable(inner.data.db_path()).map_err(std::io::Error::other)
        })
        .await
    }

    /// Watch the ring's live heart rate: joins the running stream, or starts
    /// one. The stream ends when every subscription is dropped.
    pub fn live_hr(&self) -> Subscription {
        let inner = self.inner.clone();
        self.inner.live.join(move |session| {
            tokio::spawn(live_once(inner, session));
        })
    }

    /// The HomeAPI copy's settings (password redacted) and its last push.
    pub fn homeapi_status(&self) -> std::io::Result<HomeApiStatus> {
        let data = &self.inner.data;
        let config: Option<homeapi::Config> = data.read_json(HOMEAPI_CONFIG)?;
        let pushed: homeapi::Pushed = data.read_json(HOMEAPI_STATE)?.unwrap_or_default();
        Ok(HomeApiStatus {
            configured: config.is_some(),
            url: config
                .as_ref()
                .and_then(|c| homeapi::Target::parse(&c.url).ok())
                .map(|t| t.redacted()),
            category: config.as_ref().map(|c| c.category.clone()),
            every_minutes: config.as_ref().map(|c| c.every_minutes),
            backup_key: config.as_ref().is_some_and(|c| c.backup_key),
            last_attempt_unix: pushed.last_attempt_unix,
            last_success_unix: pushed.last_success_unix,
            last_error: pushed.last_error,
            last_report: pushed.last_report,
        })
    }

    /// Copy to the HomeAPI at `config.url` from now on: checked to answer as
    /// a HomeAPI first. Returns its version. A new server or category starts
    /// the copy from scratch.
    pub async fn set_homeapi(&self, config: homeapi::Config) -> Result<String, HomeApiError> {
        let target = config.validate().map_err(HomeApiError::Invalid)?;
        let inner = self.inner.clone();
        blocking(move || {
            let version = homeapi::HttpRemote::new(target).health()?;
            inner.data.write_json(HOMEAPI_CONFIG, &config)?;
            Ok(version)
        })
        .await
    }

    /// Stop copying (what is on the server stays there).
    pub fn clear_homeapi(&self) -> std::io::Result<()> {
        self.inner.data.remove_json(HOMEAPI_CONFIG)?;
        self.inner.data.remove_json(HOMEAPI_STATE)
    }

    /// Copy what changed to HomeAPI now.
    pub async fn push_homeapi(&self) -> Result<homeapi::PushReport, HomeApiError> {
        let inner = self.inner.clone();
        blocking(move || push_homeapi_blocking(&inner)).await
    }

    /// Set the ring up from what a HomeAPI holds (`openring-ring`): its
    /// address and name, and its key if one was copied. Keeps the HomeAPI
    /// settings, so the copy carries on from this install. Returns whether
    /// a key came back (without one, the ring still needs pairing).
    pub async fn restore_from_homeapi(
        &self,
        config: homeapi::Config,
    ) -> Result<bool, HomeApiError> {
        let target = config.validate().map_err(HomeApiError::Invalid)?;
        let inner = self.inner.clone();
        blocking(move || {
            let _busy = inner
                .homeapi_busy
                .try_lock()
                .map_err(|_| HomeApiError::Busy)?;
            let backup = homeapi::restore(&homeapi::HttpRemote::new(target), &config.category)?;
            let ring = crate::data::RingConfig {
                address: backup.address,
                name: backup.name,
            };
            ring.validate().map_err(HomeApiError::Invalid)?;
            if let Some(k) = &backup.key {
                let key = crate::data::parse_key(k).map_err(HomeApiError::Invalid)?;
                inner.data.save_key(&key)?;
            }
            inner.data.save_ring(&ring)?;
            inner.data.write_json(HOMEAPI_CONFIG, &config)?;
            Ok(backup.key.is_some())
        })
        .await
    }

    /// Push to HomeAPI whenever its interval has passed since the last
    /// attempt, checking once a minute, for as long as the engine runs. The
    /// schedule lives in `homeapi-state.json`, so an engine that was not
    /// running at the due time pushes at its next check.
    pub fn spawn_homeapi_loop(&self) -> tokio::task::JoinHandle<()> {
        let inner = self.inner.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            loop {
                tick.tick().await;
                let inner = inner.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    if homeapi_due(&inner.data, crate::sync::unix_now() as i64) {
                        if let Err(e) = push_homeapi_blocking(&inner) {
                            tracing::warn!("homeapi: {e}");
                        }
                    }
                })
                .await;
            }
        })
    }

    pub fn live_status(&self) -> live::LiveStatus {
        self.inner.live.status()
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

/// What [`Engine::reset_ring`] did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ResetReport {
    /// The reset was sent after authenticating with the key on file. Without
    /// that, a ring that still has a key may not have listened.
    pub authenticated: bool,
}

/// Start `serial`'s next sync from the beginning (duplicates are ignored).
/// oura-store has `set_cursor`, which also stamps a sync that didn't happen,
/// so this writes its `sync_state` directly; the engine's tests pin it.
fn restart_cursor(db: &std::path::Path, serial: &str) -> std::io::Result<()> {
    if !db.exists() {
        return Ok(());
    }
    let conn = rusqlite::Connection::open(db).map_err(std::io::Error::other)?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(std::io::Error::other)?;
    conn.execute(
        "UPDATE sync_state SET next_cursor = 0 WHERE serial = ?1",
        [serial],
    )
    .map_err(std::io::Error::other)?;
    Ok(())
}

/// The newest battery reading. oura-store writes these (`insert_battery`) but
/// has no reader for them, so this reads its `readings` table directly; the
/// engine test pins it against a real sync. Newest by when it was taken: an
/// import ([`crate::import`]) adds older readings under newer ids.
fn latest_battery(data: &DataDir, serial: &str) -> rusqlite::Result<Option<BatteryReading>> {
    let conn = rusqlite::Connection::open_with_flags(
        data.db_path(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    conn.query_row(
        "SELECT value, captured_unix FROM readings
         WHERE serial = ?1 AND kind = 'battery_percent'
         ORDER BY captured_unix DESC, id DESC LIMIT 1",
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

async fn live_once(inner: Arc<Inner>, session: Session) {
    let fail = |m: String| session.status(LiveState::Failed, Some(m));
    let ring = match inner.data.ring() {
        Ok(Some(r)) => r,
        Ok(None) => return fail("no ring set up yet".into()),
        Err(e) => return fail(e.to_string()),
    };
    let key = match inner.data.key() {
        Ok(Some(k)) => k,
        Ok(None) => return fail("no auth key for the ring yet".into()),
        Err(e) => return fail(e.to_string()),
    };
    let _busy = match inner.ring_busy.try_lock() {
        Ok(b) => b,
        Err(_) => {
            session.status(LiveState::Waiting, Some("a sync is using the ring".into()));
            let b = inner.ring_busy.lock().await;
            if !session.wanted() {
                return session.status(LiveState::Ended, Some("nobody is watching".into()));
            }
            b
        }
    };
    session.status(LiveState::Connecting, None);
    let conn = match inner.link.open(&ring).await {
        Ok(c) => c,
        Err(e) => return fail(e.to_string()),
    };
    let client = match inner.quiet {
        Some(q) => OuraClient::new(conn).with_quiet(q),
        None => OuraClient::new(conn),
    };
    match client.authenticate(&key).await {
        Ok(_) => {
            // A sync asked for while streaming stops it within one check.
            let no_sync = || inner.jobs.status().state != JobState::Running;
            live::stream(&client, &session, inner.live_limits, no_sync).await;
        }
        Err(e) => fail(e.to_string()),
    }
    client.transport().close().await;
}

/// Run file work on a blocking thread.
async fn blocking_io<T: Send + 'static>(
    f: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| format!("engine thread: {e}"))?
        .map_err(|e| e.to_string())
}

/// The HomeAPI settings and the push's memory, in the data directory.
const HOMEAPI_CONFIG: &str = "homeapi.json";
const HOMEAPI_STATE: &str = "homeapi-state.json";

/// What `/api/homeapi` reports. The address's password is never in it.
#[derive(Debug, Serialize)]
pub struct HomeApiStatus {
    pub configured: bool,
    pub url: Option<String>,
    pub category: Option<String>,
    pub every_minutes: Option<u32>,
    pub backup_key: bool,
    pub last_attempt_unix: Option<i64>,
    pub last_success_unix: Option<i64>,
    pub last_error: Option<String>,
    pub last_report: Option<homeapi::PushReport>,
}

/// The measurements' cache in the data directory.
pub const FEATURES_FILE: &str = "features.json";

/// What `/api/body` reports.
#[derive(Debug, Serialize)]
pub struct Body {
    /// Measured (Health Connect), oldest first.
    pub weights: Vec<crate::health::Weight>,
    /// The ring profile's weight and when it was set (0: unknown).
    pub ring_weight: Option<crate::health::Weight>,
}

/// Why the phone's steps (or Health Connect's other data) weren't kept.
#[derive(Debug)]
pub enum PhoneStepsError {
    /// The hours were wrong: none of them kept.
    Invalid(String),
    Io(std::io::Error),
}

impl From<std::io::Error> for PhoneStepsError {
    fn from(e: std::io::Error) -> Self {
        PhoneStepsError::Io(e)
    }
}

/// Why something asked of the ring itself didn't happen.
#[derive(Debug, thiserror::Error)]
pub enum RingOpError {
    #[error("no ring set up yet")]
    NoRing,
    #[error("no auth key for the ring yet")]
    NoKey,
    #[error("the ring is busy (a sync or a live stream is using it)")]
    Busy,
    #[error("{0}")]
    Invalid(String),
    #[error("ring: {0}")]
    Link(#[from] oura_link::Error),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Engine(String),
}

#[derive(Debug, thiserror::Error)]
pub enum HomeApiError {
    #[error("no HomeAPI set up")]
    NotConfigured,
    #[error("a HomeAPI copy is already running")]
    Busy,
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Remote(#[from] homeapi::RemoteError),
    #[error(transparent)]
    Restore(#[from] homeapi::RestoreError),
    #[error("{0}")]
    Engine(String),
}

impl From<std::io::Error> for HomeApiError {
    fn from(e: std::io::Error) -> HomeApiError {
        HomeApiError::Engine(e.to_string())
    }
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, HomeApiError> + Send + 'static,
) -> Result<T, HomeApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| HomeApiError::Engine(format!("homeapi thread: {e}")))?
}

fn homeapi_due(data: &DataDir, now: i64) -> bool {
    let Ok(Some(config)) = data.read_json::<homeapi::Config>(HOMEAPI_CONFIG) else {
        return false;
    };
    let last = data
        .read_json::<homeapi::Pushed>(HOMEAPI_STATE)
        .ok()
        .flatten()
        .and_then(|p| p.last_attempt_unix);
    last.is_none_or(|t| now - t >= i64::from(config.every_minutes) * 60)
}

/// One push, start to end: the nights and naps, the ring, what changed.
fn push_homeapi_blocking(inner: &Inner) -> Result<homeapi::PushReport, HomeApiError> {
    let _busy = inner
        .homeapi_busy
        .try_lock()
        .map_err(|_| HomeApiError::Busy)?;
    let data = &inner.data;
    let config: homeapi::Config = data
        .read_json(HOMEAPI_CONFIG)?
        .ok_or(HomeApiError::NotConfigured)?;
    let target = config.validate().map_err(HomeApiError::Invalid)?;
    let remote = homeapi::HttpRemote::new(target.clone());
    let timeline = inner
        .analysis
        .timeline(&data.db_path())
        .map_err(HomeApiError::Engine)?;
    let nights: Vec<_> = timeline.nights.iter().map(|n| n.summary.clone()).collect();
    let naps: Vec<_> = timeline.naps.iter().map(|n| n.summary.clone()).collect();
    let backup = data.ring()?.map(|r| homeapi::RingBackup {
        address: r.address,
        name: r.name,
        key: None,
    });
    let backup = match backup {
        Some(mut b) if config.backup_key => {
            b.key = data.key()?.map(hex::encode);
            Some(b)
        }
        b => b,
    };
    let entries = homeapi::entries(&nights, &naps, &ring_facts(data), backup.as_ref());
    let mut pushed: homeapi::Pushed = data.read_json(HOMEAPI_STATE)?.unwrap_or_default();
    let result = homeapi::push(
        &remote,
        &config,
        &target,
        &entries,
        &mut pushed,
        crate::sync::unix_now() as i64,
    );
    data.write_json(HOMEAPI_STATE, &pushed)?;
    Ok(result?)
}

/// What the store knows about the ring, for `openring-latest`.
fn ring_facts(data: &DataDir) -> homeapi::RingFacts {
    let Ok(store) = Store::open_read_only(data.db_path()) else {
        return homeapi::RingFacts::default();
    };
    let Ok(Some((serial, _hw, firmware, _api, _mac, _updated, last_sync, _cursor))) =
        store.device_info()
    else {
        return homeapi::RingFacts::default();
    };
    let battery = latest_battery(data, &serial).ok().flatten();
    homeapi::RingFacts {
        serial: Some(serial),
        firmware: Some(firmware),
        battery_percent: battery.map(|b| b.percent),
        last_sync_unix: Some(last_sync),
    }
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
    let result = result.map_err(|e| SyncError::Engine(format!("sync thread: {e}")))?;
    if result.is_ok() {
        // New nights: stage them, and copy them to HomeAPI, if there is one,
        // in the background.
        stage_in_background(&inner);
        let inner = inner.clone();
        tokio::task::spawn_blocking(move || match push_homeapi_blocking(&inner) {
            Ok(_) | Err(HomeApiError::NotConfigured) => {}
            Err(e) => tracing::warn!("homeapi after sync: {e}"),
        });
    }
    result
}

/// Stages pending nights on a blocking thread, unless that is already
/// running. A failure is logged: the nights stay pending, tried again on the
/// next look.
fn stage_in_background(inner: &Arc<Inner>) {
    if inner.analysis.is_staging() {
        return;
    }
    let inner = inner.clone();
    tokio::task::spawn_blocking(move || {
        match inner.analysis.stage_pending(&inner.data.db_path()) {
            Ok(0) => {}
            Ok(n) => tracing::info!("estimated the stages of {n} nights"),
            Err(e) => tracing::warn!("staging nights: {e}"),
        }
    });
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

    #[test]
    fn homeapi_is_due_once_its_interval_has_passed() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::open(dir.path()).unwrap();
        assert!(!homeapi_due(&data, 1_000), "not set up");
        let config = homeapi::Config {
            url: "http://h".into(),
            category: "openring".into(),
            every_minutes: 60,
            backup_key: false,
        };
        data.write_json(HOMEAPI_CONFIG, &config).unwrap();
        assert!(homeapi_due(&data, 1_000), "never pushed");
        let pushed = homeapi::Pushed {
            last_attempt_unix: Some(1_000),
            ..Default::default()
        };
        data.write_json(HOMEAPI_STATE, &pushed).unwrap();
        assert!(!homeapi_due(&data, 1_000 + 3_599));
        assert!(homeapi_due(&data, 1_000 + 3_600));
    }

    #[tokio::test]
    async fn an_update_with_newer_decoders_re_decodes_what_is_stored() {
        let dir = tempfile::tempdir().unwrap();
        let (e, _relay) = engine(dir.path());
        assert_eq!(e.upgrade_decodes().await, Ok(false), "no database yet");
        drop(Store::open(e.data().db_path()).unwrap());
        assert_eq!(e.upgrade_decodes().await, Ok(false), "already current");
        // As an older build left it.
        rusqlite::Connection::open(e.data().db_path())
            .unwrap()
            .execute(
                "UPDATE store_meta SET value = '0' WHERE key = 'decoder_version'",
                [],
            )
            .unwrap();
        assert_eq!(e.upgrade_decodes().await, Ok(true));
        assert_eq!(e.upgrade_decodes().await, Ok(false));
    }

    /// A restore adds an export's older readings under newer ids: the
    /// battery shown is still the one taken last.
    #[tokio::test]
    async fn the_battery_is_the_newest_reading_after_a_restore() {
        let dir = tempfile::tempdir().unwrap();
        let (e, _relay) = engine(dir.path());
        let old = dir.path().join("old.sqlite");
        let export = Store::open(&old).unwrap();
        export.upsert_device("RING", None, None).unwrap();
        export
            .insert_reading("RING", "battery_percent", 31.0, "%")
            .unwrap();
        drop(export);
        rusqlite::Connection::open(&old)
            .unwrap()
            .execute(
                "UPDATE readings SET captured_unix = captured_unix - 86400",
                [],
            )
            .unwrap();
        let now = Store::open(e.data().db_path()).unwrap();
        now.upsert_device("RING", None, None).unwrap();
        now.insert_reading("RING", "battery_percent", 77.0, "%")
            .unwrap();
        drop(now);

        let upload = e.import_upload().unwrap();
        std::fs::copy(&old, &upload).unwrap();
        e.import_database(upload.clone()).await.unwrap();
        assert!(!upload.exists(), "the upload is gone");
        let battery = latest_battery(e.data(), "RING").unwrap().unwrap();
        assert_eq!(battery.percent, 77);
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

    /// A ring reset on its charger starts its clock again: after pairing
    /// it, the next sync asks from the beginning, not from the old cursor.
    #[tokio::test]
    async fn pairing_a_reset_ring_restarts_its_sync_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let (e, relay) = engine(dir.path());
        e.data()
            .save_ring(&RingConfig {
                address: Some("AA".into()),
                name: None,
            })
            .unwrap();
        e.data().save_key(&key()).unwrap();
        let shell = FakeShell::attach(&relay, gen3_ring());
        e.start_sync().unwrap().await.unwrap();
        let before = e.ring_summary().unwrap().device.unwrap();
        assert_eq!(before.cursor, 3);
        shell.abort();
        let _ = shell.await;

        let _shell = FakeShell::attach(&relay, crate::fake::reset_ring());
        let report = e.pair().await.unwrap();
        assert_eq!(report.serial, "RNGTEST1");
        let after = e.ring_summary().unwrap().device.unwrap();
        assert_eq!(after.cursor, 0);
        assert_eq!(
            after.last_sync_unix, before.last_sync_unix,
            "no sync happened"
        );
        assert_eq!(e.ring_summary().unwrap().events.total, 2, "nothing lost");
    }

    /// The first screen's reset: with the key the ring is authenticated
    /// first; without one the command still goes, and the report says so.
    #[tokio::test]
    async fn the_ring_is_told_to_reset_with_or_without_its_key() {
        let dir = tempfile::tempdir().unwrap();
        let (e, relay) = engine(dir.path());
        assert!(matches!(e.reset_ring().await, Err(RingOpError::NoRing)));
        e.data()
            .save_ring(&RingConfig {
                address: Some("AA".into()),
                name: None,
            })
            .unwrap();
        let ring = gen3_ring();
        let _shell = FakeShell::attach(&relay, ring.clone());

        let report = e.reset_ring().await.unwrap();
        assert!(!report.authenticated);
        let writes = ring.writes();
        assert!(writes.contains(&"1a00".to_string()), "{writes:?}");
        assert!(
            !writes.iter().any(|w| w.starts_with("2f")),
            "no key, no authentication: {writes:?}"
        );

        e.data().save_key(&key()).unwrap();
        let report = e.reset_ring().await.unwrap();
        assert!(report.authenticated);
        let writes = ring.writes();
        assert!(writes.iter().any(|w| w.starts_with("2f")), "{writes:?}");
        assert_eq!(writes.iter().filter(|w| *w == "1a00").count(), 2);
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
