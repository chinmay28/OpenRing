//! A copy of the database to take away: one self-contained SQLite file in
//! `<data>/exports/`, for the desktop tooling (`oura`, open_health) or a
//! backup. Only the newest export is kept; each new one replaces it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use oura_store::Store;
use serde::Serialize;

/// Where exports go, inside the data directory.
pub const DIR: &str = "exports";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Export {
    /// The file's name in [`DIR`]; [`is_name`] holds for it.
    pub name: String,
    pub bytes: u64,
}

/// `openring-YYYY-MM-DD.sqlite`, for the UTC day of `unix`.
pub fn name_for(unix: i64) -> String {
    let (y, m, d) = civil(unix.div_euclid(86_400));
    format!("openring-{y:04}-{m:02}-{d:02}.sqlite")
}

/// Whether `name` is one [`name_for`] makes: nothing else is ever served
/// from [`DIR`] (no paths, no other files).
pub fn is_name(name: &str) -> bool {
    let Some(date) = name
        .strip_prefix("openring-")
        .and_then(|r| r.strip_suffix(".sqlite"))
    else {
        return false;
    };
    let b = date.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            _ => c.is_ascii_digit(),
        })
}

/// Copy the database at `db` into `dir` (created if needed), removing any
/// earlier export. `None` when there is no database yet.
pub fn write(db: &Path, dir: &Path, unix: i64) -> io::Result<Option<Export>> {
    if !db.exists() {
        return Ok(None);
    }
    fs::create_dir_all(dir)?;
    let name = name_for(unix);
    let path = dir.join(&name);
    // Into a temporary name first, so a failed export never leaves a torn file
    // under a name that is served.
    let tmp = dir.join(".export.tmp");
    let _ = fs::remove_file(&tmp);
    Store::open_read_only(db)
        .and_then(|s| s.export_to(&tmp))
        .map_err(io::Error::other)?;
    for old in fs::read_dir(dir)? {
        let old = old?.file_name();
        if old.to_str().is_some_and(is_name) {
            fs::remove_file(dir.join(old))?;
        }
    }
    fs::rename(&tmp, &path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    }
    let bytes = fs::metadata(&path)?.len();
    Ok(Some(Export { name, bytes }))
}

/// The export called `name` in `dir`, if there is one.
pub fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    let path = dir.join(name);
    (is_name(name) && path.is_file()).then_some(path)
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian
/// (Howard Hinnant's `civil_from_days`).
pub(crate) fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_dated_and_nothing_else_passes() {
        assert_eq!(name_for(0), "openring-1970-01-01.sqlite");
        assert_eq!(name_for(1_766_016_000), "openring-2025-12-18.sqlite");
        assert_eq!(name_for(951_782_400), "openring-2000-02-29.sqlite");
        assert!(is_name("openring-2026-12-18.sqlite"));
        for bad in [
            "../openring-2026-12-18.sqlite",
            "openring-2026-12-18.sqlite/x",
            "openring.sqlite",
            "openring-2026-1-18.sqlite",
            "openring-2026-12-18.db",
            ".export.tmp",
            "",
        ] {
            assert!(!is_name(bad), "{bad}");
        }
    }

    #[test]
    fn an_export_is_the_database_and_replaces_the_last() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("openring.sqlite");
        let dir = tmp.path().join(DIR);
        assert_eq!(write(&db, &dir, 0).unwrap(), None, "no database yet");

        let store = Store::open(&db).unwrap();
        store
            .insert_phone_anchor("RNG", 1_000, 1_764_630_000)
            .unwrap();
        let first = write(&db, &dir, 0).unwrap().unwrap();
        assert_eq!(first.name, "openring-1970-01-01.sqlite");
        let second = write(&db, &dir, 86_400).unwrap().unwrap();
        assert_eq!(second.name, "openring-1970-01-02.sqlite");
        let mut names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(
            names,
            std::slice::from_ref(&second.name),
            "the earlier one is gone"
        );

        let path = find(&dir, &second.name).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), second.bytes);
        let copy = rusqlite::Connection::open(&path).unwrap();
        let anchors: i64 = copy
            .query_row("SELECT COUNT(*) FROM phone_anchors", [], |r| r.get(0))
            .unwrap();
        assert_eq!(anchors, 1);
        assert_eq!(find(&dir, &first.name), None);
        assert_eq!(find(&dir, "../openring.sqlite"), None);
    }
}
