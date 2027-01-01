//! VO2 max, ml/kg/min: estimated from resting heart rate and age, or
//! measured by a watch (Health Connect).
//!
//! The estimate is the heart-rate ratio method (Uth, Sørensen, Overgaard &
//! Pedersen, 2004): `VO2max ≈ 15.3 × HRmax / HRrest`, with `HRmax = 208 −
//! 0.7 × age` (Tanaka, Monahan & Seals, 2001). Resting heart rate is the
//! median of the nightly lowest over the last [`WINDOW_DAYS`] days, at least
//! [`MIN_NIGHTS`] nights; age is the ring profile's. It is a population
//! formula: typically within 10–15 % for one person, better for following a
//! trend than as one number.
//!
//! A measurement from the last [`MEASURED_FRESH_DAYS`] days, when there is
//! one, is the current value; the estimate stays beside it. Pure.

use serde::Serialize;

use crate::health::Vo2Reading;
use crate::nights::Summary;
use crate::profile::Profile;

pub const WINDOW_DAYS: i64 = 14;
pub const MIN_NIGHTS: usize = 3;
pub const MEASURED_FRESH_DAYS: i64 = 180;
const DAY: i64 = 86_400;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Estimate {
    pub value: f64,
    /// The resting heart rate it rests on (bpm), and over how many nights.
    pub resting_hr: f64,
    pub nights: usize,
    pub hr_max: f64,
    pub age: f64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Current {
    pub value: f64,
    /// `measured` (Health Connect) or `estimate`.
    pub source: &'static str,
    pub time: i64,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Vo2Max {
    pub current: Option<Current>,
    /// The newest estimate, with what it rests on.
    pub estimate: Option<Estimate>,
    /// The estimate night by night (the night's start, value), oldest first.
    pub estimates: Vec<(i64, f64)>,
    /// Health Connect's measurements, oldest first.
    pub measured: Vec<Vo2Reading>,
    /// The middle of the range for the profile's age (and sex, when set).
    pub typical: Option<f64>,
    /// `low`, `below_average`, `average`, `above_average` or `high`
    /// against `typical`.
    pub level: Option<&'static str>,
    /// Why there is no estimate: `age` (the ring's profile has none) or
    /// `nights` (too few nights with a resting heart rate yet).
    pub missing: Option<&'static str>,
}

/// `15.3 × HRmax / HRrest`, HRmax by Tanaka.
pub fn heart_rate_ratio(age: f64, resting_hr: f64) -> f64 {
    15.3 * hr_max(age) / resting_hr
}

pub fn hr_max(age: f64) -> f64 {
    208.0 - 0.7 * age
}

/// The median VO2 max by age, from the ACSM's normative tables (50th
/// percentile; men, women). The mean of the two when sex is unknown.
pub fn typical(age: f64, sex: Option<char>) -> f64 {
    const BANDS: [(f64, f64, f64); 6] = [
        (30.0, 42.5, 36.0),
        (40.0, 41.0, 34.0),
        (50.0, 38.5, 32.0),
        (60.0, 35.0, 29.0),
        (70.0, 31.5, 26.5),
        (f64::INFINITY, 28.5, 24.5),
    ];
    let (_, men, women) = BANDS
        .iter()
        .copied()
        .find(|b| age < b.0)
        .unwrap_or(BANDS[5]);
    match sex {
        Some('M') => men,
        Some('F') => women,
        _ => (men + women) / 2.0,
    }
}

/// Where `value` stands against `typical`.
pub fn level(value: f64, typical: f64) -> &'static str {
    match value / typical {
        r if r < 0.85 => "low",
        r if r < 0.95 => "below_average",
        r if r <= 1.05 => "average",
        r if r <= 1.15 => "above_average",
        _ => "high",
    }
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

/// VO2 max from the nights (oldest first), the ring's profile and Health
/// Connect's measurements; `now` decides what is fresh.
pub fn compute(
    nights: &[Summary],
    profile: Option<&Profile>,
    measured: &[Vo2Reading],
    now: i64,
) -> Vo2Max {
    let age = profile.and_then(|p| p.age);
    let sex = profile.and_then(|p| p.sex);
    let mut out = Vo2Max {
        measured: measured.to_vec(),
        ..Vo2Max::default()
    };
    let lowest: Vec<(i64, f64)> = nights
        .iter()
        .filter_map(|n| {
            n.hr_lowest
                .filter(|h| (25.0..=120.0).contains(h))
                .map(|h| (n.start_unix, h))
        })
        .collect();
    match age {
        None => out.missing = Some("age"),
        Some(age) => {
            for (i, &(t, _)) in lowest.iter().enumerate() {
                let mut window: Vec<f64> = lowest[..=i]
                    .iter()
                    .filter(|(s, _)| *s > t - WINDOW_DAYS * DAY)
                    .map(|p| p.1)
                    .collect();
                if window.len() < MIN_NIGHTS {
                    continue;
                }
                let nights = window.len();
                let rhr = median(&mut window);
                let value = round1(heart_rate_ratio(age, rhr));
                out.estimates.push((t, value));
                out.estimate = Some(Estimate {
                    value,
                    resting_hr: round1(rhr),
                    nights,
                    hr_max: round1(hr_max(age)),
                    age,
                });
            }
            if out.estimate.is_none() {
                out.missing = Some("nights");
            }
        }
    }
    let fresh = measured
        .iter()
        .rev()
        .find(|m| m.time > now - MEASURED_FRESH_DAYS * DAY);
    out.current = match (fresh, &out.estimate) {
        (Some(m), _) => Some(Current {
            value: m.value,
            source: "measured",
            time: m.time,
        }),
        (None, Some(e)) => Some(Current {
            value: e.value,
            source: "estimate",
            time: out.estimates.last().map_or(now, |p| p.0),
        }),
        _ => None,
    };
    if let (Some(age), Some(c)) = (age, &out.current) {
        let t = typical(age, sex);
        out.typical = Some(t);
        out.level = Some(level(c.value, t));
    }
    out
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nights::Baselines;

    const T0: i64 = 1_764_630_000;

    fn night(day: i64, hr: Option<f64>) -> Summary {
        let start = T0 + day * DAY;
        Summary {
            id: start,
            kind: Default::default(),
            source: "ring",
            start_unix: start,
            end_unix: start + 8 * 3600,
            time_in_bed_s: 8 * 3600,
            total_sleep_s: None,
            efficiency: None,
            stages_source: None,
            deep_s: None,
            light_s: None,
            rem_s: None,
            awake_s: None,
            sleep_score: None,
            readiness_score: None,
            hr_lowest: hr,
            hr_average: None,
            hrv_average: None,
            temperature: None,
            temperature_deviation: None,
            spo2_average: None,
            breathing_dips_per_hour: None,
            baselines: Baselines::default(),
        }
    }

    fn profile(age: Option<f64>, sex: Option<char>) -> Profile {
        Profile {
            age,
            weight_kg: Some(75.0),
            height_cm: Some(180.0),
            sex,
        }
    }

    #[test]
    fn the_heart_rate_ratio() {
        // 40 years: HRmax 180; at 50 bpm resting, 15.3 × 3.6.
        assert_eq!(hr_max(40.0), 180.0);
        assert!((heart_rate_ratio(40.0, 50.0) - 55.08).abs() < 1e-9);
    }

    #[test]
    fn typical_values_and_levels() {
        assert_eq!(typical(25.0, Some('M')), 42.5);
        assert_eq!(typical(45.0, Some('F')), 32.0);
        assert_eq!(typical(80.0, None), 26.5);
        assert_eq!(level(40.0, 40.0), "average");
        assert_eq!(level(33.0, 40.0), "low");
        assert_eq!(level(37.0, 40.0), "below_average");
        assert_eq!(level(45.0, 40.0), "above_average");
        assert_eq!(level(50.0, 40.0), "high");
    }

    #[test]
    fn estimated_from_the_median_of_recent_nights() {
        let nights: Vec<Summary> = [52.0, 48.0, 50.0, 200.0, 49.0]
            .iter()
            .enumerate()
            .map(|(d, &h)| night(d as i64, Some(h)))
            .chain([night(5, None)])
            .collect();
        let v = compute(
            &nights,
            Some(&profile(Some(40.0), Some('M'))),
            &[],
            T0 + 10 * DAY,
        );
        // From the third night on; the 200 bpm artefact is left out.
        assert_eq!(v.estimates.len(), 2);
        let e = v.estimate.unwrap();
        assert_eq!((e.resting_hr, e.nights), (49.5, 4));
        assert_eq!(e.value, 55.6);
        let c = v.current.unwrap();
        assert_eq!((c.source, c.value), ("estimate", 55.6));
        assert_eq!(v.typical, Some(38.5));
        assert_eq!(v.level, Some("high"));
        assert_eq!(v.missing, None);
    }

    #[test]
    fn old_nights_leave_the_window() {
        let nights = vec![
            night(0, Some(40.0)),
            night(1, Some(40.0)),
            night(30, Some(60.0)),
            night(31, Some(60.0)),
            night(32, Some(60.0)),
        ];
        let v = compute(
            &nights,
            Some(&profile(Some(40.0), None)),
            &[],
            T0 + 40 * DAY,
        );
        assert_eq!(v.estimate.unwrap().resting_hr, 60.0);
    }

    #[test]
    fn a_fresh_measurement_comes_first() {
        let nights: Vec<Summary> = (0..3).map(|d| night(d, Some(50.0))).collect();
        let m = [
            Vo2Reading {
                time: T0 - 400 * DAY,
                value: 40.0,
            },
            Vo2Reading {
                time: T0,
                value: 47.0,
            },
        ];
        let v = compute(
            &nights,
            Some(&profile(Some(40.0), Some('F'))),
            &m,
            T0 + 3 * DAY,
        );
        let c = v.current.unwrap();
        assert_eq!((c.source, c.value, c.time), ("measured", 47.0, T0));
        assert!(v.estimate.is_some(), "kept beside it");
        assert_eq!(v.measured.len(), 2);

        // A stale one alone: the estimate.
        let v = compute(
            &nights,
            Some(&profile(Some(40.0), None)),
            &m[..1],
            T0 + 3 * DAY,
        );
        assert_eq!(v.current.unwrap().source, "estimate");
    }

    #[test]
    fn what_is_missing_is_said() {
        let nights: Vec<Summary> = (0..5).map(|d| night(d, Some(50.0))).collect();
        let v = compute(&nights, None, &[], T0);
        assert_eq!((v.missing, v.current.is_none()), (Some("age"), true));
        let v = compute(&nights[..2], Some(&profile(Some(30.0), None)), &[], T0);
        assert_eq!(v.missing, Some("nights"));
        // A measurement still shows without an age: no level then.
        let m = [Vo2Reading {
            time: T0,
            value: 45.0,
        }];
        let v = compute(&nights, None, &m, T0);
        assert_eq!(v.current.unwrap().source, "measured");
        assert_eq!(v.level, None);
    }
}
