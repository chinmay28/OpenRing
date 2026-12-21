//! An export, brought back: the records of a database copy ([`crate::export`],
//! or upstream's `oura` database) added to this one. For a phone that was
//! reset or replaced, and for moving to a new one.
//!
//! [`merge`] only adds. What the database already holds stays, the ring's
//! setup and key are not the database's and are not touched, and a second
//! run of the same file changes nothing.
//!
//! The export's history comes back as it was captured: an event both hold
//! takes the export's capture time, so the ring's clock ([`crate::clock`])
//! reads the same order an install that was never reset would have. What
//! this install knows of a ring (its `device` row, its sync cursor) is kept;
//! a ring it has never synced gets the export's `device` row and no cursor,
//! so its next sync asks the ring for everything it still holds (duplicates
//! are ignored) rather than trusting a cursor from before a possible reset.
//!
//! The statements are ours against oura-store's schema; `tests` pins them
//! against stores oura-store itself wrote, an older schema included.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use oura_store::Store;
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use serde::Serialize;

/// Where an upload waits, inside the data directory. Nothing here outlives
/// its import: [`sweep`] clears what a stopped engine left.
pub const DIR: &str = "imports";

/// The largest upload taken: far beyond years of a ring's records.
pub const MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// Event ids in one statement: bounds what SQLite keeps to undo it.
const BATCH_IDS: i64 = 20_000;

/// What an import did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    /// Events the database gained.
    pub added: usize,
    /// Events it holds now.
    pub events: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// The upload is not a database this engine can read.
    #[error("that file isn't an Open Ring database export ({0})")]
    NotAnExport(String),
    #[error("{0}")]
    Failed(String),
}

impl From<rusqlite::Error> for ImportError {
    fn from(e: rusqlite::Error) -> Self {
        ImportError::Failed(e.to_string())
    }
}

/// A new path in `dir` (created if needed) for an upload.
pub fn upload_path(dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let mut id = [0u8; 8];
    getrandom::fill(&mut id).map_err(io::Error::other)?;
    Ok(dir.join(format!("upload-{}.sqlite", hex::encode(id))))
}

/// Remove every upload in `dir`: none is of use after its request.
pub fn sweep(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
}

/// Remove an upload and what SQLite kept beside it.
pub fn discard(upload: &Path) {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut name = upload.as_os_str().to_owned();
        name.push(suffix);
        let _ = fs::remove_file(PathBuf::from(name));
    }
}

/// The tables and columns an export must have: oura-store's, since its first
/// schema. Anything newer is added by opening it.
const EVENT_COLUMNS: [&str; 7] = [
    "serial",
    "tag",
    "name",
    "ring_timestamp",
    "body",
    "decoded_json",
    "captured_unix",
];

/// Whether `upload` is a sound SQLite file with oura-store's tables.
fn check(upload: &Path) -> Result<(), ImportError> {
    let not = |why: &str| ImportError::NotAnExport(why.to_string());
    let conn = Connection::open_with_flags(upload, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| not("it can't be opened"))?;
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .and_then(|mut s| {
            s.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()
        })
        .map_err(|_| not("not a SQLite database"))?;
    for table in ["events", "device", "sync_state"] {
        if !tables.iter().any(|t| t == table) {
            return Err(not("it has no ring records"));
        }
    }
    let columns: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('events')")
        .and_then(|mut s| {
            s.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()
        })
        .map_err(|_| not("its records can't be read"))?;
    if !EVENT_COLUMNS
        .iter()
        .all(|c| columns.iter().any(|have| have == c))
    {
        return Err(not("its records are in another format"));
    }
    let sound: String = conn
        .query_row("PRAGMA quick_check(1)", [], |r| r.get(0))
        .map_err(|_| not("the file is damaged"))?;
    if sound != "ok" {
        return Err(not("the file is damaged"));
    }
    Ok(())
}

/// Add the records of the export at `upload` to the database at `db`
/// (created if there is none yet). `upload` is brought to this build's
/// schema in place: it is a copy made for this, and is the caller's to
/// [`discard`]. All or nothing: a failure leaves `db` as it was.
pub fn merge(upload: &Path, db: &Path) -> Result<Report, ImportError> {
    check(upload)?;
    // One set of statements for every export a shipped build wrote: opening
    // the copy migrates it (schema, phone anchors, this build's decoders).
    drop(Store::open(upload).map_err(|e| ImportError::NotAnExport(e.to_string()))?);
    drop(Store::open(db).map_err(|e| ImportError::Failed(e.to_string()))?);

    let mut conn = Connection::open(db)?;
    conn.busy_timeout(Duration::from_secs(30))?;
    // Android gives a child process no directory for SQLite's temporary
    // files; the batches below keep what it holds in memory small.
    conn.execute_batch("PRAGMA temp_store = MEMORY;")?;
    let path = upload
        .to_str()
        .ok_or_else(|| ImportError::Failed("the upload's path isn't UTF-8".into()))?;
    conn.execute("ATTACH DATABASE ?1 AS imp", [path])?;
    let result = merge_attached(&mut conn);
    let _ = conn.execute_batch("DETACH DATABASE imp;");
    result
}

fn merge_attached(conn: &mut Connection) -> Result<Report, ImportError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let count = |sql: &str| tx.query_row(sql, [], |r| r.get::<_, i64>(0));
    let before = count("SELECT COUNT(*) FROM main.events")?;

    // The same event is the same (serial, tag, ring time, body): oura-store's
    // own uniqueness.
    const SAME: &str = "i.serial = c.serial AND i.tag = c.tag
         AND i.ring_timestamp = c.ring_timestamp AND i.body = c.body";
    let missing = count(&format!(
        "SELECT COUNT(*) FROM imp.events i
         WHERE NOT EXISTS (SELECT 1 FROM main.events c WHERE {SAME})"
    ))?;
    if missing > 0 {
        // The export's rows replace ours where both have one, then all of
        // them go in, in their own order: capture order is (captured_unix,
        // id), and the export's captures are the original ones.
        let ours = count("SELECT IFNULL(MAX(id), 0) FROM main.events")?;
        let mut from = 0;
        while from < ours {
            tx.execute(
                &format!(
                    "DELETE FROM main.events AS c WHERE c.id > ?1 AND c.id <= ?2
                     AND EXISTS (SELECT 1 FROM imp.events i WHERE {SAME})"
                ),
                [from, from + BATCH_IDS],
            )?;
            from += BATCH_IDS;
        }
        let theirs = count("SELECT IFNULL(MAX(id), 0) FROM imp.events")?;
        let mut from = 0;
        while from < theirs {
            tx.execute(
                "INSERT OR IGNORE INTO main.events
                   (serial, tag, name, ring_timestamp, body, decoded_json, captured_unix)
                 SELECT serial, tag, name, ring_timestamp, body, decoded_json, captured_unix
                 FROM imp.events WHERE id > ?1 AND id <= ?2 ORDER BY id",
                [from, from + BATCH_IDS],
            )?;
            from += BATCH_IDS;
        }
    }

    // The phone's clock anchors: without them the export's nights have no date.
    tx.execute(
        "INSERT OR IGNORE INTO main.phone_anchors (serial, ring_timestamp, unix_time, captured_unix)
         SELECT serial, ring_timestamp, unix_time, captured_unix FROM imp.phone_anchors ORDER BY id",
        [],
    )?;
    // A ring this install has never seen. Its cursor stays behind (see the
    // module's notes).
    tx.execute(
        "INSERT OR IGNORE INTO main.device
           (serial, hardware_id, firmware, api_version, mac, updated_unix, product_code)
         SELECT serial, hardware_id, firmware, api_version, mac, updated_unix, product_code
         FROM imp.device",
        [],
    )?;
    // Battery and other readings have no identity of their own: a reading is
    // new when no row says the same at the same second.
    tx.execute(
        "INSERT INTO main.readings (serial, kind, value, unit, captured_unix)
         SELECT serial, kind, value, unit, captured_unix FROM imp.readings
         EXCEPT
         SELECT serial, kind, value, unit, captured_unix FROM main.readings",
        [],
    )?;

    let after = count("SELECT COUNT(*) FROM main.events")?;
    tx.commit()?;
    Ok(Report {
        added: (after - before).max(0) as usize,
        events: after as usize,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use oura_protocol::events::RingEvent;

    const RING: &str = "RING-1";

    fn event(timestamp: u32, body: &[u8]) -> RingEvent {
        RingEvent {
            tag: 0x61,
            name: "debug_event",
            timestamp,
            decoded: None,
            body: body.to_vec(),
        }
    }

    /// A store with `events` synced in one go, as a sync leaves it.
    fn store(path: &Path, events: &[RingEvent], cursor: u32) -> Store {
        let store = Store::open(path).unwrap();
        store.upsert_device(RING, Some("hw"), None).unwrap();
        store.commit_batch(RING, events, cursor).unwrap();
        store
            .insert_phone_anchor(RING, cursor.saturating_sub(1), 1_764_630_000 + cursor)
            .unwrap();
        store
            .insert_reading(RING, "battery_percent", 80.0, "%")
            .unwrap();
        store
    }

    /// `path`'s export, as [`crate::export::write`] makes it.
    fn export(path: &Path, to: &Path) {
        Store::open_read_only(path).unwrap().export_to(to).unwrap();
    }

    /// (ring time, capture time) of every event, in capture order.
    fn events(db: &Path) -> Vec<(i64, i64)> {
        let conn = Connection::open(db).unwrap();
        let mut stmt = conn
            .prepare("SELECT ring_timestamp, captured_unix FROM events ORDER BY captured_unix, id")
            .unwrap();
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        rows
    }

    fn count(db: &Path, table: &str) -> i64 {
        Connection::open(db)
            .unwrap()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    /// Move every capture in `db` back by `seconds`: an export from earlier.
    fn age(db: &Path, seconds: i64) {
        let conn = Connection::open(db).unwrap();
        for table in ["events", "phone_anchors", "readings"] {
            conn.execute(
                &format!("UPDATE {table} SET captured_unix = captured_unix - ?1"),
                [seconds],
            )
            .unwrap();
        }
    }

    #[test]
    fn an_export_restores_into_a_new_install() {
        let tmp = tempfile::tempdir().unwrap();
        let (old, upload, db) = (
            tmp.path().join("old.sqlite"),
            tmp.path().join("upload.sqlite"),
            tmp.path().join("openring.sqlite"),
        );
        drop(store(
            &old,
            &[event(100, b"a"), event(200, b"b"), event(300, b"c")],
            301,
        ));
        export(&old, &upload);

        let report = merge(&upload, &db).unwrap();
        assert_eq!(
            report,
            Report {
                added: 3,
                events: 3
            }
        );
        assert_eq!(events(&db), events(&old), "as they were captured");
        assert_eq!(count(&db, "phone_anchors"), 1);
        assert_eq!(count(&db, "readings"), 1);
        // The ring is known, and its next sync starts from the beginning.
        let restored = Store::open(&db).unwrap();
        assert_eq!(restored.device_info().unwrap().unwrap().0, RING);
        assert_eq!(restored.cursor(RING).unwrap(), 0);
        assert_eq!(restored.integrity_check().unwrap(), "ok");
    }

    #[test]
    fn what_a_reinstall_synced_since_is_kept_after_the_exports_history() {
        let tmp = tempfile::tempdir().unwrap();
        let (old, upload, db) = (
            tmp.path().join("old.sqlite"),
            tmp.path().join("upload.sqlite"),
            tmp.path().join("openring.sqlite"),
        );
        // The old install: three events, exported a day ago.
        drop(store(
            &old,
            &[event(100, b"a"), event(200, b"b"), event(300, b"c")],
            301,
        ));
        age(&old, 86_400);
        export(&old, &upload);
        // The new one synced from the start: the ring still held the last
        // two, and has recorded one more.
        drop(store(
            &db,
            &[event(200, b"b"), event(300, b"c"), event(400, b"d")],
            401,
        ));

        let report = merge(&upload, &db).unwrap();
        assert_eq!(
            report,
            Report {
                added: 1,
                events: 4
            }
        );
        let merged = events(&db);
        assert_eq!(
            merged.iter().map(|e| e.0).collect::<Vec<_>>(),
            [100, 200, 300, 400],
            "in the ring's order: no step back for the clock to take as a reboot"
        );
        let exported = events(&old);
        assert_eq!(merged[..3], exported[..], "the export's captures");
        assert!(merged[3].1 > merged[2].1, "then what came since");
        assert_eq!(count(&db, "phone_anchors"), 2);
        assert_eq!(count(&db, "readings"), 2);
        // This install's cursor is the one it reached itself.
        assert_eq!(Store::open(&db).unwrap().cursor(RING).unwrap(), 401);
    }

    #[test]
    fn the_same_export_twice_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let (old, upload, db) = (
            tmp.path().join("old.sqlite"),
            tmp.path().join("upload.sqlite"),
            tmp.path().join("openring.sqlite"),
        );
        drop(store(&old, &[event(100, b"a"), event(200, b"b")], 201));
        age(&old, 86_400);
        drop(store(&db, &[event(300, b"c")], 301));

        export(&old, &upload);
        merge(&upload, &db).unwrap();
        let first = (
            events(&db),
            count(&db, "phone_anchors"),
            count(&db, "readings"),
        );
        discard(&upload);
        export(&old, &upload);
        let report = merge(&upload, &db).unwrap();
        assert_eq!(
            report,
            Report {
                added: 0,
                events: 3
            }
        );
        assert_eq!(
            (
                events(&db),
                count(&db, "phone_anchors"),
                count(&db, "readings")
            ),
            first
        );
    }

    #[test]
    fn an_export_from_an_older_schema_is_brought_up_first() {
        let tmp = tempfile::tempdir().unwrap();
        let (upload, db) = (
            tmp.path().join("upload.sqlite"),
            tmp.path().join("openring.sqlite"),
        );
        // The first schema: no phone anchors table (they were `time_sync`
        // events from the phone), no product code, no decoder version.
        let conn = Connection::open(&upload).unwrap();
        conn.execute_batch(
            "CREATE TABLE device (serial TEXT PRIMARY KEY, hardware_id TEXT, firmware TEXT,
                 api_version TEXT, mac TEXT, updated_unix INTEGER NOT NULL);
             CREATE TABLE sync_state (serial TEXT PRIMARY KEY, next_cursor INTEGER NOT NULL,
                 last_sync_unix INTEGER NOT NULL);
             CREATE TABLE events (id INTEGER PRIMARY KEY AUTOINCREMENT, serial TEXT NOT NULL,
                 tag INTEGER NOT NULL, name TEXT NOT NULL, ring_timestamp INTEGER NOT NULL,
                 body BLOB NOT NULL, decoded_json TEXT, captured_unix INTEGER NOT NULL,
                 UNIQUE(serial, tag, ring_timestamp, body));
             CREATE TABLE readings (id INTEGER PRIMARY KEY AUTOINCREMENT, serial TEXT NOT NULL,
                 kind TEXT NOT NULL, value REAL NOT NULL, unit TEXT, captured_unix INTEGER NOT NULL);
             INSERT INTO device VALUES ('RING-1', 'hw', 'fw', 'api', 'mac', 1764630000);
             INSERT INTO sync_state VALUES ('RING-1', 301, 1764630000);
             INSERT INTO events (serial, tag, name, ring_timestamp, body, captured_unix)
                 VALUES ('RING-1', 97, 'debug_event', 100, X'61', 1764630000);
             INSERT INTO events (serial, tag, name, ring_timestamp, body, captured_unix)
                 VALUES ('RING-1', 66, 'time_sync', 300, X'B0EB2E6970686F6E65', 1764630000);",
        )
        .unwrap();
        drop(conn);

        let report = merge(&upload, &db).unwrap();
        assert_eq!(
            report,
            Report {
                added: 1,
                events: 1
            }
        );
        assert_eq!(count(&db, "phone_anchors"), 1, "the phone's anchor, moved");
        assert_eq!(
            Store::open(&db).unwrap().device_info().unwrap().unwrap().0,
            RING
        );
    }

    #[test]
    fn anything_else_is_refused_and_the_database_is_untouched() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("openring.sqlite");
        drop(store(&db, &[event(100, b"a")], 101));
        let before = events(&db);

        let text = tmp.path().join("notes.txt");
        fs::write(&text, "not a database at all, just some words in a file").unwrap();
        let other = tmp.path().join("other.sqlite");
        Connection::open(&other)
            .unwrap()
            .execute_batch("CREATE TABLE notes (id INTEGER PRIMARY KEY, text TEXT);")
            .unwrap();
        let empty = tmp.path().join("empty.sqlite");
        fs::write(&empty, "").unwrap();
        for upload in [&text, &other, &empty, &tmp.path().join("missing.sqlite")] {
            assert!(
                matches!(merge(upload, &db), Err(ImportError::NotAnExport(_))),
                "{}",
                upload.display()
            );
        }
        assert_eq!(events(&db), before);
    }

    #[test]
    fn uploads_have_their_own_names_and_are_swept() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(DIR);
        let (a, b) = (upload_path(&dir).unwrap(), upload_path(&dir).unwrap());
        assert_ne!(a, b);
        fs::write(&a, "x").unwrap();
        fs::write(format!("{}-wal", a.display()), "x").unwrap();
        discard(&a);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::write(&b, "x").unwrap();
        sweep(&dir);
        assert!(!dir.exists());
    }
}
