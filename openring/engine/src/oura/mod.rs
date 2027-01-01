//! Oura's own numbers, from the account's data export, kept beside the
//! ring's records: for using Oura's app and Open Ring side by side.
//!
//! The export is a zip of CSV files, one per kind of data, whose columns are
//! Oura's API's fields. [`read`] takes that zip, or one of its CSV files, and
//! keeps what the nights use: each sleep period (`sleepmodel.csv`: bedtime,
//! durations, the 5-minute hypnogram, heart rate and HRV) and, by the day,
//! the sleep score, the readiness score and temperature deviation, and blood
//! oxygen. A file is known by its columns, never its name, and everything
//! else in the export is passed over.
//!
//! [`OuraData`] ([`FILE`]) is what is kept. [`OuraData::merge`] adds an
//! export: a sleep period replaces any kept one it overlaps (Oura may
//! analyse a night again), a day's numbers replace that day's. Exports
//! overlap, so the same one twice changes nothing, and nothing is removed.
//!
//! The ring's records stay the source. [`join`] adds to the timeline the
//! nights only Oura has, and gives Oura's numbers ([`Reference`]) to the
//! nights both have, to compare. Pure, but for [`read`].

mod csv;
mod join;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use join::{join, Reference};

pub const FILE: &str = "oura_export.json";

/// The most read of one file of the export, unpacked.
const MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;
/// A bedtime longer than this is not believed (as the ring's).
const MAX_SLEEP_S: i64 = 20 * 3600;

/// A series at a fixed interval, as Oura gives heart rate and HRV.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Samples {
    /// Unix seconds of the first.
    pub start: i64,
    pub interval_s: u32,
    /// `None` where Oura has no value.
    pub values: Vec<Option<f64>>,
}

/// One sleep period: a night, or a nap.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sleep {
    /// Oura's day for it (`YYYY-MM-DD`): the one it ended on.
    #[serde(default)]
    pub day: String,
    /// The bedtime, Unix seconds.
    pub start: i64,
    pub end: i64,
    #[serde(default)]
    pub total_sleep_s: Option<u32>,
    #[serde(default)]
    pub deep_s: Option<u32>,
    #[serde(default)]
    pub light_s: Option<u32>,
    #[serde(default)]
    pub rem_s: Option<u32>,
    #[serde(default)]
    pub awake_s: Option<u32>,
    /// Asleep of the time in bed, 0–1.
    #[serde(default)]
    pub efficiency: Option<f64>,
    #[serde(default)]
    pub hr_lowest: Option<f64>,
    #[serde(default)]
    pub hr_average: Option<f64>,
    #[serde(default)]
    pub hrv_average: Option<f64>,
    /// One digit per 5 minutes from the bedtime's start: 1 deep, 2 light,
    /// 3 REM, 4 awake (Oura's `sleep_phase_5_min`).
    #[serde(default)]
    pub phases: Option<String>,
    #[serde(default)]
    pub hr: Option<Samples>,
    #[serde(default)]
    pub hrv: Option<Samples>,
}

/// One day's numbers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Day {
    #[serde(default)]
    pub sleep_score: Option<u32>,
    #[serde(default)]
    pub readiness_score: Option<u32>,
    /// Against Oura's baseline, °C.
    #[serde(default)]
    pub temperature_deviation: Option<f64>,
    #[serde(default)]
    pub spo2_average: Option<f64>,
}

impl Day {
    fn is_empty(&self) -> bool {
        *self == Day::default()
    }

    /// `newer`'s numbers over these, where it has them.
    fn take(&mut self, newer: &Day) {
        self.sleep_score = newer.sleep_score.or(self.sleep_score);
        self.readiness_score = newer.readiness_score.or(self.readiness_score);
        self.temperature_deviation = newer.temperature_deviation.or(self.temperature_deviation);
        self.spo2_average = newer.spo2_average.or(self.spo2_average);
    }
}

/// Everything kept. Every field defaults, so a file from another build
/// reads back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OuraData {
    /// By the bedtime's start; none overlaps another.
    #[serde(default)]
    pub sleeps: BTreeMap<i64, Sleep>,
    /// By Oura's day, `YYYY-MM-DD`.
    #[serde(default)]
    pub days: BTreeMap<String, Day>,
}

/// What is kept, in short.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Status {
    /// Sleep periods, nights and naps.
    pub sleeps: usize,
    /// Days with a score or a reading.
    pub days: usize,
    /// The first and last day of either, `YYYY-MM-DD`.
    pub first: Option<String>,
    pub last: Option<String>,
}

/// What an export added.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    /// Sleep periods and days the export has that weren't kept yet.
    pub added_sleeps: usize,
    pub added_days: usize,
    /// What is kept now.
    #[serde(flatten)]
    pub status: Status,
}

impl OuraData {
    /// The kept data beside the database `db`; empty when absent or
    /// unreadable.
    pub fn load(db: &Path) -> OuraData {
        std::fs::read(db.with_file_name(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.sleeps.is_empty() && self.days.is_empty()
    }

    pub fn status(&self) -> Status {
        let days = || {
            self.sleeps
                .values()
                .map(|s| &s.day)
                .filter(|d| !d.is_empty())
                .chain(self.days.keys())
        };
        Status {
            sleeps: self.sleeps.len(),
            days: self.days.len(),
            first: days().min().cloned(),
            last: days().max().cloned(),
        }
    }

    /// Add an export (see the module's notes).
    pub fn merge(&mut self, export: &OuraData) -> Report {
        let (mut added_sleeps, mut added_days) = (0, 0);
        for (start, sleep) in &export.sleeps {
            let overlapping: Vec<i64> = self
                .sleeps
                .range(start - MAX_SLEEP_S..sleep.end)
                .filter(|(_, kept)| kept.end > *start)
                .map(|(k, _)| *k)
                .collect();
            if overlapping.is_empty() {
                added_sleeps += 1;
            }
            for k in overlapping {
                self.sleeps.remove(&k);
            }
            self.sleeps.insert(*start, sleep.clone());
        }
        for (date, day) in &export.days {
            match self.days.get_mut(date) {
                Some(kept) => kept.take(day),
                None => {
                    added_days += 1;
                    self.days.insert(date.clone(), day.clone());
                }
            }
        }
        Report {
            added_sleeps,
            added_days,
            status: self.status(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum OuraError {
    /// The upload holds nothing of Oura's that is used here.
    #[error("that file isn't an Oura data export ({0})")]
    NotAnExport(String),
    #[error("{0}")]
    Failed(String),
}

impl From<io::Error> for OuraError {
    fn from(e: io::Error) -> Self {
        OuraError::Failed(e.to_string())
    }
}

/// The export at `path`: Oura's zip, or one CSV file from it.
pub fn read(path: &Path) -> Result<OuraData, OuraError> {
    let mut file = File::open(path)?;
    let mut magic = [0u8; 4];
    let n = file.read(&mut magic)?;
    file.seek(SeekFrom::Start(0))?;
    let mut data = OuraData::default();
    if magic[..n] == *b"PK\x03\x04" {
        let mut zip = zip::ZipArchive::new(BufReader::new(file))
            .map_err(|_| OuraError::NotAnExport("the zip can't be read".into()))?;
        for i in 0..zip.len() {
            let Ok(entry) = zip.by_index(i) else { continue };
            if !entry.is_file() || !entry.name().to_ascii_lowercase().ends_with(".csv") {
                continue;
            }
            read_csv(BufReader::new(entry.take(MAX_FILE_BYTES)), &mut data)
                .map_err(|_| OuraError::NotAnExport("a file in the zip is damaged".into()))?;
        }
    } else {
        read_csv(BufReader::new(file.take(MAX_FILE_BYTES)), &mut data)?;
    }
    if data.is_empty() {
        return Err(OuraError::NotAnExport(
            "no sleep or daily scores were found in it".into(),
        ));
    }
    Ok(data)
}

/// Adds what one CSV file holds to `data`. A file of another kind, or one
/// that isn't delimited text, adds nothing.
fn read_csv(reader: impl BufRead, data: &mut OuraData) -> io::Result<()> {
    let Some(mut table) = csv::Table::open(reader)? else {
        return Ok(());
    };
    let has = |columns: &[&str]| columns.iter().all(|c| table.has(c));
    let sleeps = has(&["bedtime_start", "bedtime_end"]);
    let spo2 = has(&["day", "spo2_percentage"]);
    // The daily score files share their columns: readiness has the day's
    // temperature, sleep is told from the others by its contributors.
    let readiness = has(&["day", "score", "temperature_deviation"]);
    let scores = has(&["day", "score", "contributors"]);
    if !(sleeps || spo2 || readiness || scores) {
        return Ok(());
    }
    while let Some(row) = table.next_row()? {
        if sleeps {
            if let Some(sleep) = sleep_of(&row) {
                let older = data.sleeps.get(&sleep.start);
                // The same bedtime twice: the longer analysis is the night's.
                if older.is_none_or(|o| o.end <= sleep.end) {
                    data.sleeps.insert(sleep.start, sleep);
                }
            }
            continue;
        }
        let Some(date) = row.get("day").and_then(date) else {
            continue;
        };
        let mut day = Day::default();
        if spo2 {
            day.spo2_average = row
                .get("spo2_percentage")
                .and_then(json)
                .and_then(|v| v.get("average").and_then(Value::as_f64))
                .filter(|p| (50.0..=100.0).contains(p));
        } else if readiness {
            day.readiness_score = row.get("score").and_then(score);
            day.temperature_deviation = row.get("temperature_deviation").and_then(number);
        } else if row
            .get("contributors")
            .and_then(json)
            .is_some_and(|c| c.get("deep_sleep").is_some() || c.get("total_sleep").is_some())
        {
            day.sleep_score = row.get("score").and_then(score);
        }
        if !day.is_empty() {
            data.days.entry(date).or_default().take(&day);
        }
    }
    Ok(())
}

fn sleep_of(row: &csv::Row) -> Option<Sleep> {
    if row.get("type") == Some("deleted") {
        return None;
    }
    let start = row.get("bedtime_start").and_then(time)?;
    let end = row.get("bedtime_end").and_then(time)?;
    if end <= start || end - start > MAX_SLEEP_S {
        return None;
    }
    let seconds = |column: &str| {
        row.get(column)
            .and_then(number)
            .filter(|s| (0.0..=MAX_SLEEP_S as f64).contains(s))
            .map(|s| s.round() as u32)
    };
    let positive = |column: &str| row.get(column).and_then(number).filter(|v| *v > 0.0);
    Some(Sleep {
        day: row.get("day").and_then(date).unwrap_or_default(),
        start,
        end,
        total_sleep_s: seconds("total_sleep_duration"),
        deep_s: seconds("deep_sleep_duration"),
        light_s: seconds("light_sleep_duration"),
        rem_s: seconds("rem_sleep_duration"),
        awake_s: seconds("awake_time"),
        efficiency: row
            .get("efficiency")
            .and_then(number)
            .filter(|e| (0.0..=100.0).contains(e))
            .map(|e| e / 100.0),
        hr_lowest: positive("lowest_heart_rate"),
        hr_average: positive("average_heart_rate"),
        hrv_average: positive("average_hrv"),
        phases: row
            .get("sleep_phase_5_min")
            .filter(|p| p.bytes().all(|b| (b'1'..=b'4').contains(&b)))
            .map(str::to_string),
        hr: row.get("heart_rate").and_then(samples),
        hrv: row.get("hrv").and_then(samples),
    })
}

/// `{"interval": 300.0, "items": [null, 54.0, …], "timestamp": "…"}`.
fn samples(cell: &str) -> Option<Samples> {
    let v = json(cell)?;
    let interval = v.get("interval")?.as_f64()?;
    let values: Vec<Option<f64>> = v
        .get("items")?
        .as_array()?
        .iter()
        .map(|i| i.as_f64().filter(|x| *x > 0.0))
        .collect();
    if !(1.0..=3600.0).contains(&interval) || values.iter().all(Option::is_none) {
        return None;
    }
    Some(Samples {
        start: time(v.get("timestamp")?.as_str()?)?,
        interval_s: interval.round() as u32,
        values,
    })
}

fn number(cell: &str) -> Option<f64> {
    cell.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn score(cell: &str) -> Option<u32> {
    number(cell)
        .filter(|s| (1.0..=100.0).contains(s))
        .map(|s| s.round() as u32)
}

/// A cell holding an object: JSON, or the same written the Python way
/// (single quotes, `None`), which some exports have had.
fn json(cell: &str) -> Option<Value> {
    serde_json::from_str(cell).ok().or_else(|| {
        let python = cell
            .replace('\'', "\"")
            .replace("None", "null")
            .replace("True", "true")
            .replace("False", "false");
        serde_json::from_str(&python).ok()
    })
}

/// `YYYY-MM-DD`, as it is; the date of a longer timestamp.
fn date(cell: &str) -> Option<String> {
    let d = cell.get(..10)?;
    civil(d).map(|_| d.to_string())
}

/// (year, month, day) of `YYYY-MM-DD`.
fn civil(d: &str) -> Option<(i64, i64, i64)> {
    let b = d.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let (y, m, day) = (
        d[..4].parse().ok()?,
        d[5..7].parse().ok()?,
        d[8..].parse().ok()?,
    );
    ((1..=12).contains(&m) && (1..=31).contains(&day)).then_some((y, m, day))
}

/// Unix seconds of an ISO 8601 time with its offset
/// (`2026-03-01T23:15:30.000+02:00`, `…Z`, `…+0200`); without one, UTC.
fn time(cell: &str) -> Option<i64> {
    let (y, m, d) = civil(cell.get(..10)?)?;
    let rest = cell.get(10..)?.strip_prefix(['T', ' '])?;
    let split = rest.find(['Z', '+', '-']).unwrap_or(rest.len());
    let (clock, zone) = rest.split_at(split);
    let mut parts = clock.split(':');
    let h: i64 = parts.next()?.parse().ok()?;
    let min: i64 = parts.next()?.parse().ok()?;
    let s: f64 = parts.next().map_or(Some(0.0), |s| s.parse().ok())?;
    if !(0..24).contains(&h) || !(0..60).contains(&min) || !(0.0..61.0).contains(&s) {
        return None;
    }
    let offset = match zone {
        "" | "Z" => 0,
        _ => {
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            let digits: String = zone[1..].chars().filter(|c| *c != ':').collect();
            if digits.len() != 4 && digits.len() != 2 {
                return None;
            }
            let zh: i64 = digits[..2].parse().ok()?;
            let zm: i64 = digits
                .get(2..)
                .filter(|m| !m.is_empty())
                .map_or(Some(0), |m| m.parse().ok())?;
            sign * (zh * 3600 + zm * 60)
        }
    };
    // Days from 1970-01-01 (Howard Hinnant's days_from_civil).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(days * 86_400 + h * 3600 + min * 60 + s as i64 - offset)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// 2026-03-02T00:00:00+02:00.
    pub const NIGHT: i64 = 1_772_402_400;

    pub const SLEEP_HEADER: &str = "id;average_breath;average_heart_rate;average_hrv;awake_time;bedtime_end;bedtime_start;day;deep_sleep_duration;efficiency;heart_rate;hrv;latency;light_sleep_duration;lowest_heart_rate;period;rem_sleep_duration;sleep_phase_5_min;time_in_bed;total_sleep_duration;type";

    /// A `sleepmodel.csv` row: eight hours from `start` (local, +02:00).
    pub fn sleep_row(day: &str, start: &str, end: &str) -> String {
        let phases = format!("4{}{}{}4", "2".repeat(46), "1".repeat(24), "3".repeat(24));
        format!(
            "s-{day};14.5;52.5;61;600;{end};{start};{day};7200;98;\
             \"{{\"\"interval\"\": 300.0, \"\"items\"\": [null, 55.0, 50.0, 48.0], \"\"timestamp\"\": \"\"{start}\"\"}}\";\
             \"{{\"\"interval\"\": 300.0, \"\"items\"\": [null, 60.0, 62.0], \"\"timestamp\"\": \"\"{start}\"\"}}\";\
             300;13800;47;0;7200;{phases};28800;28200;long_sleep"
        )
    }

    pub fn sleeps_csv() -> String {
        format!(
            "{SLEEP_HEADER}\n{}\n{}\n",
            sleep_row(
                "2026-03-02",
                "2026-03-02T00:00:00.000+02:00",
                "2026-03-02T08:00:00.000+02:00"
            ),
            sleep_row(
                "2026-03-03",
                "2026-03-02T23:30:00+02:00",
                "2026-03-03T07:30:00+02:00"
            ),
        )
    }

    pub const DAILY_SLEEP: &str = "id;contributors;day;score;timestamp\n\
        a;\"{\"\"deep_sleep\"\": 90, \"\"efficiency\"\": 95, \"\"total_sleep\"\": 80}\";2026-03-02;84;2026-03-02T00:00:00+00:00\n\
        b;\"{\"\"deep_sleep\"\": 70}\";2026-03-03;77;2026-03-03T00:00:00+00:00\n";
    pub const DAILY_READINESS: &str =
        "id;contributors;day;score;temperature_deviation;temperature_trend_deviation;timestamp\n\
        a;\"{\"\"hrv_balance\"\": 80}\";2026-03-02;88;-0.12;0.03;2026-03-02T00:00:00+00:00\n";
    pub const DAILY_SPO2: &str = "id;breathing_disturbance_index;day;spo2_percentage\n\
        a;4;2026-03-02;\"{\"\"average\"\": 97.25}\"\n";
    const DAILY_ACTIVITY: &str = "id;contributors;day;score;steps\n\
        a;\"{\"\"stay_active\"\": 80}\";2026-03-02;91;8000\n";

    /// Oura's zip: its CSV files in a folder, and something that isn't one.
    pub fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (name, text) in files {
            zip.start_file(format!("App Data/{name}"), options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    pub fn export_zip() -> Vec<u8> {
        zip_of(&[
            ("sleepmodel.csv", &sleeps_csv()),
            ("dailysleep.csv", DAILY_SLEEP),
            ("dailyreadiness.csv", DAILY_READINESS),
            ("dailyspo2.csv", DAILY_SPO2),
            ("dailyactivity.csv", DAILY_ACTIVITY),
            (
                "heartrate.csv",
                "bpm;source;timestamp\n60;awake;2026-03-02T10:00:00+00:00\n",
            ),
            ("readme.txt", "bedtime_start;bedtime_end\n"),
        ])
    }

    fn read_bytes(bytes: &[u8]) -> Result<OuraData, OuraError> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("upload");
        std::fs::write(&path, bytes).unwrap();
        read(&path)
    }

    #[test]
    fn times_are_read_with_their_offsets() {
        assert_eq!(time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(time("2026-03-02T00:00:00+02:00"), Some(NIGHT));
        assert_eq!(time("2026-03-02T00:00:00.000+02:00"), Some(NIGHT));
        assert_eq!(time("2026-03-01T22:00:00"), Some(NIGHT));
        assert_eq!(time("2026-03-01 17:00:00-0500"), Some(NIGHT));
        assert_eq!(time("2026-03-02T03:30+05:30"), Some(NIGHT));
        assert_eq!(time("2024-02-29T12:00:00Z"), Some(1_709_208_000));
        for bad in [
            "",
            "2026-03-02",
            "yesterday",
            "2026-13-02T00:00:00Z",
            "2026-03-02T25:00:00Z",
        ] {
            assert_eq!(time(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_zip_is_read_whatever_its_files_are_called() {
        let data = read_bytes(&export_zip()).unwrap();
        assert_eq!(
            data.sleeps.keys().copied().collect::<Vec<_>>(),
            [NIGHT, NIGHT + 23 * 3600 + 1800]
        );
        let s = &data.sleeps[&NIGHT];
        assert_eq!(
            (
                s.day.as_str(),
                s.end,
                s.total_sleep_s,
                s.deep_s,
                s.light_s,
                s.rem_s,
                s.awake_s
            ),
            (
                "2026-03-02",
                NIGHT + 8 * 3600,
                Some(28_200),
                Some(7200),
                Some(13_800),
                Some(7200),
                Some(600)
            )
        );
        assert_eq!(
            (s.efficiency, s.hr_lowest, s.hr_average, s.hrv_average),
            (Some(0.98), Some(47.0), Some(52.5), Some(61.0))
        );
        assert_eq!(s.phases.as_ref().unwrap().len(), 96);
        assert_eq!(
            s.hr,
            Some(Samples {
                start: NIGHT,
                interval_s: 300,
                values: vec![None, Some(55.0), Some(50.0), Some(48.0)]
            })
        );
        assert_eq!(
            data.days["2026-03-02"],
            Day {
                sleep_score: Some(84),
                readiness_score: Some(88),
                temperature_deviation: Some(-0.12),
                spo2_average: Some(97.25),
            },
            "the activity score is not the sleep score"
        );
        assert_eq!(data.days["2026-03-03"].sleep_score, Some(77));
    }

    #[test]
    fn one_csv_file_is_an_export_too_with_commas_or_python_cells() {
        let data = read_bytes(sleeps_csv().as_bytes()).unwrap();
        assert_eq!(data.sleeps.len(), 2);
        let commas =
            "day,score,contributors\n2026-03-02,84,\"{'deep_sleep': 90, 'timing': None}\"\n";
        let data = read_bytes(commas.as_bytes()).unwrap();
        assert_eq!(data.days["2026-03-02"].sleep_score, Some(84));
    }

    #[test]
    fn rows_that_make_no_sense_are_passed_over() {
        let text = format!(
            "{SLEEP_HEADER}\n{}\n{}\n{}\nnot;a;row\n",
            // Ends before it starts; a day long; deleted.
            sleep_row(
                "2026-03-02",
                "2026-03-02T08:00:00+02:00",
                "2026-03-02T00:00:00+02:00"
            ),
            sleep_row(
                "2026-03-03",
                "2026-03-02T00:00:00+02:00",
                "2026-03-03T00:00:00+02:00"
            ),
            sleep_row(
                "2026-03-04",
                "2026-03-04T00:00:00+02:00",
                "2026-03-04T08:00:00+02:00"
            )
            .replace("long_sleep", "deleted"),
        );
        assert!(matches!(
            read_bytes(text.as_bytes()),
            Err(OuraError::NotAnExport(_))
        ));
    }

    #[test]
    fn anything_else_is_refused() {
        let other = zip_of(&[
            ("notes.csv", "a;b\n1;2\n"),
            ("dailyactivity.csv", DAILY_ACTIVITY),
        ]);
        let mut cut = export_zip();
        cut.truncate(40);
        for bytes in [
            &b""[..],
            b"just some words",
            b"SQLite format 3\0",
            &other,
            &cut,
        ] {
            assert!(matches!(read_bytes(bytes), Err(OuraError::NotAnExport(_))));
        }
    }

    #[test]
    fn a_later_export_adds_what_is_new_and_the_same_one_changes_nothing() {
        let first = read_bytes(&export_zip()).unwrap();
        let mut kept = OuraData::default();
        let report = kept.merge(&first);
        assert_eq!(
            report,
            Report {
                added_sleeps: 2,
                added_days: 2,
                status: Status {
                    sleeps: 2,
                    days: 2,
                    first: Some("2026-03-02".into()),
                    last: Some("2026-03-03".into()),
                },
            }
        );
        let once = kept.clone();
        let report = kept.merge(&first);
        assert_eq!((report.added_sleeps, report.added_days), (0, 0));
        assert_eq!(kept, once);

        // A month on: the second night analysed again (it starts a little
        // later), one more night, a readiness score for a day that had none.
        let later = format!(
            "{SLEEP_HEADER}\n{}\n{}\n",
            sleep_row(
                "2026-03-03",
                "2026-03-02T23:40:00+02:00",
                "2026-03-03T07:30:00+02:00"
            ),
            sleep_row(
                "2026-03-04",
                "2026-03-04T00:10:00+02:00",
                "2026-03-04T08:10:00+02:00"
            ),
        );
        let readiness = DAILY_READINESS.replace("2026-03-02;88", "2026-03-03;71");
        let later = read_bytes(&zip_of(&[("a.csv", &later), ("b.csv", &readiness)])).unwrap();
        let report = kept.merge(&later);
        assert_eq!((report.added_sleeps, report.added_days), (1, 0));
        assert_eq!(
            kept.sleeps.keys().copied().collect::<Vec<_>>(),
            [NIGHT, NIGHT + 23 * 3600 + 2400, NIGHT + 48 * 3600 + 600],
            "the night analysed again is there once"
        );
        let day = &kept.days["2026-03-03"];
        assert_eq!((day.sleep_score, day.readiness_score), (Some(77), Some(71)));
        assert_eq!(kept.days["2026-03-02"], once.days["2026-03-02"]);
    }

    #[test]
    fn what_is_kept_reads_back_and_an_older_or_odd_file_does_too() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("openring.sqlite");
        assert!(OuraData::load(&db).is_empty());
        let mut kept = OuraData::default();
        kept.merge(&read_bytes(&export_zip()).unwrap());
        std::fs::write(dir.path().join(FILE), serde_json::to_vec(&kept).unwrap()).unwrap();
        assert_eq!(OuraData::load(&db), kept);
        // Fields this build doesn't know, and ones it does left out.
        let sparse = r#"{"sleeps": {"100": {"start": 100, "end": 200, "later": 1}}, "days": {"2026-03-02": {}}, "more": []}"#;
        std::fs::write(dir.path().join(FILE), sparse).unwrap();
        let read = OuraData::load(&db);
        assert_eq!(read.sleeps[&100].end, 200);
        assert_eq!(read.status().sleeps, 1);
        std::fs::write(dir.path().join(FILE), "not json").unwrap();
        assert!(OuraData::load(&db).is_empty());
    }
}
