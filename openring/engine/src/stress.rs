//! Daytime stress and recovery, and resilience over two weeks: Open Ring's
//! own, from the ring's daytime beats. Oura's are PyTorch models
//! (`docs/data-recovery-map.md`) we don't ship; this follows the inputs those
//! models' validator accepts (awake, sedentary daytime heart rate and HRV)
//! and keeps the reasoning plain.
//!
//! - **Readings**: each beat-interval event (`0x60`, six intervals) the ring
//!   wrote while awake (outside every night and nap) and sedentary (MET at
//!   most [`SEDENTARY_MET`] in its bin and the one before).
//! - **Slots** of [`SLOT_S`]: mean heart rate and RMSSD (successive
//!   differences within each event, artefacts dropped). A slot needs
//!   [`MIN_INTERVALS`] intervals.
//! - **Baseline**: the median and spread of the slots of the 14 days up to
//!   the slot's day, once there are [`MIN_BASELINE_SLOTS`].
//! - **State**: `z` is the mean of heart rate above usual and ln RMSSD below
//!   usual, in spreads: `stressed` (z ≥ 1), `engaged` (0–1), `relaxed`
//!   (−1–0), `restored` (≤ −1).
//! - **Resilience**: the last 14 days' sleep recovery (sleep score, HRV
//!   balance and overnight recovery, as the night's readiness rates them)
//!   and daytime recovery (restored against stressed time), averaged.
//!
//! Pure: [`readings`] dates the events, [`compute`] does the rest.

use serde::Serialize;
use serde_json::Value;

use crate::activity::Bin;
use crate::clock::Clock;
use crate::export::civil;
use crate::nights::{numbers, EventRow, Night};

const TAG_IBI: u8 = 0x60;
pub const SLOT_S: i64 = 900;
/// Above this MET a reading is activity, not stress (Oura's validator, code 3).
pub const SEDENTARY_MET: f64 = 1.8;
pub const MIN_INTERVALS: usize = 12;
pub const MIN_BASELINE_SLOTS: usize = 24;
pub const BASELINE_DAYS: i64 = 14;
/// Spreads never narrower than these: a very steady baseline would call every
/// wobble stress.
const MIN_SPREAD_HR: f64 = 3.0;
const MIN_SPREAD_LN_RMSSD: f64 = 0.15;
/// A successive difference larger than this is a missed or extra beat.
const MAX_DIFF_MS: f64 = 250.0;
/// A day is summarized with at least this much measured.
const MIN_DAY_S: i64 = 3600;
const RESILIENCE_DAYS: i64 = 14;
const MIN_RESILIENCE_NIGHTS: usize = 7;
const MIN_RESILIENCE_DAYS: usize = 3;
const DAY_S: i64 = 86_400;

/// One beat-interval event: when, and its plausible intervals (ms).
pub type Reading = (i64, Vec<f64>);

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Stress {
    /// Oldest first; a day appears once it has a classified slot or a
    /// night's recovery.
    pub days: Vec<Day>,
    pub resilience: Option<Resilience>,
    /// The newest baseline.
    pub baseline: Option<Baseline>,
    /// `no_daytime_hr` (no awake, sedentary readings), `baseline` (some, too
    /// few to know what is usual yet); null once days are classified.
    pub missing: Option<&'static str>,
    /// Slots measured so far and needed, while `missing` is `baseline`.
    pub slots: usize,
    pub slots_needed: usize,
}

/// Nothing measured yet (as an empty database serves).
impl Default for Stress {
    fn default() -> Stress {
        Stress {
            days: Vec::new(),
            resilience: None,
            baseline: None,
            missing: Some("no_daytime_hr"),
            slots: 0,
            slots_needed: MIN_BASELINE_SLOTS,
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Day {
    /// Local date, `YYYY-MM-DD`.
    pub date: String,
    /// Local midnight, unix seconds.
    pub start: i64,
    pub stressed_s: i64,
    pub engaged_s: i64,
    pub relaxed_s: i64,
    pub restored_s: i64,
    pub measured_s: i64,
    /// `stressful`, `normal` or `restored`; null under an hour measured.
    pub summary: Option<&'static str>,
    /// 0–1: the night that ended this day.
    pub sleep_recovery: Option<f64>,
    pub slots: Vec<Slot>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Slot {
    pub start: i64,
    pub state: &'static str,
    pub z: f64,
    pub hr: f64,
    pub rmssd: f64,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Baseline {
    pub hr: f64,
    pub rmssd: f64,
    pub slots: usize,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Resilience {
    /// `limited`, `adequate`, `solid`, `strong` or `exceptional`.
    pub level: &'static str,
    /// 0–1.
    pub index: f64,
    /// Days of the 14 that counted.
    pub days: usize,
    pub sleep_recovery: f64,
    /// Restored against stressed time, 0–1; null with under three measured days.
    pub daytime_recovery: Option<f64>,
    /// The share of measured time spent stressed.
    pub stress_load: Option<f64>,
    /// Without enough daytime measurements: sleep alone.
    pub provisional: bool,
}

/// The ring's beat-interval events, dated, with their plausible intervals.
pub fn readings(rows: &[EventRow], clock: &Clock) -> Vec<Reading> {
    let mut out: Vec<Reading> = rows
        .iter()
        .filter(|r| r.1 == TAG_IBI)
        .filter_map(|(ds, _, json, captured)| {
            let t = clock.date(*ds, *captured).ok()?.round() as i64;
            let v: Value = serde_json::from_str(json).ok()?;
            let ibi: Vec<f64> = numbers(&v, "ibi_ms")
                .filter(|i| (300.0..=2000.0).contains(i))
                .collect();
            (!ibi.is_empty()).then_some((t, ibi))
        })
        .collect();
    out.sort_by_key(|r| r.0);
    out
}

/// 0–1: how well a night recovered, the mean of its sleep score and its
/// readiness's HRV balance and recovery, those it has.
pub fn sleep_recovery(night: &Night) -> Option<f64> {
    let mut parts: Vec<f64> = Vec::new();
    if let Some(s) = &night.scores.sleep {
        parts.push(s.score as f64);
    }
    if let Some(r) = &night.scores.readiness {
        for c in &r.contributors {
            if c.key == "hrv_balance" || c.key == "recovery" {
                parts.extend(c.score.map(|s| s as f64));
            }
        }
    }
    (!parts.is_empty()).then(|| parts.iter().sum::<f64>() / parts.len() as f64 / 100.0)
}

/// What is needed beside the readings.
pub struct Context<'a> {
    /// Every night and nap: never daytime.
    pub asleep: &'a [(i64, i64)],
    /// MET bins, oldest first, and their length.
    pub bins: &'a [Bin],
    pub bin_s: i64,
    /// The nights that ended each day, with their recovery.
    pub recovery: &'a [(i64, f64)],
    pub utc_offset_s: &'a dyn Fn(i64) -> i64,
}

pub fn compute(readings: &[Reading], cx: &Context) -> Stress {
    let raw = slots(readings, cx);
    let local_day = |t: i64| (t + (cx.utc_offset_s)(t)).div_euclid(DAY_S);
    let mut days: std::collections::BTreeMap<i64, Day> = Default::default();
    let offset = cx.utc_offset_s;
    let mut newest_baseline = None;
    let mut cached: Option<(i64, Option<Norm>)> = None;
    for s in &raw {
        let d = local_day(s.start);
        let norm = match cached {
            Some((cd, n)) if cd == d => n,
            _ => {
                let from = (d - BASELINE_DAYS + 1) * DAY_S;
                let to = (d + 1) * DAY_S;
                let n = Norm::of(raw.iter().filter(|r| {
                    let t = r.start + (cx.utc_offset_s)(r.start);
                    t >= from && t < to
                }));
                cached = Some((d, n));
                n
            }
        };
        let Some(norm) = norm else { continue };
        newest_baseline = Some(norm.baseline);
        let z = norm.z(s);
        let state = state(z);
        let day = day_of(&mut days, d, offset(s.start));
        *match state {
            "stressed" => &mut day.stressed_s,
            "engaged" => &mut day.engaged_s,
            "relaxed" => &mut day.relaxed_s,
            _ => &mut day.restored_s,
        } += SLOT_S;
        day.measured_s += SLOT_S;
        day.slots.push(Slot {
            start: s.start,
            state,
            z: round2(z),
            hr: round1(s.hr),
            rmssd: round1(s.rmssd),
        });
    }
    let classified = !days.is_empty();
    for &(end, r) in cx.recovery {
        day_of(&mut days, local_day(end), offset(end)).sleep_recovery = Some(round2(r));
    }
    let mut days: Vec<Day> = days.into_values().collect();
    for d in &mut days {
        d.summary = summary(d);
    }
    let resilience = resilience(&days);
    Stress {
        resilience,
        baseline: newest_baseline,
        missing: if classified {
            None
        } else if raw.is_empty() {
            Some("no_daytime_hr")
        } else {
            Some("baseline")
        },
        slots: raw.len(),
        slots_needed: MIN_BASELINE_SLOTS,
        days,
    }
}

/// The day `d` (local days since the epoch), made on first use.
fn day_of(days: &mut std::collections::BTreeMap<i64, Day>, d: i64, offset: i64) -> &mut Day {
    days.entry(d).or_insert_with(|| {
        let (y, m, dd) = civil(d);
        Day {
            date: format!("{y:04}-{m:02}-{dd:02}"),
            start: d * DAY_S - offset,
            stressed_s: 0,
            engaged_s: 0,
            relaxed_s: 0,
            restored_s: 0,
            measured_s: 0,
            summary: None,
            sleep_recovery: None,
            slots: Vec::new(),
        }
    })
}

/// A slot's measurement.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Raw {
    start: i64,
    hr: f64,
    rmssd: f64,
}

/// The awake, sedentary readings in slots with enough intervals.
fn slots(readings: &[Reading], cx: &Context) -> Vec<Raw> {
    let asleep = |t: i64| cx.asleep.iter().any(|&(a, b)| t >= a && t < b);
    let active = |t: i64| {
        if cx.bin_s <= 0 {
            return false;
        }
        let i = cx.bins.partition_point(|b| b.0 <= t);
        // The bin holding `t` and the one before it.
        cx.bins[i.saturating_sub(2)..i]
            .iter()
            .any(|b| t - b.0 < 2 * cx.bin_s && b.1 > SEDENTARY_MET)
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < readings.len() {
        let start = readings[i].0.div_euclid(SLOT_S) * SLOT_S;
        let (mut intervals, mut sum_ms, mut squares, mut diffs) = (0usize, 0.0, 0.0, 0usize);
        while i < readings.len() && readings[i].0 < start + SLOT_S {
            let (t, ibi) = &readings[i];
            i += 1;
            if asleep(*t) || active(*t) {
                continue;
            }
            intervals += ibi.len();
            sum_ms += ibi.iter().sum::<f64>();
            for w in ibi.windows(2) {
                let d = w[1] - w[0];
                if d.abs() <= MAX_DIFF_MS {
                    squares += d * d;
                    diffs += 1;
                }
            }
        }
        if intervals >= MIN_INTERVALS && diffs >= MIN_INTERVALS / 2 && squares > 0.0 {
            out.push(Raw {
                start,
                hr: 60_000.0 / (sum_ms / intervals as f64),
                rmssd: (squares / diffs as f64).sqrt(),
            });
        }
    }
    out
}

/// What is usual: medians and spreads (scaled MAD) of heart rate and ln RMSSD.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Norm {
    baseline: Baseline,
    hr_spread: f64,
    ln_rmssd: f64,
    ln_spread: f64,
}

impl Norm {
    fn of<'a>(slots: impl Iterator<Item = &'a Raw>) -> Option<Norm> {
        let (mut hr, mut ln): (Vec<f64>, Vec<f64>) = slots.map(|s| (s.hr, s.rmssd.ln())).unzip();
        if hr.len() < MIN_BASELINE_SLOTS {
            return None;
        }
        let (hr_mid, hr_spread) = median_spread(&mut hr);
        let (ln_mid, ln_spread) = median_spread(&mut ln);
        Some(Norm {
            baseline: Baseline {
                hr: round1(hr_mid),
                rmssd: round1(ln_mid.exp()),
                slots: hr.len(),
            },
            hr_spread: hr_spread.max(MIN_SPREAD_HR),
            ln_rmssd: ln_mid,
            ln_spread: ln_spread.max(MIN_SPREAD_LN_RMSSD),
        })
    }

    /// Positive is strain: heart rate above usual, HRV below.
    fn z(&self, s: &Raw) -> f64 {
        let hr = (s.hr - self.baseline.hr) / self.hr_spread;
        let hrv = (self.ln_rmssd - s.rmssd.ln()) / self.ln_spread;
        (hr + hrv) / 2.0
    }
}

pub fn state(z: f64) -> &'static str {
    if z >= 1.0 {
        "stressed"
    } else if z >= 0.0 {
        "engaged"
    } else if z > -1.0 {
        "relaxed"
    } else {
        "restored"
    }
}

/// `stressful` when stressed time is at least half an hour and twice the
/// restored time, `restored` the other way round, else `normal`.
fn summary(d: &Day) -> Option<&'static str> {
    if d.measured_s < MIN_DAY_S {
        return None;
    }
    let (s, r) = (d.stressed_s, d.restored_s);
    Some(if s >= 1800 && s >= 2 * r {
        "stressful"
    } else if r >= 1800 && r >= 2 * s {
        "restored"
    } else {
        "normal"
    })
}

fn resilience(days: &[Day]) -> Option<Resilience> {
    let newest = days.last()?;
    let from = newest.start - (RESILIENCE_DAYS - 1) * DAY_S - DAY_S / 2;
    let recent: Vec<&Day> = days.iter().filter(|d| d.start >= from).collect();
    let sleep: Vec<f64> = recent.iter().filter_map(|d| d.sleep_recovery).collect();
    if sleep.len() < MIN_RESILIENCE_NIGHTS {
        return None;
    }
    let sleep_recovery = sleep.iter().sum::<f64>() / sleep.len() as f64;
    let measured: Vec<&&Day> = recent
        .iter()
        .filter(|d| d.measured_s >= MIN_DAY_S)
        .collect();
    let (daytime, load) = if measured.len() >= MIN_RESILIENCE_DAYS {
        let sum = |f: fn(&Day) -> i64| measured.iter().map(|d| f(d)).sum::<i64>() as f64;
        let (stressed, restored, all) = (
            sum(|d| d.stressed_s),
            sum(|d| d.restored_s),
            sum(|d| d.measured_s),
        );
        let daytime = if stressed + restored > 0.0 {
            restored / (stressed + restored)
        } else {
            0.5
        };
        (Some(daytime), Some(stressed / all))
    } else {
        (None, None)
    };
    let index = daytime.map_or(sleep_recovery, |d| (sleep_recovery + d) / 2.0);
    Some(Resilience {
        level: level(index),
        index: round2(index),
        days: recent.len(),
        sleep_recovery: round2(sleep_recovery),
        daytime_recovery: daytime.map(round2),
        stress_load: load.map(round2),
        provisional: daytime.is_none(),
    })
}

pub fn level(index: f64) -> &'static str {
    match index {
        i if i < 0.45 => "limited",
        i if i < 0.55 => "adequate",
        i if i < 0.65 => "solid",
        i if i < 0.75 => "strong",
        _ => "exceptional",
    }
}

fn median_spread(v: &mut [f64]) -> (f64, f64) {
    let mid = median(v);
    let mut dev: Vec<f64> = v.iter().map(|x| (x - mid).abs()).collect();
    (mid, 1.4826 * median(&mut dev))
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
    use crate::nights::ring_clock;
    use serde_json::json;

    const T0: i64 = 1_764_630_000; // 1 Dec 2025, 23:00 UTC
    const DS0: i64 = 1_000_000;
    const UTC: &dyn Fn(i64) -> i64 = &|_| 0;
    /// 2 Dec 2025, 00:00 UTC.
    const DAY0: i64 = 1_764_633_600;

    /// Three events in a slot, intervals `ms` ± `jitter` alternating.
    fn slot(t: i64, ms: f64, jitter: f64) -> Vec<Reading> {
        (0..3)
            .map(|k| {
                let ibi = (0..6)
                    .map(|i| ms + if i % 2 == 0 { jitter } else { -jitter })
                    .collect();
                (t + k * 120, ibi)
            })
            .collect()
    }

    /// `n` days of calm slots, 08:00–20:00: 800 ms beats (75 bpm), varied by
    /// slot so the baseline has a spread.
    fn calm_days(n: i64) -> Vec<Reading> {
        let mut out = Vec::new();
        for d in 0..n {
            for s in 0..48 {
                let t = DAY0 + d * DAY_S + 8 * 3600 + s * SLOT_S;
                out.extend(slot(
                    t,
                    790.0 + (s % 5) as f64 * 5.0,
                    20.0 + (s % 3) as f64 * 5.0,
                ));
            }
        }
        out
    }

    fn cx<'a>(
        asleep: &'a [(i64, i64)],
        bins: &'a [Bin],
        recovery: &'a [(i64, f64)],
    ) -> Context<'a> {
        Context {
            asleep,
            bins,
            bin_s: 60,
            recovery,
            utc_offset_s: UTC,
        }
    }

    #[test]
    fn readings_are_dated_and_implausible_beats_dropped() {
        let rows = vec![
            (DS0, 0x42, json!({ "unix_time": T0 }).to_string(), T0 + 3600),
            (
                DS0 + 600,
                TAG_IBI,
                json!({ "ibi_ms": [800, 4000, 0, 790] }).to_string(),
                T0 + 3600,
            ),
            (
                DS0 + 1200,
                TAG_IBI,
                json!({ "ibi_ms": [0, 0] }).to_string(),
                T0 + 3600,
            ),
        ];
        let r = readings(&rows, &ring_clock(&rows));
        assert_eq!(r, vec![(T0 + 60, vec![800.0, 790.0])]);
    }

    #[test]
    fn a_slot_has_heart_rate_and_rmssd() {
        let s = slots(&slot(DAY0, 800.0, 20.0), &cx(&[], &[], &[]));
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].start, DAY0);
        assert!((s[0].hr - 75.0).abs() < 1e-9);
        assert!((s[0].rmssd - 40.0).abs() < 1e-9, "alternating ±20 ms");
    }

    #[test]
    fn sleep_activity_and_thin_slots_are_left_out() {
        let r = slot(DAY0, 800.0, 20.0);
        assert!(
            slots(&r, &cx(&[(DAY0 - 10, DAY0 + 3600)], &[], &[])).is_empty(),
            "asleep"
        );
        let moving: Vec<Bin> = (-1..6).map(|k| (DAY0 + k * 60, 3.5)).collect();
        assert!(slots(&r, &cx(&[], &moving, &[])).is_empty(), "active");
        let earlier = [(DAY0 - 600, 3.5), (DAY0 - 540, 1.0)];
        assert_eq!(
            slots(&r, &cx(&[], &earlier, &[])).len(),
            1,
            "an old effort is over"
        );
        assert!(
            slots(&r[..1], &cx(&[], &[], &[])).is_empty(),
            "six intervals are too few"
        );
    }

    #[test]
    fn states_by_z() {
        assert_eq!(
            [1.2, 0.3, -0.3, -1.0].map(state),
            ["stressed", "engaged", "relaxed", "restored"]
        );
        assert_eq!(
            [0.3, 0.5, 0.6, 0.7, 0.8].map(level),
            ["limited", "adequate", "solid", "strong", "exceptional"]
        );
    }

    #[test]
    fn no_readings_or_too_few_for_a_baseline() {
        let none = compute(&[], &cx(&[], &[], &[]));
        assert_eq!(none, Stress::default());
        let few = compute(&calm_days(1)[..30], &cx(&[], &[], &[]));
        assert_eq!(
            (few.missing, few.slots, few.slots_needed),
            (Some("baseline"), 10, MIN_BASELINE_SLOTS)
        );
        assert!(few.days.is_empty());
    }

    #[test]
    fn a_tense_afternoon_against_calm_days() {
        let mut r = calm_days(6);
        // Day 6: calm morning, then two hours at 100 bpm with little variation.
        let d6 = DAY0 + 6 * DAY_S;
        for s in 0..16 {
            r.extend(slot(d6 + 8 * 3600 + s * SLOT_S, 800.0, 25.0));
        }
        for s in 0..8 {
            r.extend(slot(d6 + 14 * 3600 + s * SLOT_S, 600.0, 4.0));
        }
        // And an hour lower and steadier than usual: restored.
        for s in 0..4 {
            r.extend(slot(d6 + 17 * 3600 + s * SLOT_S, 900.0, 45.0));
        }
        let out = compute(&r, &cx(&[], &[], &[]));
        assert_eq!(out.missing, None);
        let day = out.days.last().unwrap();
        assert_eq!(day.date, "2025-12-08");
        assert_eq!(day.start, d6);
        assert_eq!(day.stressed_s, 2 * 3600);
        assert_eq!(day.restored_s, 3600);
        assert_eq!(day.measured_s, 7 * 3600);
        assert_eq!(
            day.summary,
            Some("stressful"),
            "two hours stressed, twice the restored hour"
        );
        assert_eq!(day.slots.len(), 28);
        assert!(day.slots.iter().all(|s| s.start >= d6));
        let b = out.baseline.unwrap();
        assert!((b.hr - 75.4).abs() < 1.0, "{b:?}");
        assert_eq!(out.days[0].summary, Some("normal"));
    }

    #[test]
    fn days_follow_the_local_clock() {
        // 23:30 UTC is the next day in UTC+1.
        let r = calm_days(2);
        let plus_one: &dyn Fn(i64) -> i64 = &|_| 3600;
        let out = compute(
            &r,
            &Context {
                utc_offset_s: plus_one,
                ..cx(&[], &[], &[])
            },
        );
        assert_eq!(out.days[0].date, "2025-12-02");
        assert_eq!(out.days[0].start, DAY0 - 3600);
    }

    #[test]
    fn resilience_from_sleep_and_daytime() {
        let nights: Vec<(i64, f64)> = (0..8).map(|d| (DAY0 + d * DAY_S + 7 * 3600, 0.8)).collect();
        let out = compute(&calm_days(8), &cx(&[], &[], &nights));
        let r = out.resilience.unwrap();
        assert_eq!(r.sleep_recovery, 0.8);
        assert!(!r.provisional);
        let d = r.daytime_recovery.unwrap();
        assert!((0.0..=1.0).contains(&d));
        assert_eq!(r.index, round2((0.8 + d) / 2.0));
        assert_eq!(r.days, 8);
        assert_eq!(out.days[0].sleep_recovery, Some(0.8));

        // Sleep alone: provisional; under a week of nights: none.
        let sleep_only = compute(&[], &cx(&[], &[], &nights));
        let r = sleep_only.resilience.unwrap();
        assert!(r.provisional);
        assert_eq!((r.index, r.level), (0.8, "exceptional"));
        assert!(compute(&[], &cx(&[], &[], &nights[..6]))
            .resilience
            .is_none());
    }

    #[test]
    fn a_day_is_stressful_or_restored_by_its_balance() {
        let day = |stressed_s, restored_s, measured_s| Day {
            date: String::new(),
            start: 0,
            stressed_s,
            engaged_s: 0,
            relaxed_s: 0,
            restored_s,
            measured_s,
            summary: None,
            sleep_recovery: None,
            slots: vec![],
        };
        assert_eq!(summary(&day(3600, 900, 7200)), Some("stressful"));
        assert_eq!(summary(&day(900, 3600, 7200)), Some("restored"));
        assert_eq!(summary(&day(900, 900, 7200)), Some("normal"));
        assert_eq!(summary(&day(900, 0, 2700)), None, "under an hour");
    }
}
