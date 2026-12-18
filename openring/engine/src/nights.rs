//! Nights: the ring's bedtime periods put on the calendar, with what it
//! measured during each.
//!
//! Pure: [`Timeline::build`] takes the decoded event stream (oura-store's
//! `decoded_events`: ring timestamp, tag, decoded JSON, capture time, in
//! capture order) and returns every night it can date. Nothing here guesses:
//!
//! - a night is a `bedtime_period` (`0x76`), the window the ring's own sleep
//!   analysis detected; one the [`Clock`] can't date is counted, not shown;
//! - stages are the ring's own hypnogram (`sleep_phase_data` `0x5a`, or the
//!   older `0x4b`/`0x4e`) when it sent one for that night, laid from the
//!   start of the bedtime. Otherwise `stages` is `None`: staging from raw
//!   signals waits for upstream (its stager needs inputs no client builds yet);
//! - heart rate from the IBI stream (`0x60`), or the 5-minute `hrv_event`
//!   (`0x5d`) where there are no beats; HRV (RMSSD) from `0x5d`; skin
//!   temperature from `sleep_temp_event` (`0x75`), else `temp_event` (`0x46`);
//!   SpO2 from `spo2_event` (`0x6f`).
//!
//! Each metric's personal baseline is the mean of up to [`BASELINE_NIGHTS`]
//! earlier nights (causal, as upstream's `build_daily.py` does), and comes
//! with how many nights it rests on: under that, it is still maturing.

use std::collections::BTreeMap;

use oura_analysis::ported::sleep;
use serde::Serialize;
use serde_json::Value;

use crate::clock::{Clock, ClockRow};

/// Nights in a personal baseline (as upstream's `TRAIL`).
pub const BASELINE_NIGHTS: usize = 14;
/// Samples within this many seconds of a bedtime still count for it.
const EDGE_S: f64 = 600.0;
/// Heart rate and SpO2 are summarised in buckets of this many seconds.
const BUCKET_S: i64 = 300;
/// Longer bedtimes are not believed.
const MAX_NIGHT_S: i64 = 20 * 3600;

const TAG_TIME_SYNC: u8 = 0x42;
const TAG_RTC: u8 = 0x85;
const TAG_TEMP: u8 = 0x46;
const TAG_PHASE_INFO: u8 = 0x4b;
const TAG_PHASE_DETAILS: u8 = 0x4e;
const TAG_PHASE_DATA: u8 = 0x5a;
const TAG_HRV: u8 = 0x5d;
const TAG_IBI: u8 = 0x60;
const TAG_SPO2: u8 = 0x6f;
const TAG_SLEEP_TEMP: u8 = 0x75;
const TAG_BEDTIME: u8 = 0x76;

/// One decoded event as oura-store returns it.
pub type EventRow = (i64, u8, String, i64);

/// A point of a series: Unix seconds, value.
pub type Point = (i64, f64);

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Series {
    pub points: Vec<Point>,
}

impl Series {
    fn values(&self) -> impl Iterator<Item = f64> + '_ {
        self.points.iter().map(|p| p.1)
    }
    pub fn mean(&self) -> Option<f64> {
        mean(self.values())
    }
    pub fn min(&self) -> Option<f64> {
        self.values().reduce(f64::min)
    }
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }
}

/// The ring's hypnogram for a night: one code per 30 s from the start of the
/// bedtime (0 deep, 1 light, 2 REM, 3 awake), and its summary.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Stages {
    pub source: &'static str,
    pub epoch_s: u32,
    pub codes: Vec<u8>,
    pub total_sleep_s: u32,
    pub deep_s: u32,
    pub light_s: u32,
    pub rem_s: u32,
    pub awake_s: u32,
    pub onset_latency_s: u32,
    pub wake_count: u32,
    pub efficiency: f64,
}

/// A personal reference for one metric.
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Baseline {
    pub mean: f64,
    /// How many earlier nights it rests on (mature at [`BASELINE_NIGHTS`]).
    pub nights: usize,
}

/// One night's numbers, without its series (what lists and trends need).
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Summary {
    /// The bedtime's start, Unix seconds: the night's id.
    pub id: i64,
    pub start_unix: i64,
    pub end_unix: i64,
    pub time_in_bed_s: i64,
    pub total_sleep_s: Option<u32>,
    pub efficiency: Option<f64>,
    pub hr_lowest: Option<f64>,
    pub hr_average: Option<f64>,
    pub hrv_average: Option<f64>,
    pub temperature: Option<f64>,
    /// Against the temperature baseline, in °C.
    pub temperature_deviation: Option<f64>,
    pub spo2_average: Option<f64>,
    pub baselines: Baselines,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Baselines {
    pub hr_lowest: Option<Baseline>,
    pub hrv_average: Option<Baseline>,
    pub temperature: Option<Baseline>,
    pub total_sleep_s: Option<Baseline>,
}

/// A night with everything measured in it.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Night {
    #[serde(flatten)]
    pub summary: Summary,
    pub stages: Option<Stages>,
    /// Under their own key: flattened, they would collide with the summary's
    /// numbers of the same name.
    pub series: NightSeries,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct NightSeries {
    /// Heart rate, median of each 5 minutes.
    pub hr: Series,
    /// RMSSD, ms, every 5 minutes.
    pub hrv: Series,
    /// Skin temperature, °C.
    pub temperature: Series,
    /// SpO2, %, mean of each 5 minutes.
    pub spo2: Series,
}

/// What the store holds that can be shown: which metrics have any data.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Available {
    /// `ring` when some night has the ring's hypnogram, else `pending`.
    pub stages: &'static str,
    pub hr: bool,
    pub hrv: bool,
    pub temperature: bool,
    pub spo2: bool,
}

impl Default for Available {
    fn default() -> Available {
        Available {
            stages: "pending",
            hr: false,
            hrv: false,
            temperature: false,
            spo2: false,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Timeline {
    /// Oldest first.
    pub nights: Vec<Night>,
    /// Bedtimes the clock could not place on the calendar.
    pub undated_nights: usize,
    pub available: Available,
}

/// An event the nights need, parsed and dated.
struct Dated {
    ds: i64,
    tag: u8,
    unix: f64,
    value: Value,
}

/// The ring's clock over `rows` (in capture order, as oura-store returns them).
pub fn ring_clock(rows: &[EventRow]) -> Clock {
    Clock::build(rows.iter().map(|(ds, tag, json, captured)| ClockRow {
        ds: *ds,
        tag: *tag,
        unix: if *tag == TAG_TIME_SYNC || *tag == TAG_RTC {
            serde_json::from_str::<Value>(json)
                .ok()
                .and_then(|v| v.get("unix_time")?.as_i64())
        } else {
            None
        },
        captured: *captured,
    }))
}

impl Timeline {
    pub fn build(rows: &[EventRow]) -> Timeline {
        let clock = ring_clock(rows);

        let wanted = [
            TAG_TEMP,
            TAG_PHASE_INFO,
            TAG_PHASE_DETAILS,
            TAG_PHASE_DATA,
            TAG_HRV,
            TAG_IBI,
            TAG_SPO2,
            TAG_SLEEP_TEMP,
        ];
        let mut events = Vec::new();
        // Bedtimes, deduplicated: the ring may send the same one more than once.
        let mut bedtimes: BTreeMap<(i64, i64), i64> = BTreeMap::new();
        for (ds, tag, json, captured) in rows {
            if *tag == TAG_BEDTIME {
                if let Ok(v) = serde_json::from_str::<Value>(json) {
                    let start = v.get("bedtime_start_ds").and_then(Value::as_i64);
                    let end = v.get("bedtime_end_ds").and_then(Value::as_i64);
                    if let (Some(s), Some(e)) = (start, end) {
                        bedtimes.entry((s, e)).or_insert(*captured);
                    }
                }
                continue;
            }
            if !wanted.contains(tag) {
                continue;
            }
            let Ok(unix) = clock.date(*ds, *captured) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<Value>(json) else {
                continue;
            };
            events.push(Dated {
                ds: *ds,
                tag: *tag,
                unix,
                value,
            });
        }
        events.sort_by(|a, b| a.unix.total_cmp(&b.unix));

        let mut timeline = Timeline::default();
        let mut windows: Vec<(i64, i64, i64, i64)> = Vec::new(); // start/end unix, start/end ds
        for (&(start_ds, end_ds), &captured) in &bedtimes {
            let dated = (clock.date(start_ds, captured), clock.date(end_ds, captured));
            let (Ok(s), Ok(e)) = dated else {
                timeline.undated_nights += 1;
                continue;
            };
            let (s, e) = (s.round() as i64, e.round() as i64);
            if e <= s || e - s > MAX_NIGHT_S {
                continue;
            }
            windows.push((s, e, start_ds, end_ds));
        }
        windows.sort();
        // Overlapping windows are one night re-detected: keep the longest.
        let mut merged: Vec<(i64, i64, i64, i64)> = Vec::new();
        for w in windows {
            match merged.last_mut() {
                Some(last) if w.0 < last.1 => {
                    if w.1 - w.0 > last.1 - last.0 {
                        *last = w;
                    }
                }
                _ => merged.push(w),
            }
        }

        for (start, end, start_ds, end_ds) in merged {
            timeline
                .nights
                .push(night(&events, start, end, start_ds, end_ds));
        }
        apply_baselines(&mut timeline.nights);
        timeline.available = Available {
            stages: if timeline.nights.iter().any(|n| n.stages.is_some()) {
                "ring"
            } else {
                "pending"
            },
            hr: timeline.nights.iter().any(|n| !n.series.hr.is_empty()),
            hrv: timeline.nights.iter().any(|n| !n.series.hrv.is_empty()),
            temperature: timeline
                .nights
                .iter()
                .any(|n| !n.series.temperature.is_empty()),
            spo2: timeline.nights.iter().any(|n| !n.series.spo2.is_empty()),
        };
        timeline
    }

    pub fn night(&self, id: i64) -> Option<&Night> {
        self.nights.iter().find(|n| n.summary.id == id)
    }
}

fn night(events: &[Dated], start: i64, end: i64, start_ds: i64, end_ds: i64) -> Night {
    let lo = start as f64 - EDGE_S;
    let hi = end as f64 + EDGE_S;
    let in_window = |e: &&Dated| e.unix >= lo && e.unix <= hi;

    let mut beats: Vec<Point> = Vec::new();
    let mut hrv_hr: Vec<Point> = Vec::new();
    let mut hrv = Series::default();
    let mut sleep_temp = Series::default();
    let mut temp = Series::default();
    let mut spo2: Vec<Point> = Vec::new();
    for e in events.iter().filter(in_window) {
        let t = e.unix.round() as i64;
        match e.tag {
            TAG_IBI => {
                let bpm: Vec<f64> = numbers(&e.value, "hr_bpm")
                    .filter(|b| (25.0..=150.0).contains(b))
                    .collect();
                if let Some(m) = mean(bpm.iter().copied()) {
                    beats.push((t, m));
                }
            }
            TAG_HRV => {
                let step = e
                    .value
                    .get("interval_min")
                    .and_then(Value::as_i64)
                    .unwrap_or(5)
                    * 60;
                for (i, hr) in numbers(&e.value, "hr_bpm").enumerate() {
                    if (25.0..=150.0).contains(&hr) {
                        hrv_hr.push((t + i as i64 * step, hr));
                    }
                }
                for (i, r) in numbers(&e.value, "rmssd_ms").enumerate() {
                    if r > 0.0 {
                        hrv.points.push((t + i as i64 * step, r));
                    }
                }
            }
            TAG_SLEEP_TEMP | TAG_TEMP => {
                let c: Vec<f64> = numbers(&e.value, "temps_c")
                    .filter(|c| (30.0..=40.0).contains(c))
                    .collect();
                if let Some(m) = mean(c.iter().copied()) {
                    let series = if e.tag == TAG_SLEEP_TEMP {
                        &mut sleep_temp
                    } else {
                        &mut temp
                    };
                    series.points.push((t, round2(m)));
                }
            }
            TAG_SPO2 => {
                let p: Vec<f64> = numbers(&e.value, "spo2_percent")
                    .filter(|p| (70.0..=100.0).contains(p))
                    .collect();
                if let Some(m) = mean(p.iter().copied()) {
                    spo2.push((t, m));
                }
            }
            _ => {}
        }
    }
    let hr = bucket(if beats.is_empty() { &hrv_hr } else { &beats }, median);
    let temperature = if sleep_temp.is_empty() {
        temp
    } else {
        sleep_temp
    };
    let spo2 = bucket(&spo2, |v| mean(v.iter().copied()).unwrap_or(0.0));
    let stages = stages(events, start, end, start_ds, end_ds);

    Night {
        summary: Summary {
            id: start,
            start_unix: start,
            end_unix: end,
            time_in_bed_s: end - start,
            total_sleep_s: stages.as_ref().map(|s| s.total_sleep_s),
            efficiency: stages.as_ref().map(|s| s.efficiency),
            hr_lowest: hr.min(),
            hr_average: hr.mean().map(round1),
            hrv_average: hrv.mean().map(round1),
            temperature: temperature.mean().map(round2),
            temperature_deviation: None,
            spo2_average: spo2.mean().map(round1),
            baselines: Baselines::default(),
        },
        stages,
        series: NightSeries {
            hr,
            hrv,
            temperature,
            spo2,
        },
    }
}

/// The ring's hypnogram pages for this bedtime, in order, laid from its start.
fn stages(events: &[Dated], start: i64, end: i64, start_ds: i64, end_ds: i64) -> Option<Stages> {
    // The ring writes the pages when its analysis finishes, after the bedtime
    // ends: look from the start to a few hours past the end, by ring time.
    let mut pages: Vec<(i64, i64, Vec<u8>)> = events
        .iter()
        .filter(|e| matches!(e.tag, TAG_PHASE_DATA | TAG_PHASE_INFO | TAG_PHASE_DETAILS))
        .filter(|e| e.ds >= start_ds && e.ds <= end_ds + 4 * 36_000)
        .map(|e| {
            let header = e.value.get("header").and_then(Value::as_i64).unwrap_or(0);
            let codes = e
                .value
                .get("phases")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|p| phase_code(p.as_str()?)).collect())
                .unwrap_or_default();
            (e.ds, header, codes)
        })
        .collect();
    if pages.is_empty() {
        return None;
    }
    pages.sort_by_key(|p| (p.0, p.1));
    let epochs = ((end - start) as usize).div_ceil(sleep::EPOCH_SECONDS as usize);
    let mut codes: Vec<u8> = pages.into_iter().flat_map(|p| p.2).collect();
    codes.truncate(epochs);
    // A hypnogram covering less than half the night is not this night's.
    if codes.len() * 2 < epochs {
        return None;
    }
    let s = sleep::summarize(&codes, Some((end - start) as u32));
    Some(Stages {
        source: "ring",
        epoch_s: sleep::EPOCH_SECONDS,
        codes,
        total_sleep_s: s.total_sleep_s,
        deep_s: s.deep_s,
        light_s: s.light_s,
        rem_s: s.rem_s,
        awake_s: s.awake_s,
        onset_latency_s: s.onset_latency_s,
        wake_count: s.wake_count,
        efficiency: (s.efficiency * 1000.0).round() / 1000.0,
    })
}

/// oura-protocol's phase names, in `SleepPhase_OSSAv1` order.
fn phase_code(name: &str) -> Option<u8> {
    match name {
        "deep" => Some(0),
        "light" => Some(1),
        "rem" => Some(2),
        "awake" => Some(3),
        _ => None,
    }
}

/// Each night's baselines: the mean of up to [`BASELINE_NIGHTS`] earlier
/// nights that have the metric.
fn apply_baselines(nights: &mut [Night]) {
    type Get = fn(&Summary) -> Option<f64>;
    type Set = fn(&mut Baselines, Option<Baseline>);
    let metrics: [(Get, Set); 4] = [
        (|s| s.hr_lowest, |b, v| b.hr_lowest = v),
        (|s| s.hrv_average, |b, v| b.hrv_average = v),
        (|s| s.temperature, |b, v| b.temperature = v),
        (
            |s| s.total_sleep_s.map(f64::from),
            |b, v| b.total_sleep_s = v,
        ),
    ];
    for (get, set) in metrics {
        let mut history: Vec<f64> = Vec::new();
        for n in nights.iter_mut() {
            let recent = &history[history.len().saturating_sub(BASELINE_NIGHTS)..];
            let baseline = mean(recent.iter().copied()).map(|m| Baseline {
                mean: round2(m),
                nights: recent.len(),
            });
            set(&mut n.summary.baselines, baseline);
            if let Some(v) = get(&n.summary) {
                history.push(v);
            }
        }
    }
    for n in nights {
        let s = &mut n.summary;
        s.temperature_deviation = match (s.temperature, s.baselines.temperature) {
            (Some(t), Some(b)) => Some(round2(t - b.mean)),
            _ => None,
        };
    }
}

/// Points summarised per [`BUCKET_S`], each at its bucket's start.
fn bucket(points: &[Point], f: impl Fn(&mut [f64]) -> f64) -> Series {
    let mut buckets: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
    for &(t, v) in points {
        buckets
            .entry(t - t.rem_euclid(BUCKET_S))
            .or_default()
            .push(v);
    }
    Series {
        points: buckets
            .into_iter()
            .map(|(t, mut v)| (t, round1(f(&mut v))))
            .collect(),
    }
}

pub(crate) fn numbers<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = f64> + 'a {
    v.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_f64)
}

pub(crate) fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, n) = values.fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
    (n > 0).then(|| sum / n as f64)
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A Unix time on 1 Dec 2025, 23:00 UTC, and the ring time it maps to.
    const T0: i64 = 1_764_630_000;
    const DS0: i64 = 1_000_000;
    /// When the phone captured an event at `s`: a sync the morning after.
    fn captured(s: i64) -> i64 {
        T0 + s + 12 * 3600
    }

    /// Ring deciseconds `s` seconds after `DS0`.
    fn ds(s: i64) -> i64 {
        DS0 + s * 10
    }

    fn ev(s: i64, tag: u8, v: Value) -> EventRow {
        (ds(s), tag, v.to_string(), captured(s))
    }

    /// As oura-store returns them: in capture order.
    fn build(mut rows: Vec<EventRow>) -> Timeline {
        rows.sort_by_key(|r| (r.3, r.0));
        Timeline::build(&rows)
    }

    fn anchor() -> EventRow {
        (
            DS0,
            TAG_TIME_SYNC,
            json!({ "unix_time": T0 }).to_string(),
            captured(0),
        )
    }

    fn bedtime(from: i64, to: i64) -> EventRow {
        ev(
            to + 60,
            TAG_BEDTIME,
            json!({ "bedtime_start_ds": ds(from), "bedtime_end_ds": ds(to) }),
        )
    }

    /// An 8-hour night with beats, HRV, temperature and SpO2, and the ring's
    /// hypnogram: 2 h each of light, deep, REM, light (960 epochs).
    fn night_rows(offset: i64, hr: f64, rmssd: f64, temp: f64) -> Vec<EventRow> {
        let mut rows = vec![bedtime(offset, offset + 8 * 3600)];
        for k in 0..96 {
            let t = offset + k * 300;
            let bpm = if k == 40 { hr - 5.0 } else { hr };
            rows.push(ev(t, TAG_IBI, json!({ "hr_bpm": [bpm, bpm, 200] })));
            rows.push(ev(t + 1, TAG_SPO2, json!({ "spo2_percent": [97, 96] })));
        }
        for k in 0..8 {
            let rr = vec![rmssd; 12];
            let hh = vec![hr; 12];
            rows.push(ev(
                offset + k * 3600,
                TAG_HRV,
                json!({ "hr_bpm": hh, "rmssd_ms": rr, "interval_min": 5 }),
            ));
            rows.push(ev(
                offset + k * 3600 + 5,
                TAG_SLEEP_TEMP,
                json!({ "temps_c": [temp, temp] }),
            ));
        }
        let names = ["light", "deep", "rem", "light"];
        let mut phases = Vec::new();
        for n in names {
            phases.extend(vec![n; 240]);
        }
        // In four pages, written after the night, numbered in their header.
        for (i, page) in phases.chunks(240).enumerate() {
            rows.push(ev(
                offset + 8 * 3600 + 120,
                TAG_PHASE_DATA,
                json!({ "header": i, "phases": page }),
            ));
        }
        rows
    }

    #[test]
    fn a_night_with_everything() {
        let mut rows = vec![anchor()];
        rows.extend(night_rows(0, 50.0, 60.0, 35.5));
        let t = build(rows);
        assert_eq!(t.nights.len(), 1);
        let n = &t.nights[0];
        let s = &n.summary;
        assert_eq!(
            (s.start_unix, s.end_unix, s.time_in_bed_s),
            (T0, T0 + 28_800, 28_800)
        );
        assert_eq!(
            s.hr_lowest,
            Some(45.0),
            "the 5-minute dip, not the 200 bpm artefact"
        );
        assert_eq!(s.hr_average, Some(49.9));
        assert_eq!(s.hrv_average, Some(60.0));
        assert_eq!(s.temperature, Some(35.5));
        assert_eq!(s.spo2_average, Some(96.5));
        let st = n.stages.as_ref().unwrap();
        assert_eq!(st.codes.len(), 960);
        assert_eq!(
            (st.light_s, st.deep_s, st.rem_s, st.awake_s),
            (14_400, 7_200, 7_200, 0)
        );
        assert_eq!(s.total_sleep_s, Some(28_800));
        assert_eq!(n.series.hr.points.len(), 96);
        assert_eq!(
            t.available,
            Available {
                stages: "ring",
                hr: true,
                hrv: true,
                temperature: true,
                spo2: true
            }
        );
        // The first night has nothing to compare with.
        assert_eq!(s.baselines, Baselines::default());
        assert_eq!(s.temperature_deviation, None);
    }

    /// The shape the web client is compiled against (`web/src/api.ts`).
    #[test]
    fn a_night_as_json() {
        let mut rows = vec![anchor()];
        rows.extend(night_rows(0, 50.0, 60.0, 35.5));
        let t = build(rows);
        let v = serde_json::to_value(&t.nights[0]).unwrap();
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            [
                "baselines",
                "efficiency",
                "end_unix",
                "hr_average",
                "hr_lowest",
                "hrv_average",
                "id",
                "series",
                "spo2_average",
                "stages",
                "start_unix",
                "temperature",
                "temperature_deviation",
                "time_in_bed_s",
                "total_sleep_s"
            ]
        );
        assert_eq!(
            v["temperature"],
            json!(35.5),
            "the summary's number survives"
        );
        let series: Vec<&str> = v["series"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(series, ["hr", "hrv", "spo2", "temperature"]);
        assert_eq!(v["series"]["hr"]["points"][0], json!([T0, 50.0]));
        assert_eq!(v["stages"]["source"], "ring");
        assert_eq!(v["stages"]["epoch_s"], 30);
        assert_eq!(
            v["baselines"],
            json!({ "hr_lowest": null, "hrv_average": null, "temperature": null, "total_sleep_s": null })
        );
        let summary = serde_json::to_value(&t.nights[0].summary).unwrap();
        assert!(summary.get("hr").is_none() && summary.get("stages").is_none());
    }

    #[test]
    fn baselines_are_earlier_nights_only() {
        let day = 86_400;
        let mut rows = vec![anchor()];
        rows.extend(night_rows(0, 50.0, 60.0, 35.0));
        rows.extend(night_rows(day, 54.0, 40.0, 35.4));
        rows.extend(night_rows(2 * day, 52.0, 50.0, 36.0));
        let t = build(rows);
        assert_eq!(t.nights.len(), 3);
        let third = &t.nights[2].summary;
        assert_eq!(
            third.baselines.hrv_average,
            Some(Baseline {
                mean: 50.0,
                nights: 2
            })
        );
        assert_eq!(
            third.baselines.temperature,
            Some(Baseline {
                mean: 35.2,
                nights: 2
            })
        );
        assert_eq!(third.temperature_deviation, Some(0.8));
        assert_eq!(
            t.nights[1].summary.baselines.hr_lowest,
            Some(Baseline {
                mean: 45.0,
                nights: 1
            })
        );
    }

    #[test]
    fn without_an_anchor_nights_are_counted_not_shown() {
        let rows = night_rows(0, 50.0, 60.0, 35.5);
        let t = build(rows);
        assert!(t.nights.is_empty());
        assert_eq!(t.undated_nights, 1);
        assert_eq!(t.available.stages, "pending");
    }

    #[test]
    fn without_a_hypnogram_stages_are_pending() {
        let mut rows = vec![anchor()];
        rows.extend(
            night_rows(0, 50.0, 60.0, 35.5)
                .into_iter()
                .filter(|r| r.1 != TAG_PHASE_DATA),
        );
        let t = build(rows);
        let n = &t.nights[0];
        assert!(n.stages.is_none());
        assert_eq!(n.summary.total_sleep_s, None);
        assert_eq!(t.available.stages, "pending");
        assert!(t.available.hr);
    }

    #[test]
    fn heart_rate_falls_back_to_the_hrv_events() {
        let mut rows = vec![anchor()];
        rows.extend(
            night_rows(0, 50.0, 60.0, 35.5)
                .into_iter()
                .filter(|r| r.1 != TAG_IBI),
        );
        let n = &build(rows).nights[0];
        assert_eq!(n.summary.hr_lowest, Some(50.0));
        assert_eq!(n.series.hr.points.len(), 96);
    }

    #[test]
    fn a_redetected_night_is_one_night() {
        let mut rows = vec![anchor()];
        rows.extend(night_rows(0, 50.0, 60.0, 35.5));
        rows.push(bedtime(1800, 6 * 3600)); // the same night, shorter
        rows.push(bedtime(0, 8 * 3600)); // and sent again
        let t = build(rows);
        assert_eq!(t.nights.len(), 1);
        assert_eq!(t.nights[0].summary.time_in_bed_s, 28_800);
    }

    #[test]
    fn a_short_hypnogram_is_not_this_nights() {
        let mut rows = vec![anchor(), bedtime(0, 8 * 3600)];
        rows.push(ev(
            8 * 3600 + 120,
            TAG_PHASE_DATA,
            json!({ "header": 0, "phases": vec!["light"; 52] }),
        ));
        assert!(build(rows).nights[0].stages.is_none());
    }
}
