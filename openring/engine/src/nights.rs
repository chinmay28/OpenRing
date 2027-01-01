//! Nights: the ring's bedtime periods put on the calendar, with what it
//! measured during each.
//!
//! Pure: [`Timeline::build`] takes the decoded event stream (oura-store's
//! `decoded_events`: ring timestamp, tag, decoded JSON, capture time, in
//! capture order) and returns every night it can date. Nothing here guesses:
//!
//! - a night is a `bedtime_period` (`0x76`), the window the ring's own sleep
//!   analysis detected; one the [`Clock`] can't date is counted, not shown;
//! - a short bedtime in the daytime is a nap ([`crate::naps::kind`]), kept in
//!   its own list ([`Timeline::naps`]) with everything a night has: the
//!   nights' numbers and baselines never see it, and a nap's baselines are
//!   its earlier naps'. [`Timeline::days`] counts both by the day;
//! - stages are the ring's own hypnogram (`sleep_phase_data` `0x5a`, or the
//!   older `0x4b`/`0x4e`) when it sent one for that night, laid from the
//!   start of the bedtime. Otherwise they are estimated from the night's
//!   beats, motion and temperature by upstream's stager ([`crate::staging`]),
//!   read from its [`StageCache`]: a night not staged yet is listed in
//!   [`Timeline::pending`] for the engine to stage in the background, and
//!   has `stages: None` until then;
//! - heart rate from the IBI stream (`0x60`), or the 5-minute `hrv_event`
//!   (`0x5d`) where there are no beats; HRV (RMSSD) from `0x5d`; skin
//!   temperature from `sleep_temp_event` (`0x75`), else `temp_event` (`0x46`);
//!   SpO2 from `spo2_event` (`0x6f`) percentages, else the raw ratios of
//!   `spo2_r_pi_event` (`0x8b`) converted by [`crate::spo2`].
//!
//! Each metric's personal baseline is the mean of up to [`BASELINE_NIGHTS`]
//! earlier nights (causal, as upstream's `build_daily.py` does), and comes
//! with how many nights it rests on: under that, it is still maturing.

use std::collections::BTreeMap;

use oura_analysis::ported::sleep;
use serde::Serialize;
use serde_json::Value;

use crate::clock::{Clock, ClockRow};
use crate::naps::{self, Kind};
use crate::oura::{OuraData, Reference};
use crate::scores::Scores;
use crate::spo2::{self as oxygen, Spo2};
use crate::staging::{self, StageCache};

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
const TAG_SPO2_RATIO: u8 = 0x8b;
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

/// A night's hypnogram: one code per 30 s from the start of the bedtime
/// (0 deep, 1 light, 2 REM, 3 awake), and its summary.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Stages {
    /// `ring`: the ring's own; `estimated`: upstream's stager, from the
    /// night's beats, motion and temperature; `oura`: Oura's, from its
    /// export, 5 minutes at a time.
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
    /// Awake between falling asleep and the last waking.
    pub waso_s: u32,
    /// From falling asleep to the first REM.
    pub rem_latency_s: Option<u32>,
    /// The longest unbroken deep sleep.
    pub longest_deep_s: u32,
}

/// A personal reference for one metric.
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Baseline {
    pub mean: f64,
    /// How many earlier nights it rests on (mature at [`BASELINE_NIGHTS`]);
    /// for a nap, earlier naps.
    pub nights: usize,
}

/// One night's numbers, without its series (what lists and trends need).
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Summary {
    /// The bedtime's start, Unix seconds: the night's id (a nap's too:
    /// bedtimes never overlap).
    pub id: i64,
    /// `night` or `nap` (see [`crate::naps`]).
    pub kind: Kind,
    /// `ring`: from the ring's records; `oura`: from Oura's export, which
    /// alone has it (see [`crate::oura`]).
    pub source: &'static str,
    pub start_unix: i64,
    pub end_unix: i64,
    pub time_in_bed_s: i64,
    pub total_sleep_s: Option<u32>,
    pub efficiency: Option<f64>,
    /// Where the stages come from (`ring`, `estimated`, `oura`), when there are any.
    pub stages_source: Option<&'static str>,
    pub deep_s: Option<u32>,
    pub light_s: Option<u32>,
    pub rem_s: Option<u32>,
    pub awake_s: Option<u32>,
    /// 0–100, see [`crate::scores`]; set by [`crate::scores::apply`].
    pub sleep_score: Option<u32>,
    pub readiness_score: Option<u32>,
    pub hr_lowest: Option<f64>,
    pub hr_average: Option<f64>,
    pub hrv_average: Option<f64>,
    pub temperature: Option<f64>,
    /// Against the temperature baseline, in °C.
    pub temperature_deviation: Option<f64>,
    pub spo2_average: Option<f64>,
    /// SpO2 dips an hour (an estimate, see [`crate::spo2`]).
    pub breathing_dips_per_hour: Option<f64>,
    pub baselines: Baselines,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Baselines {
    pub hr_lowest: Option<Baseline>,
    pub hrv_average: Option<Baseline>,
    pub temperature: Option<Baseline>,
    pub total_sleep_s: Option<Baseline>,
}

/// A night, or a nap, with everything measured in it.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Night {
    #[serde(flatten)]
    pub summary: Summary,
    pub stages: Option<Stages>,
    /// The scores with their contributors (see [`crate::scores`]).
    pub scores: Scores,
    /// The night's blood oxygen, when it has enough readings.
    pub spo2: Option<Spo2>,
    /// Oura's own numbers for this night, when its export has it.
    pub oura: Option<Reference>,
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
    /// `ring` when some night has the ring's hypnogram, `estimated` when
    /// some has estimated ones, `oura` when some has Oura's, else `pending`.
    pub stages: &'static str,
    /// Nights whose stages are being estimated.
    pub estimating: usize,
    pub hr: bool,
    pub hrv: bool,
    pub temperature: bool,
    pub spo2: bool,
}

impl Default for Available {
    fn default() -> Available {
        Available {
            stages: "pending",
            estimating: 0,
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
    /// Daytime naps, oldest first: never among the nights.
    pub naps: Vec<Night>,
    /// Sleep by local day, nights and naps: oldest first.
    pub days: Vec<naps::Day>,
    /// Bedtimes the clock could not place on the calendar.
    pub undated_nights: usize,
    pub available: Available,
    /// Nights and naps to stage: without the ring's hypnogram, not in the
    /// cache yet.
    #[serde(skip)]
    pub pending: Vec<staging::Window>,
    /// Every night's and nap's stage key, for the cache to keep.
    #[serde(skip)]
    pub stage_keys: Vec<String>,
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
    /// Nights and naps with the ring's stages only, the daytime in UTC.
    pub fn build(rows: &[EventRow]) -> Timeline {
        Timeline::build_with(rows, &StageCache::default(), &|_| 0)
    }

    /// Nights and naps, with estimated stages from `cache` where the ring
    /// sent none. `utc_offset_s` gives the local offset at a time: it tells
    /// a nap from a night and places both on their days.
    pub fn build_with(
        rows: &[EventRow],
        cache: &StageCache,
        utc_offset_s: &dyn Fn(i64) -> i64,
    ) -> Timeline {
        Timeline::build_joined(rows, cache, utc_offset_s, &OuraData::default())
    }

    /// As [`Self::build_with`], with Oura's export joined in: the nights
    /// only it has, and its numbers for the ring's (see [`crate::oura`]).
    pub fn build_joined(
        rows: &[EventRow],
        cache: &StageCache,
        utc_offset_s: &dyn Fn(i64) -> i64,
        oura: &OuraData,
    ) -> Timeline {
        let clock = ring_clock(rows);
        let inputs = staging::Inputs::new(rows);

        let wanted = [
            TAG_TEMP,
            TAG_PHASE_INFO,
            TAG_PHASE_DETAILS,
            TAG_PHASE_DATA,
            TAG_HRV,
            TAG_IBI,
            TAG_SPO2,
            TAG_SPO2_RATIO,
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
        // start/end unix, start/end ds, the bedtime's capture
        let mut windows: Vec<(i64, i64, i64, i64, i64)> = Vec::new();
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
            windows.push((s, e, start_ds, end_ds, captured));
        }
        windows.sort();
        // Overlapping windows are one night re-detected: keep the longest.
        let mut merged: Vec<(i64, i64, i64, i64, i64)> = Vec::new();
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

        for (start, end, start_ds, end_ds, captured) in merged {
            let mut n = night(&events, start, end, start_ds, end_ds);
            if n.stages.is_none() {
                if let Some(key) = inputs.night_key(start_ds, end_ds) {
                    match cache.get(&key) {
                        Some(Some(codes)) => {
                            n.set_stages(stages_of(codes, "estimated", end - start))
                        }
                        Some(None) => {}
                        None => timeline.pending.push(staging::Window {
                            key: key.clone(),
                            start_ds,
                            end_ds,
                            captured,
                            start_unix: start,
                            end_unix: end,
                        }),
                    }
                    timeline.stage_keys.push(key);
                }
            }
            n.summary.kind = naps::kind(start, end, utc_offset_s);
            match n.summary.kind {
                Kind::Night => timeline.nights.push(n),
                Kind::Nap => timeline.naps.push(n),
            }
        }
        crate::oura::join(&mut timeline.nights, &mut timeline.naps, oura, utc_offset_s);
        // Each against its own kind: a nap's heart rate, temperature and
        // length are not a night's.
        apply_baselines(&mut timeline.nights);
        apply_baselines(&mut timeline.naps);
        timeline.days = naps::days(
            timeline.nights.iter().map(|n| &n.summary),
            timeline.naps.iter().map(|n| &n.summary),
            utc_offset_s,
        );
        let all = || timeline.nights.iter().chain(&timeline.naps);
        timeline.available = Available {
            stages: ["ring", "estimated", "oura"]
                .into_iter()
                .find(|source| all().any(|n| n.summary.stages_source == Some(source)))
                .unwrap_or("pending"),
            estimating: timeline.pending.len(),
            hr: all().any(|n| !n.series.hr.is_empty()),
            hrv: all().any(|n| !n.series.hrv.is_empty()),
            temperature: all().any(|n| !n.series.temperature.is_empty()),
            spo2: all().any(|n| !n.series.spo2.is_empty()),
        };
        timeline
    }

    /// The night, or the nap, with this id.
    pub fn night(&self, id: i64) -> Option<&Night> {
        self.nights
            .iter()
            .chain(&self.naps)
            .find(|n| n.summary.id == id)
    }
}

impl Night {
    pub(crate) fn set_stages(&mut self, stages: Stages) {
        let s = &mut self.summary;
        s.total_sleep_s = Some(stages.total_sleep_s);
        s.efficiency = Some(stages.efficiency);
        s.stages_source = Some(stages.source);
        s.deep_s = Some(stages.deep_s);
        s.light_s = Some(stages.light_s);
        s.rem_s = Some(stages.rem_s);
        s.awake_s = Some(stages.awake_s);
        self.stages = Some(stages);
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
    // Reading groups and every reading, by source: the ring's percentages, its ratios.
    let mut percent: (Vec<oxygen::Group>, Vec<f64>) = Default::default();
    let mut ratio: (Vec<oxygen::Group>, Vec<f64>) = Default::default();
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
            TAG_SPO2 | TAG_SPO2_RATIO => {
                let (p, into): (Vec<f64>, _) = if e.tag == TAG_SPO2 {
                    let p = numbers(&e.value, "spo2_percent")
                        .filter(|p| (70.0..=100.0).contains(p))
                        .collect();
                    (p, &mut percent)
                } else {
                    let p = numbers(&e.value, "r").filter_map(oxygen::percent).collect();
                    (p, &mut ratio)
                };
                if let Some(m) = mean(p.iter().copied()) {
                    into.0.push((t, m, p.len()));
                    into.1.extend(p);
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
    let hours = (end - start) as f64 / 3600.0;
    let (oxygen_source, (groups, values)) =
        if percent.1.len() >= ratio.1.len() && !percent.1.is_empty() {
            ("percent", percent)
        } else {
            ("ratio", ratio)
        };
    let points: Vec<Point> = groups.iter().map(|g| (g.0, g.1)).collect();
    let spo2 = bucket(&points, |v| mean(v.iter().copied()).unwrap_or(0.0));
    let spo2_detail = oxygen::summarize(oxygen_source, &groups, &values, spo2.min(), hours);
    let stages = stages(events, start, end, start_ds, end_ds);

    let mut night = Night {
        summary: Summary {
            id: start,
            kind: Kind::Night,
            source: "ring",
            start_unix: start,
            end_unix: end,
            time_in_bed_s: end - start,
            total_sleep_s: None,
            efficiency: None,
            stages_source: None,
            deep_s: None,
            light_s: None,
            rem_s: None,
            awake_s: None,
            sleep_score: None,
            readiness_score: None,
            hr_lowest: hr.min(),
            hr_average: hr.mean().map(round1),
            hrv_average: hrv.mean().map(round1),
            temperature: temperature.mean().map(round2),
            temperature_deviation: None,
            spo2_average: spo2_detail
                .as_ref()
                .map(|s| s.average)
                .or_else(|| spo2.mean().map(round1)),
            breathing_dips_per_hour: spo2_detail.as_ref().map(|s| s.dips_per_hour),
            baselines: Baselines::default(),
        },
        stages: None,
        scores: Scores::default(),
        spo2: spo2_detail,
        oura: None,
        series: NightSeries {
            hr,
            hrv,
            temperature,
            spo2,
        },
    };
    if let Some(s) = stages {
        night.set_stages(s);
    }
    night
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
    Some(stages_of(codes, "ring", end - start))
}

/// A waking counts from this long: shorter ones are blips, which an estimated
/// hypnogram has many of.
pub const WAKE_MIN_S: u32 = 120;

/// A hypnogram and its summary: upstream's `sleep::summarize`, and what it
/// leaves out (wake after sleep onset, REM latency, the longest deep run).
/// Wakings are counted between falling asleep and the last sleep, from
/// [`WAKE_MIN_S`] (upstream counts every awake epoch after a sleeping one).
pub fn stages_of(codes: Vec<u8>, source: &'static str, time_in_bed_s: i64) -> Stages {
    const AWAKE: u8 = 3;
    let epoch = sleep::EPOCH_SECONDS;
    let s = sleep::summarize(&codes, Some(time_in_bed_s.max(0) as u32));
    let asleep = |c: &u8| *c <= 2;
    let first = codes.iter().position(asleep);
    let last = codes.iter().rposition(asleep);
    let (waso_s, rem_latency_s, wake_count) = match (first, last) {
        (Some(f), Some(l)) => (
            codes[f..=l].iter().filter(|&&c| c == AWAKE).count() as u32 * epoch,
            codes[f..]
                .iter()
                .position(|&c| c == 2)
                .map(|i| i as u32 * epoch),
            codes[f..=l]
                .split(|&c| c != AWAKE)
                .filter(|run| run.len() as u32 * epoch >= WAKE_MIN_S)
                .count() as u32,
        ),
        _ => (0, None, 0),
    };
    let longest_deep_s = codes
        .split(|&c| c != 0)
        .map(|run| run.len() as u32 * epoch)
        .max()
        .unwrap_or(0);
    Stages {
        source,
        epoch_s: epoch,
        codes,
        total_sleep_s: s.total_sleep_s,
        deep_s: s.deep_s,
        light_s: s.light_s,
        rem_s: s.rem_s,
        awake_s: s.awake_s,
        onset_latency_s: s.onset_latency_s,
        wake_count,
        efficiency: (s.efficiency * 1000.0).round() / 1000.0,
        waso_s,
        rem_latency_s,
        longest_deep_s,
    }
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
/// nights that have the metric (naps are given theirs the same way, apart).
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
        // A night from Oura's export has Oura's deviation and no temperature.
        if let (Some(t), Some(b)) = (s.temperature, s.baselines.temperature) {
            s.temperature_deviation = Some(round2(t - b.mean));
        }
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
                estimating: 0,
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
    /// Oura's export beside the ring's records: a night only Oura has takes
    /// its place in the baselines and is scored as the ring's are.
    #[test]
    fn ouras_nights_run_through_baselines_scores_and_days() {
        use crate::oura::{Day, Sleep};
        let mut rows = vec![anchor()];
        rows.extend(night_rows(86_400, 50.0, 60.0, 35.5));
        rows.sort_by_key(|r| (r.3, r.0));
        let phases = format!("4{}{}{}4", "2".repeat(46), "1".repeat(24), "3".repeat(24));
        let sleep = |start: i64, day: &str| Sleep {
            day: day.into(),
            start,
            end: start + 8 * 3600,
            hr_lowest: Some(44.0),
            hrv_average: Some(70.0),
            phases: Some(phases.clone()),
            ..Sleep::default()
        };
        let oura = OuraData {
            // The night before the ring's first, and the ring's own.
            sleeps: [
                sleep(T0, "2025-12-02"),
                sleep(T0 + 86_400 + 600, "2025-12-03"),
            ]
            .into_iter()
            .map(|s| (s.start, s))
            .collect(),
            days: [(
                "2025-12-03".to_string(),
                Day {
                    sleep_score: Some(81),
                    ..Day::default()
                },
            )]
            .into(),
        };
        let mut t = Timeline::build_joined(&rows, &StageCache::default(), &|_| 0, &oura);
        assert_eq!(
            t.nights
                .iter()
                .map(|n| (n.summary.id, n.summary.source))
                .collect::<Vec<_>>(),
            [(T0, "oura"), (T0 + 86_400, "ring")]
        );
        assert!(t.pending.is_empty() && t.naps.is_empty());
        let ring = &t.nights[1].summary;
        assert_eq!(
            ring.baselines.hr_lowest,
            Some(Baseline {
                mean: 44.0,
                nights: 1
            }),
            "Oura's night before it"
        );
        assert_eq!(
            ring.baselines.temperature, None,
            "Oura gives no temperature"
        );
        assert_eq!(t.nights[1].oura.as_ref().unwrap().sleep_score, Some(81));
        assert_eq!(t.days.len(), 2);
        assert_eq!(t.days[0].night_s, Some(28_200));
        assert_eq!(t.available.stages, "ring");

        crate::scores::apply(
            &mut t.nights,
            &crate::activity::Activity::build(&rows),
            &|_| 0,
        );
        assert!(
            t.nights[0].summary.sleep_score.is_some(),
            "Open Ring's, from Oura's stages"
        );
        assert!(t.night(T0).is_some());

        // Oura's nights alone: a timeline before the ring's first sync.
        let t = Timeline::build_joined(&[], &StageCache::default(), &|_| 0, &oura);
        assert_eq!(t.nights.len(), 2);
        assert_eq!(t.available.stages, "oura");
        assert!(!t.available.hrv && !t.available.hr);
    }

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
                "awake_s",
                "baselines",
                "breathing_dips_per_hour",
                "deep_s",
                "efficiency",
                "end_unix",
                "hr_average",
                "hr_lowest",
                "hrv_average",
                "id",
                "kind",
                "light_s",
                "oura",
                "readiness_score",
                "rem_s",
                "scores",
                "series",
                "sleep_score",
                "source",
                "spo2",
                "spo2_average",
                "stages",
                "stages_source",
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
        assert_eq!(v["stages_source"], "ring");
        assert_eq!(v["deep_s"], 7_200);
        let stage_keys: Vec<&str> = v["stages"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            stage_keys,
            [
                "awake_s",
                "codes",
                "deep_s",
                "efficiency",
                "epoch_s",
                "light_s",
                "longest_deep_s",
                "onset_latency_s",
                "rem_latency_s",
                "rem_s",
                "source",
                "total_sleep_s",
                "wake_count",
                "waso_s"
            ]
        );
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

    /// A 45-minute bedtime with beats and one HRV event.
    fn nap_rows(offset: i64, hr: f64) -> Vec<EventRow> {
        let mut rows = vec![bedtime(offset, offset + 45 * 60)];
        for k in 0..9 {
            rows.push(ev(offset + k * 300, TAG_IBI, json!({ "hr_bpm": [hr, hr] })));
        }
        rows.push(ev(
            offset,
            TAG_HRV,
            json!({ "hr_bpm": vec![hr; 9], "rmssd_ms": vec![40.0; 9], "interval_min": 5 }),
        ));
        rows
    }

    #[test]
    fn a_daytime_nap_is_kept_apart_from_the_nights() {
        const DAY: i64 = 86_400;
        // Nights from 23:00 UTC; naps at 14:00 the days after.
        let mut rows = vec![anchor()];
        rows.extend(night_rows(0, 50.0, 60.0, 35.5));
        rows.extend(nap_rows(15 * 3600, 64.0));
        rows.extend(night_rows(DAY, 52.0, 58.0, 35.7));
        rows.extend(nap_rows(DAY + 15 * 3600, 60.0));
        rows.sort_by_key(|r| (r.3, r.0));
        let t = Timeline::build(&rows);

        let ids = |all: &[Night]| all.iter().map(|n| n.summary.id).collect::<Vec<_>>();
        assert_eq!(ids(&t.nights), [T0, T0 + DAY]);
        assert_eq!(ids(&t.naps), [T0 + 15 * 3600, T0 + DAY + 15 * 3600]);
        assert!(t.nights.iter().all(|n| n.summary.kind == Kind::Night));
        assert!(t.naps.iter().all(|n| n.summary.kind == Kind::Nap));

        // A nap has what a night has, and is found by its id.
        let nap = t.night(T0 + 15 * 3600).expect("served by id");
        assert_eq!(nap.summary.time_in_bed_s, 45 * 60);
        assert_eq!(nap.summary.hr_lowest, Some(64.0));
        assert_eq!(nap.summary.hrv_average, Some(40.0));
        assert_eq!(serde_json::to_value(nap).unwrap()["kind"], "nap");

        // The second night's usual is the first night, not the nap between.
        let b = &t.nights[1].summary.baselines;
        assert_eq!(
            b.hr_lowest,
            Some(Baseline {
                mean: 45.0,
                nights: 1
            })
        );
        assert_eq!(
            b.total_sleep_s,
            Some(Baseline {
                mean: 28_800.0,
                nights: 1
            })
        );
        // And a nap's usual is its earlier naps.
        assert_eq!(t.naps[0].summary.baselines, Baselines::default());
        assert_eq!(
            t.naps[1].summary.baselines.hr_lowest,
            Some(Baseline {
                mean: 64.0,
                nights: 1
            })
        );

        // By the day: the night that ended on it, and its nap.
        let days: Vec<_> = t
            .days
            .iter()
            .map(|d| (d.date.as_str(), d.night_s, d.naps, d.nap_s))
            .collect();
        assert_eq!(
            days,
            [
                ("2025-12-02", Some(28_800), 1, 2_700),
                ("2025-12-03", Some(28_800), 1, 2_700),
            ]
        );
        assert!(t.available.hr && t.available.hrv);

        // Where 14:00 UTC is one in the morning, the same sleeps are short
        // nights: nothing is a nap by its length alone.
        let t = Timeline::build_with(&rows, &StageCache::default(), &|_| 11 * 3600);
        assert_eq!((t.nights.len(), t.naps.len()), (4, 0));
    }

    #[test]
    fn a_nap_alone_is_available_and_staged() {
        let mut rows = vec![anchor()];
        rows.extend(nap_rows(15 * 3600, 64.0));
        let t = build(rows);
        assert!(t.nights.is_empty());
        assert_eq!(t.naps.len(), 1);
        assert!(t.available.hr, "what a nap measured counts as available");
        assert_eq!(t.days.len(), 1);
        assert_eq!((t.days[0].night_s, t.days[0].naps), (None, 1));
        assert_eq!(
            t.pending.len(),
            t.stage_keys.len(),
            "a nap is staged as a night is"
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

    /// An 8-hour night of raw signals only, as the stager reads them: beats
    /// (`0x60`), motion every 30 s (`0x72`), temperature (`0x75`).
    pub(crate) fn raw_night(offset: i64) -> Vec<EventRow> {
        let mut seed = 7u64;
        let mut rnd = move || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 33) as f64) / (1u64 << 31) as f64
        };
        let mut rows = vec![bedtime(offset, offset + 8 * 3600)];
        for k in 0..960 {
            let t = offset + k * 30;
            // Restless at either end, still in the middle.
            let m = if !(60..900).contains(&k) { 2.0 } else { 0.05 } * (0.5 + rnd());
            rows.push(ev(
                t + 30,
                0x72,
                json!({ "acm_mad": [m * 0.3, m, m * 0.5, rnd() * 0.2, rnd() * 0.5, rnd() * 0.1] }),
            ));
            let ibi: Vec<i64> = (0..30).map(|_| 950 + (100.0 * rnd()) as i64).collect();
            let amp: Vec<i64> = (0..30).map(|_| 100 + (50.0 * rnd()) as i64).collect();
            rows.push(ev(
                t + 29,
                TAG_IBI,
                json!({ "ibi_ms": ibi, "amplitude": amp, "hr_bpm": [60] }),
            ));
            if k % 10 == 9 {
                let c: Vec<f64> = (0..10).map(|_| 34.0 + rnd() * 0.5).collect();
                rows.push(ev(t + 30, TAG_SLEEP_TEMP, json!({ "temps_c": c })));
            }
        }
        rows
    }

    #[test]
    fn without_a_hypnogram_stages_are_estimated_and_cached() {
        let mut rows = vec![anchor()];
        rows.extend(raw_night(0));
        rows.sort_by_key(|r| (r.3, r.0));
        let t = Timeline::build(&rows);
        assert!(t.nights[0].stages.is_none());
        assert_eq!(t.pending.len(), 1);
        assert_eq!(t.available.estimating, 1);
        assert_eq!(t.available.stages, "pending");

        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("openring.sqlite");
        let keep: Vec<&str> = t.stage_keys.iter().map(String::as_str).collect();
        let mut cache = StageCache::default();
        let mut published = 0;
        let n = staging::stage_pending(
            &db,
            &rows,
            &ring_clock(&rows),
            &t.pending,
            &keep,
            &mut cache,
            &mut |_| published += 1,
        )
        .unwrap();
        assert_eq!((n, published), (1, 1));
        assert_eq!(StageCache::load(&db), cache, "saved");

        let t = Timeline::build_with(&rows, &cache, &|_| 0);
        assert!(t.pending.is_empty());
        assert_eq!(t.available.stages, "estimated");
        let n = &t.nights[0];
        let st = n.stages.as_ref().expect("estimated stages");
        assert_eq!(st.source, "estimated");
        assert_eq!(st.codes.len(), 960);
        assert_eq!(st.deep_s + st.light_s + st.rem_s + st.awake_s, 28_800);
        assert!(st.total_sleep_s > 0);
        assert_eq!(n.summary.stages_source, Some("estimated"));
        assert_eq!(n.summary.total_sleep_s, Some(st.total_sleep_s));
        assert_eq!(n.summary.deep_s, Some(st.deep_s));
    }

    #[test]
    fn stage_details() {
        // awake, light, deep, deep, awake, REM, light, awake
        let st = stages_of(vec![3, 1, 0, 0, 3, 2, 1, 3], "ring", 240);
        assert_eq!(st.onset_latency_s, 30);
        assert_eq!(st.waso_s, 30, "the wake between sleeps, not the edges");
        assert_eq!(st.rem_latency_s, Some(120));
        assert_eq!(st.longest_deep_s, 60);
        assert_eq!(st.total_sleep_s, 150);
        assert_eq!(st.efficiency, 0.625);
        let st = stages_of(vec![3, 3], "ring", 60);
        assert_eq!(
            (st.waso_s, st.rem_latency_s, st.longest_deep_s),
            (0, None, 0)
        );
    }

    #[test]
    fn short_wakes_are_not_wake_ups() {
        // Asleep, a 30 s blip, asleep, 3 minutes awake, asleep, awake at the end.
        let mut codes = vec![1u8; 20];
        codes[5] = 3;
        codes[10..16].fill(3);
        codes.extend([3u8; 10]);
        let s = stages_of(codes, "estimated", 30 * 30);
        assert_eq!(s.wake_count, 1, "the blip and the final waking left out");
        assert_eq!(s.waso_s, 7 * 30);
    }

    #[test]
    fn spo2_from_the_rings_ratios() {
        let mut rows = vec![anchor(), bedtime(0, 8 * 3600)];
        // A reading group every minute: r 0.6 is about 97.3 %; one dip.
        for k in 0..480 {
            let r = if (200..203).contains(&k) { 0.95 } else { 0.6 };
            rows.push(ev(
                k * 60,
                TAG_SPO2_RATIO,
                json!({ "r": [r, r, 0.0], "perfusion_index": [0.01, 0.01, 0.0] }),
            ));
        }
        let n = &build(rows).nights[0];
        let s = n.spo2.as_ref().expect("summarized");
        assert_eq!(s.source, "ratio");
        assert_eq!(s.readings, 960, "the empty readings left out");
        assert_eq!(s.dips, 1);
        assert_eq!(s.breathing, "few");
        assert_eq!(s.average, 97.3, "{s:?}");
        assert_eq!(n.summary.spo2_average, Some(s.average));
        assert_eq!(n.summary.breathing_dips_per_hour, Some(0.1));
        assert_eq!(n.series.spo2.points.len(), 96);
    }

    #[test]
    fn the_rings_percentages_come_first() {
        let mut rows = vec![anchor(), bedtime(0, 8 * 3600)];
        for k in 0..60 {
            rows.push(ev(k * 60, TAG_SPO2, json!({ "spo2_percent": [97] })));
        }
        rows.push(ev(30, TAG_SPO2_RATIO, json!({ "r": [0.9] })));
        let n = &build(rows).nights[0];
        assert_eq!(n.spo2.as_ref().unwrap().source, "percent");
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
