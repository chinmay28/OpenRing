//! The nights, the event log and activity, computed from the database once per change.
//!
//! [`Timeline::build`] reads every event, which is cheap next to a sync but
//! not next to a page load; this keeps the last result and rebuilds only when
//! the database's [`fingerprint`] moves (a sync stored something, a decoder
//! upgrade re-decoded it, the phone added a clock anchor).

use std::path::Path;
use std::sync::{Arc, Mutex};

use oura_store::Store;

use crate::activity::Activity;
use crate::events::{EventLog, RECENT};
use crate::nights::Timeline;

#[derive(Default)]
pub struct Analysis {
    last: Mutex<Option<(String, Arc<Analyzed>)>>,
}

/// Everything computed from one state of the database.
#[derive(Default)]
pub struct Analyzed {
    pub timeline: Arc<Timeline>,
    pub events: Arc<EventLog>,
    pub activity: Arc<Activity>,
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

    /// Activity in the database at `db`. Blocking, as [`Self::timeline`].
    pub fn activity(&self, db: &Path) -> Result<Arc<Activity>, String> {
        Ok(self.analyzed(db)?.activity.clone())
    }

    fn analyzed(&self, db: &Path) -> Result<Arc<Analyzed>, String> {
        if !db.exists() {
            return Ok(Arc::default());
        }
        let print = fingerprint(db).ok();
        if let (Some(p), Some((last_print, a))) = (&print, &*self.last.lock().unwrap()) {
            if p == last_print {
                return Ok(a.clone());
            }
        }
        let rows = Store::open_read_only(db)
            .and_then(|s| s.decoded_events())
            .map_err(|e| e.to_string())?;
        let analyzed = Arc::new(Analyzed {
            timeline: Arc::new(Timeline::build(&rows)),
            events: Arc::new(EventLog::build(&rows, RECENT)),
            activity: Arc::new(Activity::build(&rows)),
        });
        // Only a database we could fingerprint is cached; anything else (an
        // older schema) is rebuilt every time rather than served stale.
        *self.last.lock().unwrap() = print.map(|p| (p, analyzed.clone()));
        Ok(analyzed)
    }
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
