//! Sleep and readiness scores, 0–100, from what the timeline and activity
//! already hold.
//!
//! The shape is the one upstream recovered (`docs/algorithms/score-weights.md`):
//! a score is the weighted mean of contributor sub-scores, each a curve of
//! one measured value, with the weights regressed from Oura exports. The
//! curves are not: upstream fits them per person from an Oura Trends export
//! (`tools/calibrate_scores.py`) and ships none, so the [`curves`] here are
//! Open Ring's own, written down from what each contributor rewards (seven
//! to nine hours of sleep, a quick but not instant sleep onset, a sleep
//! midpoint near 03:00, resting heart rate and HRV at or better than usual…).
//! The numbers are Open Ring's, comparable night to night, not Oura's.
//!
//! A contributor without its input (no baseline yet, no activity) is left
//! out and the others reweighted; the score says it is provisional then.
//! Pure: [`apply`] takes the nights, the ring's activity and the local UTC
//! offset as a function, so tests choose the time zone.

use serde::Serialize;

use crate::activity::Activity;
use crate::nights::{Night, Stages};

/// Bedtimes shorter than this are not scored: too little of a night. (In
/// the daytime they are naps, [`crate::naps`], which never come here.)
pub const MIN_NIGHT_S: i64 = 3 * 3600;
/// A score needs at least this much of its weight present.
const MIN_WEIGHT: u32 = 50;
/// Earlier nights a baseline must rest on before it is trusted.
const MATURE_NIGHTS: usize = 14;
/// A day counts for activity when the ring was worn this long.
const MIN_WORN_S: i64 = 8 * 3600;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Contributor {
    /// `total_sleep`, `efficiency`, … (see [`sleep`] and [`readiness`]).
    pub key: &'static str,
    /// Its weight in the score, out of 100.
    pub weight: u32,
    /// Its sub-score, 0–100; `None` when its input is missing.
    pub score: Option<u32>,
    /// The measured value the sub-score comes from, in the unit its key
    /// documents; `None` when missing.
    pub value: Option<f64>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Score {
    pub score: u32,
    pub contributors: Vec<Contributor>,
    /// Some contributor is missing, or a baseline is still maturing.
    pub provisional: bool,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Scores {
    pub sleep: Option<Score>,
    pub readiness: Option<Score>,
}

/// A contributor's curve: straight lines between knots, flat beyond them.
#[derive(Clone, Copy, Debug)]
pub struct Curve(pub &'static [(f64, f64)]);

impl Curve {
    pub fn at(&self, x: f64) -> f64 {
        let k = self.0;
        let (first, last) = (k[0], k[k.len() - 1]);
        if x <= first.0 {
            return first.1;
        }
        if x >= last.0 {
            return last.1;
        }
        let i = k.partition_point(|p| p.0 <= x);
        let (a, b) = (k[i - 1], k[i]);
        a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0)
    }

    fn score(&self, x: f64) -> u32 {
        self.at(x).round().clamp(0.0, 100.0) as u32
    }
}

/// Open Ring's contributor curves. Durations in hours, fractions 0–1.
pub mod curves {
    use super::Curve;

    /// Hours asleep.
    pub const TOTAL_SLEEP: Curve = Curve(&[
        (3.0, 0.0),
        (5.0, 35.0),
        (6.0, 60.0),
        (7.0, 85.0),
        (8.0, 100.0),
    ]);
    /// Time asleep over time in bed.
    pub const EFFICIENCY: Curve = Curve(&[
        (0.55, 0.0),
        (0.7, 40.0),
        (0.8, 70.0),
        (0.85, 85.0),
        (0.9, 100.0),
    ]);
    /// Hours of REM.
    pub const REM: Curve = Curve(&[
        (0.0, 0.0),
        (0.5, 35.0),
        (1.0, 70.0),
        (1.5, 92.0),
        (1.75, 100.0),
    ]);
    /// Hours of deep sleep.
    pub const DEEP: Curve = Curve(&[
        (0.0, 0.0),
        (0.33, 35.0),
        (0.75, 70.0),
        (1.25, 92.0),
        (1.5, 100.0),
    ]);
    /// Hours to fall asleep: both an instant onset (a sign of sleep debt)
    /// and a long one cost.
    pub const LATENCY: Curve = Curve(&[
        (0.0, 60.0),
        (0.083, 90.0),
        (0.167, 100.0),
        (0.333, 100.0),
        (0.5, 80.0),
        (0.75, 50.0),
        (1.0, 25.0),
        (1.5, 0.0),
    ]);
    /// Awake after falling asleep, as a share of the time in bed.
    pub const WAKE_SHARE: Curve = Curve(&[
        (0.0, 100.0),
        (0.05, 85.0),
        (0.1, 65.0),
        (0.2, 35.0),
        (0.3, 10.0),
    ]);
    /// Awakenings in the night.
    pub const WAKE_UPS: Curve = Curve(&[
        (0.0, 100.0),
        (3.0, 90.0),
        (6.0, 70.0),
        (10.0, 40.0),
        (15.0, 10.0),
    ]);
    /// Hours between the sleep midpoint and 03:00 local.
    pub const MIDPOINT: Curve = Curve(&[
        (0.0, 100.0),
        (1.0, 95.0),
        (2.0, 80.0),
        (3.0, 55.0),
        (4.0, 30.0),
        (5.0, 10.0),
    ]);
    /// Hours the midpoint moved from the past week's: points off timing.
    pub const IRREGULARITY: Curve = Curve(&[(0.5, 0.0), (1.0, 5.0), (2.0, 20.0), (3.0, 35.0)]);

    /// Lowest heart rate minus its baseline, bpm.
    pub const RESTING_HR: Curve = Curve(&[
        (-3.0, 100.0),
        (0.0, 92.0),
        (3.0, 70.0),
        (6.0, 45.0),
        (10.0, 15.0),
    ]);
    /// The last three nights' HRV over its baseline.
    pub const HRV_BALANCE: Curve = Curve(&[
        (0.6, 10.0),
        (0.8, 45.0),
        (0.9, 70.0),
        (1.0, 90.0),
        (1.1, 100.0),
    ]);
    /// The temperature deviation's size, °C.
    pub const TEMPERATURE: Curve = Curve(&[
        (0.0, 100.0),
        (0.3, 95.0),
        (0.5, 80.0),
        (1.0, 40.0),
        (1.5, 10.0),
    ]);
    /// Mean hours asleep over the last two weeks.
    pub const SLEEP_BALANCE: Curve = Curve(&[
        (5.0, 10.0),
        (6.0, 40.0),
        (7.0, 75.0),
        (7.5, 90.0),
        (8.0, 100.0),
    ]);
    /// Where in the night heart rate bottomed out (0 start, 1 end): early is
    /// recovered.
    pub const RECOVERY: Curve = Curve(&[
        (0.5, 100.0),
        (0.6, 85.0),
        (0.7, 65.0),
        (0.8, 45.0),
        (0.9, 25.0),
        (1.0, 10.0),
    ]);
    /// Active MET-minutes (above rest) in a day: too little and too much cost.
    pub const DAY_ACTIVITY: Curve = Curve(&[
        (0.0, 30.0),
        (100.0, 55.0),
        (200.0, 80.0),
        (300.0, 95.0),
        (400.0, 100.0),
        (1000.0, 100.0),
        (1600.0, 80.0),
        (2200.0, 60.0),
    ]);
}

/// What the sleep score reads from one night.
#[derive(Clone, Debug, PartialEq)]
pub struct SleepInputs {
    pub time_in_bed_s: i64,
    pub total_sleep_s: u32,
    pub efficiency: f64,
    pub rem_s: u32,
    pub deep_s: u32,
    pub onset_latency_s: u32,
    pub waso_s: u32,
    pub wake_count: u32,
    /// Local clock hour of the sleep midpoint, 12–36 (03:00 is 27).
    pub midpoint_h: f64,
    /// Hours from the past week's mean midpoint; `None` without one.
    pub irregularity_h: Option<f64>,
}

impl SleepInputs {
    pub fn of(
        stages: &Stages,
        time_in_bed_s: i64,
        midpoint_h: f64,
        irregularity_h: Option<f64>,
    ) -> SleepInputs {
        SleepInputs {
            time_in_bed_s,
            total_sleep_s: stages.total_sleep_s,
            efficiency: stages.efficiency,
            rem_s: stages.rem_s,
            deep_s: stages.deep_s,
            onset_latency_s: stages.onset_latency_s,
            waso_s: stages.waso_s,
            wake_count: stages.wake_count,
            midpoint_h,
            irregularity_h,
        }
    }
}

fn hours(s: impl Into<f64>) -> f64 {
    s.into() / 3600.0
}

fn present(key: &'static str, weight: u32, curve: &Curve, value: f64) -> Contributor {
    Contributor {
        key,
        weight,
        score: Some(curve.score(value)),
        value: Some(round2(value)),
    }
}

fn missing(key: &'static str, weight: u32) -> Contributor {
    Contributor {
        key,
        weight,
        score: None,
        value: None,
    }
}

fn maybe(key: &'static str, weight: u32, curve: &Curve, value: Option<f64>) -> Contributor {
    match value {
        Some(v) if v.is_finite() => present(key, weight, curve, v),
        _ => missing(key, weight),
    }
}

/// The sleep score. Contributors and their values: `total_sleep` (h),
/// `efficiency` (0–1), `restfulness` (awake share after onset), `rem` (h),
/// `deep` (h), `latency` (h), `timing` (midpoint hours from 03:00).
pub fn sleep(i: &SleepInputs) -> Score {
    let wake_share = i.waso_s as f64 / i.time_in_bed_s.max(1) as f64;
    let restful =
        0.6 * curves::WAKE_SHARE.at(wake_share) + 0.4 * curves::WAKE_UPS.at(i.wake_count as f64);
    let from_three = (i.midpoint_h - 27.0).abs();
    let timing = curves::MIDPOINT.at(from_three)
        - i.irregularity_h.map_or(0.0, |h| curves::IRREGULARITY.at(h));
    let contributors = vec![
        present(
            "total_sleep",
            35,
            &curves::TOTAL_SLEEP,
            hours(i.total_sleep_s),
        ),
        Contributor {
            key: "restfulness",
            weight: 15,
            score: Some(restful.round().clamp(0.0, 100.0) as u32),
            value: Some(round2(wake_share)),
        },
        present("efficiency", 10, &curves::EFFICIENCY, i.efficiency),
        present("rem", 10, &curves::REM, hours(i.rem_s)),
        present("deep", 10, &curves::DEEP, hours(i.deep_s)),
        present("latency", 10, &curves::LATENCY, hours(i.onset_latency_s)),
        Contributor {
            key: "timing",
            weight: 10,
            score: Some(timing.round().clamp(0.0, 100.0) as u32),
            value: Some(round2(from_three)),
        },
    ];
    let provisional = i.irregularity_h.is_none();
    combine(contributors, provisional).expect("every sleep contributor is present")
}

/// What the readiness score reads: the night, its baselines, recent nights
/// and the ring's activity before it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadinessInputs {
    pub sleep_score: Option<u32>,
    /// Lowest heart rate minus its baseline.
    pub resting_hr_delta: Option<f64>,
    /// The last three nights' HRV over its baseline.
    pub hrv_ratio: Option<f64>,
    pub temperature_deviation: Option<f64>,
    /// Mean hours asleep over the last two weeks.
    pub sleep_balance_h: Option<f64>,
    /// Where in the night heart rate bottomed out, 0–1.
    pub recovery_at: Option<f64>,
    /// Active MET-minutes in the 24 hours before bedtime.
    pub previous_day: Option<f64>,
    /// Mean active MET-minutes a day over the two weeks before.
    pub activity_balance: Option<f64>,
    /// The fewest earlier nights a baseline above rests on.
    pub baseline_nights: usize,
}

/// The readiness score. Contributors and their values: `resting_hr` (bpm
/// over usual), `previous_night` (its sleep score), `hrv_balance` (ratio to
/// usual), `temperature` (°C from usual), `sleep_balance` (h a night),
/// `previous_day` and `activity_balance` (active MET-minutes), `recovery`
/// (where heart rate bottomed out, 0–1 of the night).
pub fn readiness(i: &ReadinessInputs) -> Option<Score> {
    let previous_night = match i.sleep_score {
        Some(s) => Contributor {
            key: "previous_night",
            weight: 15,
            score: Some(s),
            value: Some(s as f64),
        },
        None => missing("previous_night", 15),
    };
    let contributors = vec![
        maybe("resting_hr", 17, &curves::RESTING_HR, i.resting_hr_delta),
        previous_night,
        maybe("hrv_balance", 15, &curves::HRV_BALANCE, i.hrv_ratio),
        maybe(
            "temperature",
            13,
            &curves::TEMPERATURE,
            i.temperature_deviation.map(f64::abs),
        ),
        maybe(
            "sleep_balance",
            12,
            &curves::SLEEP_BALANCE,
            i.sleep_balance_h,
        ),
        maybe("previous_day", 10, &curves::DAY_ACTIVITY, i.previous_day),
        maybe("recovery", 10, &curves::RECOVERY, i.recovery_at),
        maybe(
            "activity_balance",
            8,
            &curves::DAY_ACTIVITY,
            i.activity_balance,
        ),
    ];
    let mut score = combine(contributors, i.baseline_nights < MATURE_NIGHTS)?;
    // The temperature contributor keeps its value's sign for display.
    if let Some(c) = score
        .contributors
        .iter_mut()
        .find(|c| c.key == "temperature")
    {
        c.value = i.temperature_deviation.map(round2);
    }
    Some(score)
}

/// The weighted mean of the present contributors, `None` under
/// [`MIN_WEIGHT`]; provisional when one is missing or `immature`.
pub fn combine(contributors: Vec<Contributor>, immature: bool) -> Option<Score> {
    let (sum, weight) = contributors
        .iter()
        .filter_map(|c| c.score.map(|s| (s * c.weight, c.weight)))
        .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    if weight < MIN_WEIGHT {
        return None;
    }
    let provisional = immature || contributors.iter().any(|c| c.score.is_none());
    Some(Score {
        score: (sum as f64 / weight as f64).round() as u32,
        contributors,
        provisional,
    })
}

/// Local clock hour of `unix`, 12–36: hours before noon count as the night
/// before's, so 03:00 is 27.
pub fn night_hour(unix: i64, utc_offset_s: i64) -> f64 {
    let h = (unix + utc_offset_s).rem_euclid(86_400) as f64 / 3600.0;
    if h < 12.0 {
        h + 24.0
    } else {
        h
    }
}

/// Hours between `h` and the circular mean of `past` (clock hours), on a
/// 24-hour circle.
pub fn circular_distance(h: f64, past: &[f64]) -> Option<f64> {
    if past.is_empty() {
        return None;
    }
    let rad = |h: f64| h * std::f64::consts::PI / 12.0;
    let (s, c) = past.iter().fold((0.0, 0.0), |(s, c), &p| {
        (s + rad(p).sin(), c + rad(p).cos())
    });
    let mean = s.atan2(c).rem_euclid(2.0 * std::f64::consts::PI) * 12.0 / std::f64::consts::PI;
    let d = (h.rem_euclid(24.0) - mean).abs();
    Some(d.min(24.0 - d))
}

/// Where in the night heart rate bottomed out, 0 (start) to 1 (end), from its
/// 5-minute series smoothed over three points.
pub fn recovery_at(hr: &[(i64, f64)], start: i64, end: i64) -> Option<f64> {
    if hr.len() < 6 || end <= start {
        return None;
    }
    let smooth: Vec<(i64, f64)> = hr
        .windows(3)
        .map(|w| (w[1].0, (w[0].1 + w[1].1 + w[2].1) / 3.0))
        .collect();
    let lowest = smooth.iter().min_by(|a, b| a.1.total_cmp(&b.1))?;
    Some(((lowest.0 - start) as f64 / (end - start) as f64).clamp(0.0, 1.0))
}

/// Active MET-minutes (above rest) per span `[from, to)`, and whether the
/// ring was worn long enough in it to count.
fn active_minutes(activity: &Activity, from: i64, to: i64) -> Option<f64> {
    let (mut worn, mut excess) = (0, 0.0);
    for b in activity
        .buckets
        .iter()
        .filter(|b| b.start >= from && b.start < to)
    {
        worn += b.worn_s;
        excess += (b.met_minutes - b.worn_s as f64 / 60.0).max(0.0);
    }
    (worn >= MIN_WORN_S).then_some(excess)
}

/// Scores every night (oldest first, baselines applied) in place: the sleep
/// score where it has stages, readiness where enough of its inputs exist.
/// A short one (under [`MIN_NIGHT_S`]) gets neither, and naps aren't nights:
/// they are not passed in. `utc_offset_s` gives the local offset at a time.
pub fn apply(nights: &mut [Night], activity: &Activity, utc_offset_s: &dyn Fn(i64) -> i64) {
    let mut midpoints: Vec<f64> = Vec::new();
    let mut sleeps: Vec<(i64, u32)> = Vec::new();
    let mut hrvs: Vec<f64> = Vec::new();
    for n in nights.iter_mut() {
        let s = &n.summary;
        if s.time_in_bed_s < MIN_NIGHT_S {
            continue;
        }
        let (start, end) = (s.start_unix, s.end_unix);
        let mid = start + (end - start) / 2;
        let hour = night_hour(mid, utc_offset_s(mid));
        let recent: Vec<f64> = midpoints.iter().rev().take(7).copied().collect();
        let sleep = n.stages.as_ref().map(|st| {
            self::sleep(&SleepInputs::of(
                st,
                s.time_in_bed_s,
                hour,
                circular_distance(hour, &recent),
            ))
        });
        midpoints.push(hour);

        if let Some(t) = s.total_sleep_s {
            sleeps.push((start, t));
        }
        let fortnight: Vec<f64> = sleeps
            .iter()
            .filter(|(t, _)| *t > start - 14 * 86_400)
            .map(|(_, s)| hours(*s))
            .collect();
        let b = &s.baselines;
        let hrv_ratio = match (s.hrv_average, b.hrv_average) {
            (Some(h), Some(base)) if base.mean > 0.0 => {
                let last: Vec<f64> = hrvs.iter().rev().take(2).copied().chain([h]).collect();
                Some(last.iter().sum::<f64>() / last.len() as f64 / base.mean)
            }
            _ => None,
        };
        if let Some(h) = s.hrv_average {
            hrvs.push(h);
        }
        let balance_days: Vec<f64> = (1..=14)
            .filter_map(|d| active_minutes(activity, start - (d + 1) * 86_400, start - d * 86_400))
            .collect();
        let inputs = ReadinessInputs {
            sleep_score: sleep.as_ref().map(|s| s.score),
            resting_hr_delta: s.hr_lowest.zip(b.hr_lowest).map(|(h, base)| h - base.mean),
            hrv_ratio,
            temperature_deviation: s.temperature_deviation,
            sleep_balance_h: (fortnight.len() >= 3)
                .then(|| fortnight.iter().sum::<f64>() / fortnight.len() as f64),
            recovery_at: recovery_at(&n.series.hr.points, start, end),
            previous_day: active_minutes(activity, start - 86_400, start),
            activity_balance: (balance_days.len() >= 3)
                .then(|| balance_days.iter().sum::<f64>() / balance_days.len() as f64),
            baseline_nights: [b.hr_lowest, b.hrv_average, b.temperature]
                .iter()
                .map(|b| b.map_or(0, |b| b.nights))
                .min()
                .unwrap_or(0),
        };
        let readiness = readiness(&inputs);
        let summary = &mut n.summary;
        summary.sleep_score = sleep.as_ref().map(|s| s.score);
        summary.readiness_score = readiness.as_ref().map(|s| s.score);
        n.scores = Scores { sleep, readiness };
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Bucket;
    use crate::nights::{stages_of, Baseline, Baselines, NightSeries, Series, Summary};

    #[test]
    fn curves_interpolate_and_clamp() {
        let c = Curve(&[(0.0, 0.0), (10.0, 100.0)]);
        assert_eq!(c.at(-5.0), 0.0);
        assert_eq!(c.at(2.5), 25.0);
        assert_eq!(c.at(99.0), 100.0);
        assert_eq!(curves::TOTAL_SLEEP.at(7.5), 92.5);
        assert_eq!(curves::LATENCY.at(0.25), 100.0);
        assert!(
            curves::LATENCY.at(0.0) < curves::LATENCY.at(0.1),
            "instant onset costs"
        );
    }

    #[test]
    fn every_curve_stays_in_range_and_sorted() {
        use curves::*;
        for c in [
            TOTAL_SLEEP,
            EFFICIENCY,
            REM,
            DEEP,
            LATENCY,
            WAKE_SHARE,
            WAKE_UPS,
            MIDPOINT,
            IRREGULARITY,
            RESTING_HR,
            HRV_BALANCE,
            TEMPERATURE,
            SLEEP_BALANCE,
            RECOVERY,
            DAY_ACTIVITY,
        ] {
            assert!(c.0.windows(2).all(|w| w[0].0 < w[1].0), "{c:?}");
            assert!(c.0.iter().all(|p| (0.0..=100.0).contains(&p.1)), "{c:?}");
        }
    }

    fn good_night() -> SleepInputs {
        SleepInputs {
            time_in_bed_s: 8 * 3600 + 1800,
            total_sleep_s: 8 * 3600,
            efficiency: 0.94,
            rem_s: 7200,
            deep_s: 5400,
            onset_latency_s: 600,
            waso_s: 600,
            wake_count: 2,
            midpoint_h: 27.0,
            irregularity_h: Some(0.2),
        }
    }

    #[test]
    fn a_good_night_scores_high_and_a_short_one_low() {
        let s = sleep(&good_night());
        assert!(s.score >= 95, "{s:?}");
        assert!(!s.provisional);
        assert_eq!(s.contributors.iter().map(|c| c.weight).sum::<u32>(), 100);
        let short = sleep(&SleepInputs {
            total_sleep_s: 5 * 3600,
            rem_s: 2400,
            deep_s: 1800,
            ..good_night()
        });
        assert!(short.score < 70, "{short:?}");
        let total = short
            .contributors
            .iter()
            .find(|c| c.key == "total_sleep")
            .unwrap();
        assert_eq!((total.score, total.value), (Some(35), Some(5.0)));
    }

    #[test]
    fn late_and_irregular_nights_lose_timing() {
        let timing = |i: &SleepInputs| {
            sleep(i)
                .contributors
                .iter()
                .find(|c| c.key == "timing")
                .unwrap()
                .score
        };
        assert_eq!(timing(&good_night()), Some(100));
        let late = SleepInputs {
            midpoint_h: 30.0,
            ..good_night()
        };
        assert_eq!(timing(&late), Some(55));
        let shifted = SleepInputs {
            irregularity_h: Some(3.0),
            ..late.clone()
        };
        assert_eq!(timing(&shifted), Some(20));
        let first = SleepInputs {
            irregularity_h: None,
            ..good_night()
        };
        assert!(sleep(&first).provisional, "no week to compare with");
    }

    #[test]
    fn readiness_reweights_what_is_missing() {
        let all = ReadinessInputs {
            sleep_score: Some(90),
            resting_hr_delta: Some(-1.0),
            hrv_ratio: Some(1.05),
            temperature_deviation: Some(-0.1),
            sleep_balance_h: Some(7.8),
            recovery_at: Some(0.4),
            previous_day: Some(350.0),
            activity_balance: Some(420.0),
            baseline_nights: 14,
        };
        let r = readiness(&all).unwrap();
        assert!(r.score >= 90 && !r.provisional, "{r:?}");
        let temp = r
            .contributors
            .iter()
            .find(|c| c.key == "temperature")
            .unwrap();
        assert_eq!(temp.value, Some(-0.1), "the sign is kept for display");

        let early = ReadinessInputs {
            previous_day: None,
            activity_balance: None,
            baseline_nights: 3,
            ..all.clone()
        };
        let e = readiness(&early).unwrap();
        assert!(e.provisional);
        assert!(
            e.score.abs_diff(r.score) <= 3,
            "the rest reweighted: {} vs {}",
            e.score,
            r.score
        );

        let fevered = readiness(&ReadinessInputs {
            temperature_deviation: Some(1.2),
            resting_hr_delta: Some(8.0),
            hrv_ratio: Some(0.7),
            ..all.clone()
        })
        .unwrap();
        assert!(fevered.score < 70, "{fevered:?}");

        assert_eq!(
            readiness(&ReadinessInputs::default()),
            None,
            "nothing to go on"
        );
        let only_sleep = ReadinessInputs {
            sleep_score: Some(80),
            resting_hr_delta: Some(0.0),
            ..Default::default()
        };
        assert_eq!(
            readiness(&only_sleep),
            None,
            "32 of 100 weight is not enough"
        );
    }

    #[test]
    fn clock_hours_and_their_spread() {
        // 03:00 UTC, 02:00 local at -1 h, 22:00 the evening before.
        let t = 1_764_644_400; // 2025-12-02 03:00 UTC
        assert_eq!(night_hour(t, 0), 27.0);
        assert_eq!(night_hour(t, -3600), 26.0);
        assert_eq!(night_hour(t - 5 * 3600, 0), 22.0);
        assert_eq!(circular_distance(27.0, &[]), None);
        let d = circular_distance(25.0, &[23.0, 1.0]).unwrap();
        assert!((d - 1.0).abs() < 1e-9, "across midnight: {d}");
    }

    #[test]
    fn recovery_is_where_heart_rate_bottomed_out() {
        let start = 0;
        let hr: Vec<(i64, f64)> = (0..12)
            .map(|i| (i * 300, if i == 3 { 40.0 } else { 55.0 }))
            .collect();
        let at = recovery_at(&hr, start, 3600).unwrap();
        // The three-point mean is lowest around the dip (index 2, 3 or 4).
        assert!((0.15..=0.35).contains(&at), "{at}");
        assert_eq!(recovery_at(&hr[..4], start, 3600), None);
    }

    fn night_at(day: i64, stages: bool) -> Night {
        let start = 1_764_630_000 + day * 86_400; // 23:00 UTC
        let end = start + 8 * 3600;
        let codes: Vec<u8> = [
            vec![3; 20],
            vec![1; 400],
            vec![0; 180],
            vec![2; 240],
            vec![1; 120],
        ]
        .concat();
        let hr = (0..96)
            .map(|i| (start + i * 300, if i == 20 { 45.0 } else { 55.0 }))
            .collect();
        let base = |m| {
            (day > 0).then_some(Baseline {
                mean: m,
                nights: day as usize,
            })
        };
        let st = stages.then(|| stages_of(codes, "ring", end - start));
        Night {
            summary: Summary {
                id: start,
                kind: Default::default(),
                source: "ring",
                start_unix: start,
                end_unix: end,
                time_in_bed_s: end - start,
                total_sleep_s: st.as_ref().map(|s| s.total_sleep_s),
                efficiency: st.as_ref().map(|s| s.efficiency),
                stages_source: st.as_ref().map(|s| s.source),
                deep_s: None,
                light_s: None,
                rem_s: None,
                awake_s: None,
                sleep_score: None,
                readiness_score: None,
                hr_lowest: Some(46.0),
                hr_average: Some(52.0),
                hrv_average: Some(60.0),
                temperature: Some(35.4),
                temperature_deviation: (day > 0).then_some(0.1),
                spo2_average: None,
                breathing_dips_per_hour: None,
                baselines: Baselines {
                    hr_lowest: base(47.0),
                    hrv_average: base(58.0),
                    temperature: base(35.3),
                    total_sleep_s: None,
                },
            },
            stages: st,
            series: NightSeries {
                hr: Series { points: hr },
                ..Default::default()
            },
            scores: Scores::default(),
            spo2: None,
            oura: None,
        }
    }

    fn active_days(from: i64, days: i64) -> Activity {
        let mut a = Activity::default();
        for q in 0..days * 96 {
            a.buckets.push(Bucket {
                start: from + q * 900,
                worn_s: 900,
                // 1.5 MET on average: 7.5 active MET-minutes a quarter hour, 720 a day.
                met_minutes: 22.5,
                ..Default::default()
            });
        }
        a
    }

    #[test]
    fn apply_scores_nights_in_order() {
        let mut nights: Vec<Night> = (0..16).map(|d| night_at(d, d != 5)).collect();
        let first = nights[0].summary.start_unix;
        let activity = active_days(first - 86_400, 17);
        apply(&mut nights, &activity, &|_| 0);

        let n0 = &nights[0];
        let s0 = n0.scores.sleep.as_ref().unwrap();
        assert!(s0.provisional, "no earlier week for timing");
        assert_eq!(n0.summary.sleep_score, Some(s0.score));
        assert!(
            n0.scores.readiness.is_none(),
            "no baselines yet: too little to go on"
        );
        let r2 = nights[2].scores.readiness.as_ref().unwrap();
        assert!(r2.provisional, "baselines still maturing");

        let n5 = &nights[5];
        assert!(n5.scores.sleep.is_none(), "no stages, no sleep score");
        let r5 = n5.scores.readiness.as_ref().unwrap();
        let prev = r5
            .contributors
            .iter()
            .find(|c| c.key == "previous_night")
            .unwrap();
        assert_eq!(prev.score, None);

        let last = nights.last().unwrap();
        let r = last.scores.readiness.as_ref().unwrap();
        assert!(!r.provisional, "{r:?}");
        let c = |k: &str| r.contributors.iter().find(|c| c.key == k).unwrap().clone();
        assert_eq!(c("previous_day").value, Some(720.0));
        assert_eq!(c("activity_balance").value, Some(720.0));
        assert_eq!(c("resting_hr").value, Some(-1.0));
        assert!(c("recovery").value.unwrap() < 0.3);
        assert!(c("sleep_balance").value.is_some());
        assert_eq!(last.summary.readiness_score, Some(r.score));
    }

    #[test]
    fn a_short_bedtime_is_not_scored() {
        let mut short = night_at(0, true);
        short.summary.end_unix = short.summary.start_unix + 3600;
        short.summary.time_in_bed_s = 3600;
        let mut nights = vec![short];
        apply(&mut nights, &Activity::default(), &|_| 0);
        assert_eq!(nights[0].scores, Scores::default());
        assert_eq!(nights[0].summary.sleep_score, None);
    }
}
