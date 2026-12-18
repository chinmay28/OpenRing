//! Blood oxygen (SpO2) over a night, from the ring's raw readings.
//!
//! The ring's SpO2 measurement (on by default) mostly sends
//! `spo2_r_pi_event` (`0x8b`): per sample a red/infrared ratio `r` and a
//! perfusion index, not a percentage. Upstream documents the conversion
//! (`docs/spo2-calibration.md`, ported as `oura_analysis::ported::spo2::spo2_simple`):
//! `SpO2 = −13.4·r² − 5.1·r + 105.2` (Gen3/Ring 4 coefficients; the other
//! set differs by under 1 %), clamped to 85–100 as the app does. Where a ring
//! sends ready percentages (`spo2_event`, `0x6f`), those are used instead.
//!
//! Breathing disturbances are an estimate of Open Ring's: a *dip* is a
//! reading group at least [`DIP_POINTS`] below the median of the
//! [`DIP_BASELINE_S`] before it, counted once until SpO2 recovers. Dips per
//! hour read as `few` (< 5), `some` (< 15) or `frequent`. Not a diagnosis.

use oura_analysis::ported::spo2::spo2_simple;
use serde::Serialize;

/// Gen3 / Ring 4 calibration (upstream's `gen4`/`oreo`): `a + b·r + c·r²`.
const A: f64 = 105.2;
const B: f64 = -5.1;
const C: f64 = -13.4;
pub const DIP_POINTS: f64 = 3.0;
pub const DIP_BASELINE_S: i64 = 600;
/// A night needs this many readings for a summary.
const MIN_READINGS: usize = 20;

/// SpO2 % from one ratio, `None` for an empty reading.
pub fn percent(r: f64) -> Option<f64> {
    (r.is_finite() && r > 0.0).then(|| spo2_simple(r, A, B, C).clamp(85.0, 100.0))
}

/// One group of readings (one ring event) at its time: the readings' mean.
pub type Group = (i64, f64, usize);

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Spo2 {
    /// `percent` (the ring's own percentages) or `ratio` (converted here).
    pub source: &'static str,
    pub average: f64,
    /// The lowest 5-minute mean (a single reading is too noisy to be one).
    pub lowest: f64,
    /// Share of readings under 90 %.
    pub below_90: f64,
    pub readings: usize,
    pub dips: usize,
    pub dips_per_hour: f64,
    /// `few`, `some` or `frequent`.
    pub breathing: &'static str,
}

/// The night's SpO2 from its reading groups (any order) and every reading's
/// value; `hours` is the time in bed. `None` with too few readings.
pub fn summarize(
    source: &'static str,
    groups: &[Group],
    values: &[f64],
    lowest_5min: Option<f64>,
    hours: f64,
) -> Option<Spo2> {
    if values.len() < MIN_READINGS || groups.is_empty() {
        return None;
    }
    let average = values.iter().sum::<f64>() / values.len() as f64;
    let below = values.iter().filter(|v| **v < 90.0).count() as f64 / values.len() as f64;
    let dips = dips(groups);
    let per_hour = if hours > 0.0 {
        dips as f64 / hours
    } else {
        0.0
    };
    Some(Spo2 {
        source,
        average: round1(average),
        lowest: round1(lowest_5min.unwrap_or(average)),
        below_90: (below * 1000.0).round() / 1000.0,
        readings: values.len(),
        dips,
        dips_per_hour: round1(per_hour),
        breathing: breathing(per_hour),
    })
}

/// `few`, `some` or `frequent` dips per hour.
pub fn breathing(per_hour: f64) -> &'static str {
    if per_hour < 5.0 {
        "few"
    } else if per_hour < 15.0 {
        "some"
    } else {
        "frequent"
    }
}

/// Dips: a group [`DIP_POINTS`] under the median of the [`DIP_BASELINE_S`]
/// before it (at least three groups), once until it recovers to within one
/// point of that median.
pub fn dips(groups: &[Group]) -> usize {
    let mut g: Vec<Group> = groups.to_vec();
    g.sort_by_key(|x| x.0);
    let mut count = 0;
    let mut in_dip = false;
    for i in 0..g.len() {
        let (t, v, _) = g[i];
        let mut before: Vec<f64> = g[..i]
            .iter()
            .filter(|x| x.0 >= t - DIP_BASELINE_S)
            .map(|x| x.1)
            .collect();
        if before.len() < 3 {
            continue;
        }
        before.sort_by(f64::total_cmp);
        let median = before[before.len() / 2];
        if !in_dip && v <= median - DIP_POINTS {
            count += 1;
            in_dip = true;
        } else if in_dip && v >= median - 1.0 {
            in_dip = false;
        }
    }
    count
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratios_become_percentages() {
        // r = 0.5: 105.2 − 2.55 − 3.35 = 99.3
        assert!((percent(0.5).unwrap() - 99.3).abs() < 1e-9);
        assert!((percent(1.0).unwrap() - 86.7).abs() < 1e-9);
        assert_eq!(percent(3.0), Some(85.0), "clamped to the floor");
        assert_eq!(percent(0.0), None);
        assert_eq!(percent(f64::NAN), None);
    }

    fn steady(n: i64, v: f64) -> Vec<Group> {
        (0..n).map(|i| (i * 60, v, 10)).collect()
    }

    #[test]
    fn a_dip_counts_once_until_it_recovers() {
        let mut g = steady(10, 96.0);
        // Down for three minutes, then back.
        g.extend([
            (600, 92.0, 10),
            (660, 91.0, 10),
            (720, 92.5, 10),
            (780, 96.0, 10),
        ]);
        g.extend((14..20).map(|i| (i * 60, 96.0, 10)));
        assert_eq!(dips(&g), 1);
        // A second, after it recovered.
        g.extend([(1200, 92.0, 10), (1260, 96.0, 10)]);
        assert_eq!(dips(&g), 2);
        assert_eq!(dips(&steady(30, 95.0)), 0);
        assert_eq!(dips(&[(0, 96.0, 1), (60, 80.0, 1)]), 0, "no baseline yet");
    }

    #[test]
    fn a_night_summarized() {
        let groups = steady(60, 95.0);
        let mut values = vec![95.0; 90];
        values.extend([88.0; 10]);
        let s = summarize("ratio", &groups, &values, Some(93.25), 8.0).unwrap();
        assert_eq!(s.average, 94.3);
        assert_eq!(s.lowest, 93.3);
        assert_eq!(s.below_90, 0.1);
        assert_eq!((s.readings, s.dips, s.breathing), (100, 0, "few"));
        assert_eq!(summarize("ratio", &groups, &values[..5], None, 8.0), None);
        assert_eq!(breathing(4.9), "few");
        assert_eq!(breathing(10.0), "some");
        assert_eq!(breathing(15.0), "frequent");
    }
}
