//! The nights and naps, the event log and activity, computed from the database once per change.
//!
//! [`Timeline::build`] reads every event, which is cheap next to a sync but
//! not next to a page load; this keeps the last result and rebuilds only when
//! the database's [`fingerprint`] moves (a sync stored something, a decoder
//! upgrade re-decoded it, the phone added a clock anchor), the
//! [`StageCache`] gained a night, or Oura's export changed
//! ([`Analysis::oura_changed`]). Oura's nights need no database: they are
//! served before the ring's first sync too.
//!
//! [`Analysis::stage_pending`] estimates the stages of the nights the
//! timeline lists as pending, one at a time, each published as it is done.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use oura_store::Store;

use crate::activity::Activity;
use crate::events::{EventLog, RECENT};
use crate::localtime;
use crate::nights::{ring_clock, Timeline};
use crate::oura::OuraData;
use crate::profile::Profile;
use crate::scores;
use crate::staging::{self, StageCache};
use crate::stress::{self, Stress};

#[derive(Default)]
pub struct Analysis {
    last: Mutex<Option<(String, Arc<Analyzed>)>>,
    /// Estimated stages, loaded from beside the database on first use.
    stages: Mutex<Option<StageCache>>,
    /// Moves with every night the cache gains: part of the fingerprint.
    stages_generation: AtomicU64,
    /// Set while [`Self::stage_pending`] runs: one at a time.
    staging: AtomicBool,
    /// Oura's export, loaded from beside the database on first use.
    oura: Mutex<Option<Arc<OuraData>>>,
    /// Moves whenever the kept export does: part of the fingerprint.
    oura_generation: AtomicU64,
}

/// Everything computed from one state of the database.
#[derive(Default)]
pub struct Analyzed {
    pub timeline: Arc<Timeline>,
    pub events: Arc<EventLog>,
    pub activity: Arc<Activity>,
    /// The ring's newest profile.
    pub profile: Option<Profile>,
    /// Daytime stress and recovery, and resilience.
    pub stress: Arc<Stress>,
}

impl Analysis {
    /// The nights in the database at `db`; empty when there is none yet.
    /// Blocking: call it off the async runtime.
    pub fn timeline(&self, db: &Path) -> Result<Arc<Timeline>, String> {
        Ok(self.analyzed(db)?.timeline.clone())
    }

    /// The event log of the database at `db`. Blocking, as [`Self::timeline`].
    pub fn events(&self, db: &Path) -> Result<Arc<EventLog>, String> {
        Ok(self.analyzed(db)?.events.clone())
    }

    /// The ring's newest profile. Blocking, as [`Self::timeline`].
    pub fn profile(&self, db: &Path) -> Result<Option<Profile>, String> {
        Ok(self.analyzed(db)?.profile)
    }

    /// Stress and resilience in the database at `db`. Blocking, as [`Self::timeline`].
    pub fn stress(&self, db: &Path) -> Result<Arc<Stress>, String> {
        Ok(self.analyzed(db)?.stress.clone())
    }

    /// Activity in the database at `db`. Blocking, as [`Self::timeline`].
    pub fn activity(&self, db: &Path) -> Result<Arc<Activity>, String> {
        Ok(self.analyzed(db)?.activity.clone())
    }

    fn analyzed(&self, db: &Path) -> Result<Arc<Analyzed>, String> {
        let oura = self.oura(db);
        if !db.exists() && oura.is_empty() {
            return Ok(Arc::default());
        }
        let print = match db.exists() {
            true => fingerprint(db).ok(),
            false => Some("none".to_string()),
        }
        .map(|p| {
            format!(
                "{p}#{}#{}",
                self.stages_generation.load(Ordering::SeqCst),
                self.oura_generation.load(Ordering::SeqCst)
            )
        });
        if let (Some(p), Some((last_print, a))) = (&print, &*self.last.lock().unwrap()) {
            if p == last_print {
                return Ok(a.clone());
            }
        }
        let rows = match db.exists() {
            true => Store::open_read_only(db)
                .and_then(|s| s.decoded_events())
                .map_err(|e| e.to_string())?,
            false => Vec::new(),
        };
        let cache = self.stage_cache(db);
        let mut timeline = Timeline::build_joined(&rows, &cache, &localtime::utc_offset_s, &oura);
        let activity = Activity::build(&rows);
        scores::apply(&mut timeline.nights, &activity, &localtime::utc_offset_s);
        let stress = stress_of(&rows, &timeline, &activity);
        let analyzed = Arc::new(Analyzed {
            stress: Arc::new(stress),
            timeline: Arc::new(timeline),
            events: Arc::new(EventLog::build(&rows, RECENT)),
            activity: Arc::new(activity),
            profile: Profile::latest(&rows),
        });
        // Only a database we could fingerprint is cached; anything else (an
        // older schema) is rebuilt every time rather than served stale.
        *self.last.lock().unwrap() = print.map(|p| (p, analyzed.clone()));
        Ok(analyzed)
    }

    /// Oura's export kept beside the database at `db` (see [`crate::oura`]).
    pub fn oura(&self, db: &Path) -> Arc<OuraData> {
        self.oura
            .lock()
            .unwrap()
            .get_or_insert_with(|| Arc::new(OuraData::load(db)))
            .clone()
    }

    /// The kept export was written or removed: read it again.
    pub fn oura_changed(&self) {
        *self.oura.lock().unwrap() = None;
        self.oura_generation.fetch_add(1, Ordering::SeqCst);
    }

    fn stage_cache(&self, db: &Path) -> StageCache {
        self.stages
            .lock()
            .unwrap()
            .get_or_insert_with(|| StageCache::load(db))
            .clone()
    }

    /// Estimates the stages of every pending night (newest first), each
    /// served as soon as it is done. Returns at once, with `Ok(0)`, when
    /// another call is already at it. Blocking, and slow (about a second a
    /// night): run it on its own thread.
    pub fn stage_pending(&self, db: &Path) -> Result<usize, String> {
        if self.staging.swap(true, Ordering::SeqCst) {
            return Ok(0);
        }
        let result = self.stage_pending_now(db);
        self.staging.store(false, Ordering::SeqCst);
        result
    }

    /// Whether [`Self::stage_pending`] is running.
    pub fn is_staging(&self) -> bool {
        self.staging.load(Ordering::SeqCst)
    }

    fn stage_pending_now(&self, db: &Path) -> Result<usize, String> {
        let timeline = self.timeline(db)?;
        if timeline.pending.is_empty() || !db.exists() {
            return Ok(0);
        }
        let rows = Store::open_read_only(db)
            .and_then(|s| s.decoded_events())
            .map_err(|e| e.to_string())?;
        let clock = ring_clock(&rows);
        let keep: Vec<&str> = timeline.stage_keys.iter().map(String::as_str).collect();
        let mut cache = self.stage_cache(db);
        let done = staging::stage_pending(
            db,
            &rows,
            &clock,
            &timeline.pending,
            &keep,
            &mut cache,
            &mut |c| {
                *self.stages.lock().unwrap() = Some(c.clone());
                self.stages_generation.fetch_add(1, Ordering::SeqCst);
            },
        )
        .map_err(|e| e.to_string())?;
        Ok(done)
    }
}

/// Stress from the ring's beats, outside the timeline's nights and activity's effort.
fn stress_of(rows: &[crate::nights::EventRow], timeline: &Timeline, activity: &Activity) -> Stress {
    // Asleep is asleep, at night or in a nap; recovery is the nights'.
    let asleep: Vec<(i64, i64)> = timeline
        .nights
        .iter()
        .chain(&timeline.naps)
        .map(|n| (n.summary.start_unix, n.summary.end_unix))
        .collect();
    let recovery: Vec<(i64, f64)> = timeline
        .nights
        .iter()
        .filter_map(|n| Some((n.summary.end_unix, stress::sleep_recovery(n)?)))
        .collect();
    stress::compute(
        &stress::readings(rows, &ring_clock(rows)),
        &stress::Context {
            asleep: &asleep,
            bins: &activity.ring.bins,
            bin_s: activity.bin_seconds,
            recovery: &recovery,
            utc_offset_s: &localtime::utc_offset_s,
        },
    )
}

/// What changes whenever the analysis could: oura-store's event and anchor
/// tables (rows only ever added, or re-decoded in place under a new decoder
/// version recorded in `store_meta`). Our own SQL against oura-store's
/// schema; `tests::fingerprint_follows_the_store` pins it.
fn fingerprint(db: &Path) -> rusqlite::Result<String> {
    let conn =
        rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.query_row(
        "SELECT (SELECT COUNT(*) || ':' || IFNULL(MAX(id), 0) || ':' || COUNT(decoded_json) FROM events)
             || '/' || (SELECT COUNT(*) || ':' || IFNULL(MAX(id), 0) FROM phone_anchors)
             || '/' || IFNULL((SELECT group_concat(key || '=' || value, ',') FROM store_meta), '')",
        [],
        |r| r.get(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_database_no_nights() {
        let dir = tempfile::tempdir().unwrap();
        let t = Analysis::default()
            .timeline(&dir.path().join("none.sqlite"))
            .unwrap();
        assert!(t.nights.is_empty());
    }

    /// Oura's export is served without a database, and as soon as it changes.
    #[test]
    fn ouras_nights_need_no_database_and_follow_the_kept_file() {
        use crate::oura::{Sleep, FILE};
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("o.sqlite");
        let a = Analysis::default();
        assert!(a.timeline(&db).unwrap().nights.is_empty());

        let mut kept = OuraData::default();
        let start = 1_764_630_000;
        kept.sleeps.insert(
            start,
            Sleep {
                start,
                end: start + 8 * 3600,
                ..Sleep::default()
            },
        );
        std::fs::write(dir.path().join(FILE), serde_json::to_vec(&kept).unwrap()).unwrap();
        assert!(a.timeline(&db).unwrap().nights.is_empty(), "not told yet");
        a.oura_changed();
        let t = a.timeline(&db).unwrap();
        assert_eq!(t.nights[0].summary.source, "oura");
        assert!(
            Arc::ptr_eq(&t, &a.timeline(&db).unwrap()),
            "kept until a change"
        );
        assert_eq!(a.stage_pending(&db).unwrap(), 0);

        // Beside a database, too.
        drop(Store::open(&db).unwrap());
        assert_eq!(a.timeline(&db).unwrap().nights.len(), 1);
        std::fs::remove_file(dir.path().join(FILE)).unwrap();
        a.oura_changed();
        assert!(a.timeline(&db).unwrap().nights.is_empty());
    }

    #[test]
    fn fingerprint_follows_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("o.sqlite");
        let store = Store::open(&db).unwrap();
        let a = Analysis::default();
        let first = a.timeline(&db).unwrap();
        let p1 = fingerprint(&db).unwrap();
        // Unchanged: the same result, not a rebuild.
        assert!(Arc::ptr_eq(&first, &a.timeline(&db).unwrap()));

        store
            .insert_phone_anchor("RNG", 1_000, 1_764_630_000)
            .unwrap();
        let p2 = fingerprint(&db).unwrap();
        assert_ne!(p1, p2, "an anchor moves it");
        assert!(!Arc::ptr_eq(&first, &a.timeline(&db).unwrap()));
    }
}
