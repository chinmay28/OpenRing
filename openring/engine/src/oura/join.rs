//! Oura's sleep periods among the ring's nights.
//!
//! [`join`] takes the nights and naps built from the ring's records and the
//! kept export. A sleep period that is one of them (they share half the
//! shorter's time) gives that night Oura's numbers, as its [`Reference`]:
//! the night itself stays the ring's. One the ring's records don't have
//! becomes a night (`source` `oura`): Oura's hypnogram as its stages, its
//! heart rate and HRV as the series, so baselines, scores and trends run
//! through it as through any other. Its scores are then Open Ring's, from
//! Oura's measurements; Oura's own stay in the reference.

use std::collections::BTreeMap;

use oura_analysis::ported::sleep;
use serde::Serialize;

use super::{Day, OuraData, Samples, Sleep};
use crate::naps::{self, Kind};
use crate::nights::{stages_of, Baselines, Night, NightSeries, Series, Summary};
use crate::scores::Scores;

/// Oura's own numbers for a night.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Reference {
    /// The day's scores: on the day's longest sleep only.
    pub sleep_score: Option<u32>,
    pub readiness_score: Option<u32>,
    pub total_sleep_s: Option<u32>,
    pub efficiency: Option<f64>,
    pub deep_s: Option<u32>,
    pub light_s: Option<u32>,
    pub rem_s: Option<u32>,
    pub awake_s: Option<u32>,
    pub hr_lowest: Option<f64>,
    pub hr_average: Option<f64>,
    pub hrv_average: Option<f64>,
    pub temperature_deviation: Option<f64>,
    pub spo2_average: Option<f64>,
}

impl Reference {
    fn of(sleep: &Sleep, day: Option<&Day>) -> Reference {
        Reference {
            sleep_score: day.and_then(|d| d.sleep_score),
            readiness_score: day.and_then(|d| d.readiness_score),
            total_sleep_s: sleep.total_sleep_s,
            efficiency: sleep.efficiency,
            deep_s: sleep.deep_s,
            light_s: sleep.light_s,
            rem_s: sleep.rem_s,
            awake_s: sleep.awake_s,
            hr_lowest: sleep.hr_lowest,
            hr_average: sleep.hr_average,
            hrv_average: sleep.hrv_average,
            temperature_deviation: day.and_then(|d| d.temperature_deviation),
            spo2_average: day.and_then(|d| d.spo2_average),
        }
    }
}

/// Adds `data` to `nights` and `naps` (each oldest first, and left so).
/// Before baselines and scores: they are worked out over the result.
pub fn join(
    nights: &mut Vec<Night>,
    naps: &mut Vec<Night>,
    data: &OuraData,
    utc_offset_s: &dyn Fn(i64) -> i64,
) {
    // A day's numbers belong to its longest sleep: the night, not a nap.
    let mut longest: BTreeMap<&str, &Sleep> = BTreeMap::new();
    for s in data.sleeps.values() {
        let best = longest.entry(&s.day).or_insert(s);
        if s.end - s.start > best.end - best.start {
            *best = s;
        }
    }
    for sleep in data.sleeps.values() {
        let day = data.days.get(&sleep.day).filter(|_| {
            longest
                .get(sleep.day.as_str())
                .is_some_and(|l| l.start == sleep.start)
        });
        let reference = Reference::of(sleep, day);
        let same = nights
            .iter_mut()
            .chain(naps.iter_mut())
            .filter_map(|n| Some((shared(&n.summary, sleep)?, n)))
            .max_by_key(|(shared, _)| *shared);
        match same {
            // A night has one reference: the first, which is the earlier.
            Some((_, night)) => {
                night.oura.get_or_insert(reference);
            }
            None => {
                let night = night_of(sleep, day, reference, utc_offset_s);
                match night.summary.kind {
                    Kind::Night => nights.push(night),
                    Kind::Nap => naps.push(night),
                }
            }
        }
    }
    nights.sort_by_key(|n| n.summary.start_unix);
    naps.sort_by_key(|n| n.summary.start_unix);
}

/// The seconds `night` and `sleep` share, when they are the same sleep:
/// at least half the shorter of the two.
fn shared(night: &Summary, sleep: &Sleep) -> Option<i64> {
    let shared = night.end_unix.min(sleep.end) - night.start_unix.max(sleep.start);
    let shorter = (night.end_unix - night.start_unix).min(sleep.end - sleep.start);
    (shared > 0 && shared * 2 >= shorter).then_some(shared)
}

fn night_of(
    sleep: &Sleep,
    day: Option<&Day>,
    reference: Reference,
    utc_offset_s: &dyn Fn(i64) -> i64,
) -> Night {
    let (start, end) = (sleep.start, sleep.end);
    let mut night = Night {
        summary: Summary {
            id: start,
            kind: naps::kind(start, end, utc_offset_s),
            source: "oura",
            start_unix: start,
            end_unix: end,
            time_in_bed_s: end - start,
            total_sleep_s: sleep.total_sleep_s,
            efficiency: sleep.efficiency,
            stages_source: None,
            deep_s: sleep.deep_s,
            light_s: sleep.light_s,
            rem_s: sleep.rem_s,
            awake_s: sleep.awake_s,
            sleep_score: None,
            readiness_score: None,
            hr_lowest: sleep.hr_lowest,
            hr_average: sleep.hr_average,
            hrv_average: sleep.hrv_average,
            // Oura gives the deviation alone, against its own baseline.
            temperature: None,
            temperature_deviation: day.and_then(|d| d.temperature_deviation),
            spo2_average: day.and_then(|d| d.spo2_average),
            breathing_dips_per_hour: None,
            baselines: Baselines::default(),
        },
        stages: None,
        scores: Scores::default(),
        spo2: None,
        oura: Some(reference),
        series: NightSeries {
            hr: series(sleep.hr.as_ref(), start, end),
            hrv: series(sleep.hrv.as_ref(), start, end),
            ..NightSeries::default()
        },
    };
    if let Some(phases) = &sleep.phases {
        // Oura's 5 minutes in the timeline's 30-second epochs.
        let per = (300 / sleep::EPOCH_SECONDS) as usize;
        let codes: Vec<u8> = phases
            .bytes()
            .flat_map(|p| std::iter::repeat_n(p - b'1', per))
            .take(((end - start) / i64::from(sleep::EPOCH_SECONDS)) as usize)
            .collect();
        if !codes.is_empty() {
            night.set_stages(stages_of(codes, "oura", end - start));
        }
    }
    night
}

/// The samples inside the bedtime, each at its time.
fn series(samples: Option<&Samples>, start: i64, end: i64) -> Series {
    let Some(s) = samples else {
        return Series::default();
    };
    Series {
        points: s
            .values
            .iter()
            .enumerate()
            .filter_map(|(i, v)| Some((s.start + i as i64 * i64::from(s.interval_s), (*v)?)))
            .filter(|(t, _)| (start..=end).contains(t))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 3600;
    /// A midnight, UTC.
    const T0: i64 = 1_772_409_600;

    fn sleep(start: i64, hours: i64, day: &str) -> Sleep {
        Sleep {
            day: day.into(),
            start,
            end: start + hours * H,
            total_sleep_s: Some((hours * H - 600) as u32),
            hr_lowest: Some(47.0),
            ..Sleep::default()
        }
    }

    fn data(sleeps: Vec<Sleep>) -> OuraData {
        OuraData {
            sleeps: sleeps.into_iter().map(|s| (s.start, s)).collect(),
            days: BTreeMap::from([(
                "2026-03-02".to_string(),
                Day {
                    sleep_score: Some(84),
                    readiness_score: Some(88),
                    temperature_deviation: Some(-0.12),
                    spo2_average: Some(97.0),
                },
            )]),
        }
    }

    /// A night the ring recorded.
    fn ring(start: i64, hours: i64) -> Night {
        let mut n = night_of(&sleep(start, hours, ""), None, Reference::default(), &|_| 0);
        n.summary.source = "ring";
        n.summary.hr_lowest = Some(50.0);
        n.oura = None;
        n
    }

    fn joined(ring_nights: Vec<Night>, data: &OuraData) -> (Vec<Night>, Vec<Night>) {
        let (mut nights, mut naps) = (ring_nights, Vec::new());
        join(&mut nights, &mut naps, data, &|_| 0);
        (nights, naps)
    }

    #[test]
    fn a_night_only_oura_has_becomes_a_night() {
        let mut s = sleep(T0, 8, "2026-03-02");
        s.phases = Some(format!(
            "4{}{}{}4",
            "2".repeat(46),
            "1".repeat(24),
            "3".repeat(24)
        ));
        s.hr = Some(Samples {
            start: T0,
            interval_s: 300,
            values: vec![None, Some(55.0), Some(48.0)],
        });
        s.hrv = Some(Samples {
            start: T0 - 300,
            interval_s: 300,
            values: vec![Some(1.0), Some(60.0)],
        });
        let (nights, naps) = joined(vec![], &data(vec![s]));
        assert!(naps.is_empty());
        let n = &nights[0];
        let sum = &n.summary;
        assert_eq!((sum.id, sum.source, sum.kind), (T0, "oura", Kind::Night));
        assert_eq!(
            (sum.start_unix, sum.end_unix, sum.time_in_bed_s),
            (T0, T0 + 8 * H, 8 * H)
        );
        // Oura's hypnogram, in 30-second epochs, and what it sums to.
        let st = n.stages.as_ref().unwrap();
        assert_eq!((st.source, st.codes.len()), ("oura", 960));
        assert_eq!(
            (st.codes[0], st.codes[10], st.codes[470], st.codes[710]),
            (3, 1, 0, 2)
        );
        assert_eq!(
            (
                sum.stages_source,
                sum.deep_s,
                sum.light_s,
                sum.rem_s,
                sum.awake_s,
                sum.total_sleep_s
            ),
            (
                Some("oura"),
                Some(7200),
                Some(13_800),
                Some(7200),
                Some(600),
                Some(28_200)
            )
        );
        assert_eq!(st.onset_latency_s, 300);
        assert_eq!(n.series.hr.points, [(T0 + 300, 55.0), (T0 + 600, 48.0)]);
        assert_eq!(n.series.hrv.points, [(T0, 60.0)], "only inside the bedtime");
        assert_eq!(
            (
                sum.hr_lowest,
                sum.temperature,
                sum.temperature_deviation,
                sum.spo2_average
            ),
            (Some(47.0), None, Some(-0.12), Some(97.0))
        );
        // Its scores are left for Open Ring's; Oura's are the reference.
        assert_eq!((sum.sleep_score, sum.readiness_score), (None, None));
        let o = n.oura.as_ref().unwrap();
        assert_eq!((o.sleep_score, o.readiness_score), (Some(84), Some(88)));
        assert_eq!(o.total_sleep_s, Some(8 * 3600 - 600));
    }

    #[test]
    fn without_a_hypnogram_the_durations_are_ouras() {
        let mut s = sleep(T0, 8, "2026-03-02");
        s.deep_s = Some(5000);
        s.efficiency = Some(0.9);
        let (nights, _) = joined(vec![], &data(vec![s]));
        let n = &nights[0];
        assert!(n.stages.is_none());
        assert_eq!(
            (
                n.summary.stages_source,
                n.summary.total_sleep_s,
                n.summary.deep_s,
                n.summary.efficiency
            ),
            (None, Some(28_200), Some(5000), Some(0.9))
        );
    }

    #[test]
    fn a_night_both_have_stays_the_rings_with_ouras_numbers_beside() {
        // Oura's bedtime starts 20 minutes later and ends 10 earlier.
        let s = sleep(T0 + 1200, 7, "2026-03-02");
        let (nights, naps) = joined(vec![ring(T0, 8)], &data(vec![s]));
        assert_eq!((nights.len(), naps.len()), (1, 0));
        let n = &nights[0];
        assert_eq!(
            (n.summary.id, n.summary.source, n.summary.hr_lowest),
            (T0, "ring", Some(50.0))
        );
        assert_eq!(
            n.summary.temperature_deviation, None,
            "the ring's own, not Oura's"
        );
        let o = n.oura.as_ref().unwrap();
        assert_eq!(
            (o.sleep_score, o.hr_lowest, o.temperature_deviation),
            (Some(84), Some(47.0), Some(-0.12))
        );
    }

    #[test]
    fn nights_are_told_apart_by_the_time_they_share() {
        let d = data(vec![
            // Ends as the ring's night starts, and a little into it.
            sleep(T0 - 8 * H, 8, "2026-03-01"),
            sleep(T0 + 23 * H, 8, "2026-03-03"),
        ]);
        let (nights, _) = joined(vec![ring(T0 - 600, 8), ring(T0 + 48 * H, 8)], &d);
        assert_eq!(
            nights
                .iter()
                .map(|n| (n.summary.id, n.summary.source))
                .collect::<Vec<_>>(),
            [
                (T0 - 8 * H, "oura"),
                (T0 - 600, "ring"),
                (T0 + 23 * H, "oura"),
                (T0 + 48 * H, "ring"),
            ],
            "oldest first"
        );
        assert!(nights[1].oura.is_none() && nights[3].oura.is_none());
    }

    #[test]
    fn the_days_scores_go_to_its_night_not_its_nap() {
        let d = data(vec![
            sleep(T0, 8, "2026-03-02"),
            sleep(T0 + 14 * H, 1, "2026-03-02"),
        ]);
        let (nights, naps) = joined(vec![], &d);
        assert_eq!((nights.len(), naps.len()), (1, 1));
        assert_eq!(nights[0].oura.as_ref().unwrap().sleep_score, Some(84));
        let nap = &naps[0];
        assert_eq!((nap.summary.kind, nap.summary.source), (Kind::Nap, "oura"));
        let o = nap.oura.as_ref().unwrap();
        assert_eq!(
            (o.sleep_score, o.readiness_score, o.spo2_average),
            (None, None, None)
        );
        assert_eq!(nap.summary.spo2_average, None);
        // A nap the ring has too is the ring's nap.
        let mut ring_nap = ring(T0 + 14 * H, 1);
        ring_nap.summary.kind = Kind::Nap;
        let (mut nights, mut naps) = (vec![], vec![ring_nap]);
        join(&mut nights, &mut naps, &d, &|_| 0);
        assert_eq!((nights.len(), naps.len()), (1, 1));
        assert_eq!(naps[0].summary.source, "ring");
        assert!(naps[0].oura.is_some());
    }

    #[test]
    fn nothing_kept_changes_nothing() {
        let before = vec![ring(T0, 8)];
        let (nights, naps) = joined(before.clone(), &OuraData::default());
        assert_eq!(nights, before);
        assert!(naps.is_empty());
    }
}
