//! Sleep stages estimated from the ring's raw signals, for the nights the
//! ring sent no hypnogram of its own.
//!
//! Upstream's stager (`oura_analysis::ported::sleepstaging`) does the work:
//! [`events::collect`] gathers a bedtime's beats (`0x60`), motion (`0x72`) and
//! skin temperature (`0x75`), and [`pipeline::stage_night_default`] runs the
//! bundled classifier (MIT, trained by upstream on simulated nights; it agrees
//! with the official app's stages on about 93% of epochs for one person, not
//! a polysomnography result). What it says is an estimate, served as one.
//!
//! A night takes about a second to stage, too slow for a page load, so:
//!
//! - [`night_key`] names a night's inputs (its bedtime, a digest of the events
//!   the stager reads, the profile and the model): same key, same stages;
//! - [`StageCache`] keeps the result per key in `sleep_stages.json`, failures
//!   included, so a night is staged once, not on every rebuild;
//! - [`stage_pending`] stages the nights the timeline lists as pending, newest
//!   first, saving after each one: a stopped engine resumes where it was.
//!
//! The cache is derived data: deleting it only costs the time to rebuild it.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use oura_analysis::ported::sleepstaging::{bundled, events, pipeline};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::clock::Clock;
use crate::nights::EventRow;

/// The cache's file, beside the database.
pub const FILE: &str = "sleep_stages.json";
/// Bump to re-stage every night (a change in how inputs are gathered or laid out).
const VERSION: u32 = 1;

const TAG_TIME_SYNC: u8 = 0x42;
const TAG_USER: u8 = 0x5c;
const TAG_IBI: u8 = 0x60;
const TAG_SLEEP_ACM: u8 = 0x72;
const TAG_SLEEP_TEMP: u8 = 0x75;
const TAG_BEDTIME: u8 = 0x76;
/// The stager reads this far (ring deciseconds) around a bedtime.
const MARGIN_DS: i64 = 6000;
/// A night the classifier calls more than this awake is not believed.
const MAX_AWAKE: f64 = 0.9;

/// One bedtime to stage: the ring's window and where the timeline put it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub key: String,
    pub start_ds: i64,
    pub end_ds: i64,
    /// When the bedtime event was captured (Unix s).
    pub captured: i64,
    /// The night's start and end as the timeline dated them (Unix s).
    pub start_unix: i64,
    pub end_unix: i64,
}

/// The stager's inputs for a whole store: rows sorted by ring time, so a
/// night's events are a range, and the profile.
pub struct Inputs<'a> {
    rows: &'a [EventRow],
    /// Indices of the stager's events (`0x60`, `0x72`, `0x75`), by ring time.
    by_ds: Vec<usize>,
    pub scalars: [f32; 3],
}

impl<'a> Inputs<'a> {
    pub fn new(rows: &'a [EventRow]) -> Inputs<'a> {
        let mut by_ds: Vec<usize> = (0..rows.len())
            .filter(|&i| matches!(rows[i].1, TAG_IBI | TAG_SLEEP_ACM | TAG_SLEEP_TEMP))
            .collect();
        by_ds.sort_by_key(|&i| rows[i].0);
        Inputs {
            rows,
            by_ds,
            scalars: scalars(rows),
        }
    }

    /// The stager's events around a bedtime, by ring time.
    fn around(&self, start_ds: i64, end_ds: i64) -> &[usize] {
        let lo = self
            .by_ds
            .partition_point(|&i| self.rows[i].0 < start_ds - MARGIN_DS);
        let hi = self
            .by_ds
            .partition_point(|&i| self.rows[i].0 <= end_ds + MARGIN_DS);
        &self.by_ds[lo..hi]
    }

    /// The key of a bedtime's stages: changes when anything the stager reads
    /// for it does (a late batch of beats, a re-decode, a new profile, a new
    /// model). `None` when the night has none of the signals at all.
    pub fn night_key(&self, start_ds: i64, end_ds: i64) -> Option<String> {
        let around = self.around(start_ds, end_ds);
        if around.is_empty() {
            return None;
        }
        let mut h = Fnv::default();
        h.u64(VERSION as u64);
        h.u64(model_digest());
        for s in self.scalars {
            h.u64(s.to_bits() as u64);
        }
        for &i in around {
            let (ds, tag, json, captured) = &self.rows[i];
            h.u64(*ds as u64);
            h.u64(*tag as u64);
            h.u64(*captured as u64);
            h.bytes(json.as_bytes());
        }
        Some(format!("{start_ds}:{end_ds}:{:016x}", h.0))
    }

    /// Stages one night: codes per 30 s from `w.start_unix` (0 deep, 1 light,
    /// 2 REM, 3 awake), or `None` when the stager can't (too few signals,
    /// a night it calls a false nap).
    pub fn estimate(&self, clock: &Clock, w: &Window) -> Option<Vec<u8>> {
        // The stager's clock reads every ring time sync and this bedtime, in
        // capture order; the night's own events come with them.
        let mut picked: Vec<usize> = self.around(w.start_ds, w.end_ds).to_vec();
        picked.extend((0..self.rows.len()).filter(|&i| {
            let (_, tag, json, _) = &self.rows[i];
            *tag == TAG_TIME_SYNC
                || (*tag == TAG_BEDTIME
                    && serde_json::from_str::<Value>(json).is_ok_and(|v| {
                        v["bedtime_start_ds"].as_i64() == Some(w.start_ds)
                            && v["bedtime_end_ds"].as_i64() == Some(w.end_ds)
                    }))
        }));
        picked.sort_unstable();
        picked.dedup();
        let rows: Vec<EventRow> = picked.into_iter().map(|i| self.rows[i].clone()).collect();
        let fallback = |ds: i64, captured: i64| clock.date(ds, captured).unwrap_or(f64::NAN);
        let got = events::collect(
            &rows,
            &fallback,
            w.start_ds,
            w.end_ds,
            w.captured,
            self.scalars,
        )
        .ok()?;
        let beats_ts: Vec<i64> = got.beats.iter().map(|b| b.0).collect();
        let beats: Vec<[f32; 3]> = got.beats.iter().map(|b| [b.1, b.2, b.3]).collect();
        let acm_ts: Vec<i64> = got.acm.iter().map(|a| a.0).collect();
        let acm: Vec<[f32; 6]> = got.acm.iter().map(|a| a.1).collect();
        let temp_ts: Vec<i64> = got.temp.iter().map(|t| t.0).collect();
        let temp: Vec<f32> = got.temp.iter().map(|t| t.1).collect();
        let out = pipeline::stage_night_default(
            &pipeline::Inputs {
                acm_values: &acm,
                acm_timestamps: &acm_ts,
                ibi_values: &beats,
                ibi_timestamps: &beats_ts,
                temp_values: &temp,
                temp_timestamps: &temp_ts,
                scalars: got.scalars,
                bedtime: [got.start_ms, got.end_ms],
            },
            true,
            true,
        )
        .ok()?;
        let labels: Vec<f32> = (0..out.stages.rows).map(|i| out.stages.at(i, 0)).collect();
        lay(&out.timestamps_ms, &labels, w.start_unix, w.end_unix)
    }
}

/// The stager's epochs laid on the night: one code per 30 s from `start`
/// (Unix s) to `end`. The stager's labels are 1 deep, 2 light, 3 REM, 4 wake
/// (0 where it cleared a false nap); epochs it didn't stage (a long wake it
/// trimmed at either end) are awake. `None` when it found no sleep.
pub fn lay(timestamps_ms: &[i64], labels: &[f32], start: i64, end: i64) -> Option<Vec<u8>> {
    let epochs = ((end - start).max(0) as usize).div_ceil(30);
    let mut codes = vec![3u8; epochs];
    for (&t, &label) in timestamps_ms.iter().zip(labels) {
        let at = (t as f64 / 1000.0 - start as f64) / 30.0;
        let at = at.round();
        if at < 0.0 || at >= epochs as f64 {
            continue;
        }
        codes[at as usize] = match label as i32 {
            1 => 0,
            2 => 1,
            3 => 2,
            _ => 3,
        };
    }
    let awake = codes.iter().filter(|&&c| c == 3).count();
    (epochs > 0 && (awake as f64) < MAX_AWAKE * epochs as f64).then_some(codes)
}

/// `[age, BMI, sex]` from the newest profile the ring holds (`0x5c`), as the
/// stager takes them; unknowns as its sentinels (-1).
pub fn scalars(rows: &[EventRow]) -> [f32; 3] {
    let profile = rows
        .iter()
        .rev()
        .filter(|r| r.1 == TAG_USER)
        .find_map(|r| serde_json::from_str::<Value>(&r.2).ok());
    let Some(p) = profile else {
        return [-1.0, -1.0, -1.0];
    };
    let num = |k: &str| p.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    let sex = match p.get("sex_code").and_then(Value::as_i64) {
        Some(0) => 'M',
        Some(1) => 'F',
        _ => '?',
    };
    let age = num("age_years");
    let mut s = events::profile_scalars(age, num("height_cm") / 100.0, num("weight_kg"), sex);
    if age <= 0.0 {
        s[0] = -1.0;
    }
    s
}

/// A digest of the bundled model, so a new one from upstream re-stages.
fn model_digest() -> u64 {
    static DIGEST: OnceLock<u64> = OnceLock::new();
    *DIGEST.get_or_init(|| {
        let mut h = Fnv::default();
        h.bytes(bundled::bundled_classifier_bytes());
        h.0
    })
}

/// FNV-1a, 64 bits: stable across builds, unlike `DefaultHasher`.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.0 ^= x as u64;
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }
}

/// Estimated stages by night key. Codes are kept as a string of digits
/// (`"1110022…"`), a quarter of a JSON array's size; `None` is a night the
/// stager could not stage, kept so it isn't tried again.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StageCache {
    #[serde(default)]
    pub nights: BTreeMap<String, Option<String>>,
}

impl StageCache {
    /// The cache beside the database `db`; empty when absent or unreadable
    /// (it is rebuilt, not trusted).
    pub fn load(db: &Path) -> StageCache {
        std::fs::read(path(db))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, db: &Path) -> io::Result<()> {
        let to = path(db);
        let tmp = to.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(self).map_err(io::Error::other)?)?;
        std::fs::rename(tmp, to)
    }

    /// What is known of `key`: `None` not staged yet, `Some(None)` the stager
    /// couldn't, `Some(Some(codes))` its stages.
    pub fn get(&self, key: &str) -> Option<Option<Vec<u8>>> {
        self.nights
            .get(key)
            .map(|v| v.as_ref().map(|s| s.bytes().map(|b| b - b'0').collect()))
    }

    pub fn put(&mut self, key: String, codes: Option<&[u8]>) {
        let text = codes.map(|c| c.iter().map(|&d| (b'0' + d) as char).collect());
        self.nights.insert(key, text);
    }

    /// Forget every night not in `keep` (re-decoded or re-detected since).
    pub fn retain(&mut self, keep: &[&str]) {
        self.nights.retain(|k, _| keep.contains(&k.as_str()));
    }
}

fn path(db: &Path) -> PathBuf {
    db.with_file_name(FILE)
}

/// Stages `pending` (newest first) into `cache`, saving it after each
/// night and handing it to `published`, after first dropping the entries of
/// nights that no longer exist (`keep` is every key the timeline uses).
/// Returns how many nights it staged.
pub fn stage_pending(
    db: &Path,
    rows: &[EventRow],
    clock: &Clock,
    pending: &[Window],
    keep: &[&str],
    cache: &mut StageCache,
    published: &mut dyn FnMut(&StageCache),
) -> io::Result<usize> {
    let inputs = Inputs::new(rows);
    let before = cache.nights.len();
    cache.retain(keep);
    if cache.nights.len() != before {
        cache.save(db)?;
    }
    let mut order: Vec<&Window> = pending.iter().collect();
    order.sort_by_key(|w| std::cmp::Reverse(w.start_unix));
    for w in &order {
        let codes = inputs.estimate(clock, w);
        cache.put(w.key.clone(), codes.as_deref());
        cache.save(db)?;
        published(cache);
    }
    Ok(order.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn labels_are_laid_from_the_nights_start() {
        let start = 1_764_630_000;
        // Three epochs staged from the second one: deep, REM, then a cleared one.
        let ts = [
            (start + 30) * 1000,
            (start + 60) * 1000 + 400,
            (start + 90) * 1000,
        ];
        let codes = lay(&ts, &[1.0, 3.0, 0.0], start, start + 150).unwrap();
        assert_eq!(codes, [3, 0, 2, 3, 3]);
        // Outside the night: ignored.
        let codes = lay(&[(start - 60) * 1000], &[2.0], start, start + 60);
        assert_eq!(codes, None, "nothing staged inside: all awake");
        let codes = lay(&[start * 1000], &[2.0], start, start + 60).unwrap();
        assert_eq!(codes, [1, 3]);
    }

    #[test]
    fn a_night_awake_throughout_is_none() {
        let start = 0;
        let ts: Vec<i64> = (0..100).map(|i| i * 30_000).collect();
        assert_eq!(lay(&ts, &[4.0; 100], start, 3000), None);
        assert_eq!(lay(&[], &[], 10, 10), None);
    }

    #[test]
    fn the_profile_becomes_the_stagers_scalars() {
        let row = |v: Value, captured| (0, TAG_USER, v.to_string(), captured);
        assert_eq!(scalars(&[]), [-1.0, -1.0, -1.0]);
        let rows = vec![
            row(
                json!({"age_years": 40, "weight_kg": 75, "sex_code": 2, "height_cm": 176}),
                1,
            ),
            row(
                json!({"age_years": 30, "weight_kg": 80, "sex_code": 0, "height_cm": 200}),
                2,
            ),
        ];
        assert_eq!(scalars(&rows), [30.0, 20.0, 2.0], "the newest profile");
        let rows = vec![row(
            json!({"age_years": 0, "weight_kg": 0, "sex_code": 1, "height_cm": 0}),
            1,
        )];
        assert_eq!(scalars(&rows), [-1.0, -1.0, 1.0]);
    }

    fn rows_for(json_ibi: &str) -> Vec<EventRow> {
        vec![
            (500, TAG_TIME_SYNC, r#"{"unix_time":1764630000}"#.into(), 10),
            (1000, TAG_IBI, json_ibi.into(), 20),
            (
                1000,
                TAG_SLEEP_ACM,
                r#"{"acm_mad":[1,2,3,4,5,6]}"#.into(),
                20,
            ),
            (99_000, TAG_IBI, r#"{"ibi_ms":[1]}"#.into(), 20),
        ]
    }

    #[test]
    fn the_key_follows_the_nights_inputs() {
        let a = rows_for(r#"{"ibi_ms":[900],"amplitude":[100]}"#);
        let b = rows_for(r#"{"ibi_ms":[901],"amplitude":[100]}"#);
        let ka = Inputs::new(&a).night_key(1000, 2000).unwrap();
        assert!(ka.starts_with("1000:2000:"));
        assert_eq!(
            Some(ka.clone()),
            Inputs::new(&a).night_key(1000, 2000),
            "stable"
        );
        assert_ne!(
            Some(ka.clone()),
            Inputs::new(&b).night_key(1000, 2000),
            "a changed beat"
        );
        // An event far outside the window doesn't move it.
        let mut c = a.clone();
        c[3].2 = r#"{"ibi_ms":[2]}"#.into();
        assert_eq!(Some(ka), Inputs::new(&c).night_key(1000, 2000));
        assert_eq!(
            Inputs::new(&a).night_key(200_000, 300_000),
            None,
            "no signals"
        );
    }

    #[test]
    fn the_cache_round_trips_and_forgets_lost_nights() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("openring.sqlite");
        assert_eq!(
            StageCache::load(&db),
            StageCache::default(),
            "absent: empty"
        );
        let mut c = StageCache::default();
        c.put("a".into(), Some(&[0, 1, 2, 3]));
        c.put("b".into(), None);
        c.save(&db).unwrap();
        let back = StageCache::load(&db);
        assert_eq!(back.get("a"), Some(Some(vec![0, 1, 2, 3])));
        assert_eq!(back.get("b"), Some(None));
        assert_eq!(back.get("c"), None);
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(text.contains(r#""a":"0123""#), "{text}");
        let mut back = back;
        back.retain(&["b"]);
        assert_eq!(back.nights.len(), 1);
        std::fs::write(dir.path().join(FILE), "not json").unwrap();
        assert_eq!(
            StageCache::load(&db),
            StageCache::default(),
            "unreadable: rebuilt"
        );
    }
}
