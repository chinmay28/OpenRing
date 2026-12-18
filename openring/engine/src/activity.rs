//! Activity: how much the owner moved, and when they worked out.
//!
//! Pure, as [`crate::nights`]: [`Activity::build`] takes the decoded event
//! stream (oura-store's `decoded_events`, in capture order) and returns:
//!
//! - **buckets** of [`BUCKET_S`]: time worn, time at light / moderate /
//!   vigorous intensity, MET-minutes and active calories, from the ring's
//!   own MET levels (`activity_information`, `0x50`: one level per bin, the
//!   bins running back from the event's time). The client adds buckets up
//!   into its own calendar days;
//! - **sessions**: workouts. The ring detects some itself when exercise
//!   heart rate is on (`feature_session`, `0x6c`, for feature `0x03`: a start
//!   then an end); others are found here as sustained effort (MET at or above
//!   [`ACTIVE_MET`] for [`MIN_SESSION_S`], gaps up to [`GAP_S`] bridged).
//!   What a session *looks like* (running, walking, strength…) is an
//!   estimate from its intensity and heart rate, said as one: Oura names
//!   workouts with a model in its cloud, which nothing here has;
//! - **steps**: estimated, never counted. The ring's step totals
//!   (`activity_summary`, `0x51`/`0x52`) have no decoder upstream yet, and its
//!   gait records (`0x7e`/`0x7f`) need Oura's step model; how many of those
//!   are stored is reported. Meanwhile [`crate::steps`] estimates from the
//!   ring's motion records (`0x47`) and MET levels, by the hour, and averages
//!   them with the phone's count when the owner shares it.
//!
//! Calories are `(MET − 1) × weight × hours` above light intensity, with the
//! weight the ring's own profile holds (`user_information`, `0x5c`), when it
//! holds one.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use crate::nights::{mean, numbers, ring_clock, EventRow};
use crate::steps::{self, PhoneSteps, RingHours, Steps};

/// Buckets the totals come in: small enough for any calendar day to be
/// whole buckets in any zone with whole-quarter-hour offsets.
pub const BUCKET_S: i64 = 900;
/// MET at or above which a bin is light activity.
pub const LIGHT_MET: f64 = 1.5;
/// MET at or above which a bin is moderate activity, and counts for a session.
pub const ACTIVE_MET: f64 = 3.0;
/// MET at or above which a bin is vigorous.
pub const VIGOROUS_MET: f64 = 6.0;
/// Shorter efforts are not sessions.
pub const MIN_SESSION_S: i64 = 10 * 60;
/// A pause up to this long doesn't end a session.
pub const GAP_S: i64 = 3 * 60;
/// Ring sessions longer than this are not believed.
const MAX_SESSION_S: i64 = 6 * 3600;
/// MET bin length when the stream doesn't say (ecore's MET is per minute).
pub const DEFAULT_BIN_S: i64 = 60;

const TAG_MOTION: u8 = 0x47;
const TAG_ACTIVITY: u8 = 0x50;
const TAG_SUMMARY_1: u8 = 0x51;
const TAG_SUMMARY_2: u8 = 0x52;
const TAG_USER: u8 = 0x5c;
const TAG_IBI: u8 = 0x60;
const TAG_SESSION: u8 = 0x6c;
const TAG_STEPS_1: u8 = 0x7e;
const TAG_STEPS_2: u8 = 0x7f;
/// oura-protocol's `feature::EXERCISE_HR`.
const EXERCISE_HR: u64 = 0x03;

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Activity {
    /// The length of one MET bin, as read from the stream.
    pub bin_seconds: i64,
    pub buckets: Vec<Bucket>,
    /// Newest first.
    pub sessions: Vec<Session>,
    /// The weight calories use (the ring's profile), if it holds one.
    pub weight_kg: Option<f64>,
    /// Without the phone's count until [`Activity::with_phone`].
    pub steps: Steps,
    /// MET events the clock couldn't date.
    pub undated: usize,
    /// The ring's step estimates by the hour, for [`Activity::with_phone`].
    #[serde(skip)]
    pub ring_steps: RingHours,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Bucket {
    /// Unix seconds, a multiple of [`BUCKET_S`].
    pub start: i64,
    pub worn_s: i64,
    pub light_s: i64,
    pub moderate_s: i64,
    pub vigorous_s: i64,
    pub met_minutes: f64,
    pub active_kcal: Option<f64>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Session {
    pub start: i64,
    pub end: i64,
    /// `ring` (the ring's own exercise detection) or `movement` (found here).
    pub source: &'static str,
    /// `running`, `walking`, `vigorous`, `strength` or `other`: an estimate.
    pub looks_like: &'static str,
    pub mean_met: Option<f64>,
    pub peak_met: Option<f64>,
    pub hr_average: Option<f64>,
    pub hr_peak: Option<f64>,
    pub active_kcal: Option<f64>,
}

/// One MET bin: when it starts, its level.
type Bin = (i64, f64);

impl Activity {
    /// This activity with the phone's step count averaged in.
    pub fn with_phone(&self, phone: &PhoneSteps) -> Activity {
        Activity {
            steps: Steps::combine(&self.ring_steps, phone, self.steps.stored_events),
            ..self.clone()
        }
    }

    pub fn build(rows: &[EventRow]) -> Activity {
        let clock = ring_clock(rows);
        let mut out = Activity::default();
        let mut stored_steps = 0;
        let mut met_events: Vec<(i64, Vec<f64>)> = Vec::new();
        let mut heart: Vec<(i64, f64)> = Vec::new();
        let mut marks: Vec<(i64, u64)> = Vec::new(); // exercise sessions: time, status
        for (ds, tag, json, captured) in rows {
            match *tag {
                TAG_SUMMARY_1 | TAG_SUMMARY_2 | TAG_STEPS_1 | TAG_STEPS_2 => {
                    stored_steps += 1;
                    continue;
                }
                TAG_MOTION | TAG_ACTIVITY | TAG_USER | TAG_IBI | TAG_SESSION => {}
                _ => continue,
            }
            let Ok(value) = serde_json::from_str::<Value>(json) else {
                continue;
            };
            if *tag == TAG_USER {
                // The newest profile wins; 0 is no weight at all.
                out.weight_kg = value
                    .get("weight_kg")
                    .and_then(Value::as_f64)
                    .filter(|w| *w > 0.0)
                    .or(out.weight_kg);
                continue;
            }
            let Ok(unix) = clock.date(*ds, *captured) else {
                if *tag == TAG_ACTIVITY {
                    out.undated += 1;
                }
                continue;
            };
            let t = unix.round() as i64;
            match *tag {
                TAG_ACTIVITY => {
                    let mets: Vec<f64> = numbers(&value, "met").collect();
                    if !mets.is_empty() {
                        met_events.push((t, mets));
                    }
                }
                TAG_MOTION => {
                    let byte = |k: &str| value.get(k).and_then(Value::as_u64).unwrap_or(0) as u8;
                    let regular = byte("regularity") != 0;
                    out.ring_steps.add_motion(
                        t,
                        steps::from_motion(regular, byte("low_intensity"), byte("high_intensity")),
                    );
                }
                TAG_IBI => {
                    for bpm in numbers(&value, "hr_bpm").filter(|b| (30.0..=220.0).contains(b)) {
                        heart.push((t, bpm));
                    }
                }
                _ => {
                    if value.get("feature_id").and_then(Value::as_u64) == Some(EXERCISE_HR) {
                        if let Some(s) = value.get("session_status").and_then(Value::as_u64) {
                            marks.push((t, s));
                        }
                    }
                }
            }
        }
        met_events.sort_by_key(|e| e.0);
        heart.sort_by_key(|h| h.0);
        marks.sort();

        out.bin_seconds = bin_seconds(&met_events);
        let bins = lay_bins(&met_events, out.bin_seconds);
        out.buckets = buckets(&bins, out.bin_seconds, out.weight_kg);
        for &(start, met) in &bins {
            out.ring_steps
                .add_met(start, steps::from_met(met, out.bin_seconds));
        }
        out.steps = Steps::combine(&out.ring_steps, &PhoneSteps::default(), stored_steps);

        let mut sessions: Vec<Session> = Vec::new();
        for (start, end) in ring_sessions(&marks) {
            sessions.push(session(
                start,
                end,
                "ring",
                &bins,
                out.bin_seconds,
                &heart,
                out.weight_kg,
            ));
        }
        for (start, end) in effort_spans(&bins, out.bin_seconds) {
            // The ring's own detection of the same effort is the one kept.
            if sessions
                .iter()
                .any(|s| s.source == "ring" && start < s.end && s.start < end)
            {
                continue;
            }
            sessions.push(session(
                start,
                end,
                "movement",
                &bins,
                out.bin_seconds,
                &heart,
                out.weight_kg,
            ));
        }
        sessions.sort_by_key(|s| std::cmp::Reverse(s.start));
        out.sessions = sessions;
        out
    }
}

/// The bin length: the time between consecutive MET events over the bins
/// the first held, as a median, snapped to a plausible length.
fn bin_seconds(events: &[(i64, Vec<f64>)]) -> i64 {
    let mut per: Vec<f64> = events
        .windows(2)
        .filter_map(|w| {
            let gap = w[1].0 - w[0].0;
            (gap > 0 && gap <= 3600).then(|| gap as f64 / w[0].1.len() as f64)
        })
        .collect();
    if per.len() < 3 {
        return DEFAULT_BIN_S;
    }
    per.sort_by(f64::total_cmp);
    let m = per[per.len() / 2];
    [30, 60, 120, 300, 600]
        .into_iter()
        .min_by(|a, b| (*a as f64 - m).abs().total_cmp(&(*b as f64 - m).abs()))
        .unwrap_or(DEFAULT_BIN_S)
}

/// Every bin on the calendar, once: an event's bins run back from its time,
/// and a bin sent twice keeps its later copy.
fn lay_bins(events: &[(i64, Vec<f64>)], bin_s: i64) -> Vec<Bin> {
    let mut bins: BTreeMap<i64, f64> = BTreeMap::new();
    for (t, mets) in events {
        let n = mets.len() as i64;
        for (i, met) in mets.iter().enumerate() {
            let start = t - (n - i as i64) * bin_s;
            bins.insert(start - start.rem_euclid(bin_s), *met);
        }
    }
    bins.into_iter().collect()
}

fn active_kcal(met: f64, seconds: i64, weight_kg: Option<f64>) -> Option<f64> {
    weight_kg.map(|w| {
        if met >= LIGHT_MET {
            (met - 1.0) * w * seconds as f64 / 3600.0
        } else {
            0.0
        }
    })
}

fn buckets(bins: &[Bin], bin_s: i64, weight_kg: Option<f64>) -> Vec<Bucket> {
    let mut out: BTreeMap<i64, Bucket> = BTreeMap::new();
    for &(start, met) in bins {
        let key = start - start.rem_euclid(BUCKET_S);
        let b = out.entry(key).or_insert_with(|| Bucket {
            start: key,
            active_kcal: weight_kg.map(|_| 0.0),
            ..Bucket::default()
        });
        b.worn_s += bin_s;
        if met >= VIGOROUS_MET {
            b.vigorous_s += bin_s;
        } else if met >= ACTIVE_MET {
            b.moderate_s += bin_s;
        } else if met >= LIGHT_MET {
            b.light_s += bin_s;
        }
        b.met_minutes += met * bin_s as f64 / 60.0;
        if let (Some(total), Some(k)) = (b.active_kcal.as_mut(), active_kcal(met, bin_s, weight_kg))
        {
            *total += k;
        }
    }
    out.into_values()
        .map(|mut b| {
            b.met_minutes = round1(b.met_minutes);
            b.active_kcal = b.active_kcal.map(round1);
            b
        })
        .collect()
}

/// The ring's exercise sessions: each start with the next end.
fn ring_sessions(marks: &[(i64, u64)]) -> Vec<(i64, i64)> {
    let is_start = |s: u64| matches!(s, 0 | 1 | 12);
    let mut out = Vec::new();
    let mut open: Option<i64> = None;
    for &(t, status) in marks {
        if is_start(status) {
            open.get_or_insert(t);
        } else if let Some(start) = open.take() {
            if t > start && t - start <= MAX_SESSION_S {
                out.push((start, t));
            }
        }
    }
    out
}

/// Sustained effort: runs of active bins, short pauses bridged, long enough.
fn effort_spans(bins: &[Bin], bin_s: i64) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    let mut span: Option<(i64, i64)> = None;
    for &(start, met) in bins {
        if met < ACTIVE_MET {
            continue;
        }
        let end = start + bin_s;
        span = match span {
            Some((s, e)) if start - e <= GAP_S => Some((s, end)),
            Some(done) => {
                out.push(done);
                Some((start, end))
            }
            None => Some((start, end)),
        };
    }
    out.extend(span);
    out.retain(|(s, e)| e - s >= MIN_SESSION_S);
    out
}

fn session(
    start: i64,
    end: i64,
    source: &'static str,
    bins: &[Bin],
    bin_s: i64,
    heart: &[(i64, f64)],
    weight_kg: Option<f64>,
) -> Session {
    let inside: Vec<f64> = bins
        .iter()
        .filter(|(t, _)| *t >= start && *t < end)
        .map(|b| b.1)
        .collect();
    let bpm: Vec<f64> = heart
        .iter()
        .filter(|(t, _)| *t >= start && *t <= end)
        .map(|h| h.1)
        .collect();
    let mean_met = mean(inside.iter().copied());
    let hr_average = mean(bpm.iter().copied());
    let kcal = weight_kg.map(|_| {
        inside
            .iter()
            .filter_map(|m| active_kcal(*m, bin_s, weight_kg))
            .sum::<f64>()
    });
    Session {
        start,
        end,
        source,
        looks_like: looks_like(mean_met, hr_average),
        mean_met: mean_met.map(round1),
        peak_met: inside.iter().copied().reduce(f64::max).map(round1),
        hr_average: hr_average.map(round1),
        hr_peak: bpm.into_iter().reduce(f64::max),
        active_kcal: kcal.map(|k| k.round()),
    }
}

/// What a session's intensity suggests. Running is sustained effort above
/// 7.5 MET; walking 3 to 6; between, vigorous. A workout the ring caught
/// with little movement but a raised heart rate is strength-like (weights,
/// a machine). Anything else: other.
pub fn looks_like(mean_met: Option<f64>, hr_average: Option<f64>) -> &'static str {
    match (mean_met, hr_average) {
        (Some(m), _) if m >= 7.5 => "running",
        (Some(m), _) if m >= VIGOROUS_MET => "vigorous",
        (Some(m), _) if m >= ACTIVE_MET => "walking",
        (_, Some(hr)) if hr >= 95.0 => "strength",
        _ => "other",
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A minute-binned day: ten MET levels every ten minutes.
    const T0: i64 = 1_764_630_000;

    /// A time-sync anchor first, so the clock dates everything (ring time
    /// `ds` deciseconds after T0, as in the nights tests).
    fn rows(events: Vec<(i64, u8, Value)>) -> Vec<EventRow> {
        let mut out = vec![(
            0,
            0x42,
            json!({ "unix_time": T0, "source": "ring" }).to_string(),
            T0,
        )];
        out.extend(
            events
                .into_iter()
                .map(|(s, tag, v)| (s * 10, tag, v.to_string(), T0 + s + 60)),
        );
        out
    }

    fn mets(at: i64, levels: &[f64]) -> (i64, u8, Value) {
        (at, TAG_ACTIVITY, json!({ "state": 0, "met": levels }))
    }

    #[test]
    fn reads_the_bin_length_from_the_stream() {
        let ev = |t: i64| (t, vec![1.0; 10]);
        assert_eq!(bin_seconds(&[ev(0), ev(600), ev(1200), ev(1800)]), 60);
        assert_eq!(bin_seconds(&[ev(0), ev(3000), ev(6000), ev(9000)]), 300);
        assert_eq!(bin_seconds(&[ev(0)]), DEFAULT_BIN_S, "too little to tell");
    }

    #[test]
    fn totals_intensity_and_calories_per_bucket() {
        // 10 minutes ending at T0+900: 5 at rest, 3 light, 1 moderate, 1 vigorous.
        let mut ev: Vec<_> = (1..4).map(|k| mets(k * 600, &[1.0; 10])).collect();
        ev.push(mets(
            4 * 600,
            &[1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 4.0, 7.0],
        ));
        ev.push((5, TAG_USER, json!({ "weight_kg": 80 })));
        let a = Activity::build(&rows(ev));
        assert_eq!(a.bin_seconds, 60);
        assert_eq!(a.weight_kg, Some(80.0));
        let total = |f: fn(&Bucket) -> i64| a.buckets.iter().map(f).sum::<i64>();
        assert_eq!(total(|b| b.worn_s), 40 * 60);
        assert_eq!(total(|b| b.light_s), 3 * 60);
        assert_eq!(total(|b| b.moderate_s), 60);
        assert_eq!(total(|b| b.vigorous_s), 60);
        assert!(a.buckets.iter().all(|b| b.start % BUCKET_S == 0));
        // (1·3 + 3·1 + 6·1) MET-minutes above rest × 80 kg / 60.
        let kcal: f64 = a.buckets.iter().filter_map(|b| b.active_kcal).sum();
        assert!((kcal - 12.0 * 80.0 / 60.0).abs() < 0.2, "{kcal}");
        assert!(a.sessions.is_empty(), "two active minutes are no workout");
    }

    #[test]
    fn no_weight_no_calories() {
        let a = Activity::build(&rows(vec![mets(600, &[4.0; 10])]));
        assert!(a.buckets.iter().all(|b| b.active_kcal.is_none()));
    }

    #[test]
    fn finds_sustained_effort_and_bridges_a_pause() {
        // 30 minutes at 8 MET with a 2-minute pause in the middle.
        let mut levels = vec![8.0; 30];
        levels[14] = 1.0;
        levels[15] = 1.0;
        let ev = vec![
            mets(600, &levels[..10]),
            mets(1200, &levels[10..20]),
            mets(1800, &levels[20..]),
            (900, TAG_IBI, json!({ "hr_bpm": [150, 160, 300] })),
        ];
        let a = Activity::build(&rows(ev));
        assert_eq!(a.sessions.len(), 1);
        let s = &a.sessions[0];
        assert_eq!((s.source, s.looks_like), ("movement", "running"));
        assert_eq!(s.end - s.start, 30 * 60);
        assert_eq!(s.hr_average, Some(155.0), "the 300 bpm artefact dropped");
        assert_eq!(s.hr_peak, Some(160.0));
    }

    #[test]
    fn the_rings_own_workout_wins_and_a_still_one_is_strength() {
        let ev = vec![
            // A walk the ring caught, at 4 MET.
            (
                0,
                TAG_SESSION,
                json!({ "feature_id": 3, "session_status": 12 }),
            ),
            mets(600, &[4.0; 10]),
            mets(1200, &[4.0; 10]),
            (
                1200,
                TAG_SESSION,
                json!({ "feature_id": 3, "session_status": 3 }),
            ),
            // Weights: the ring caught it, little movement, heart rate up.
            (
                7200,
                TAG_SESSION,
                json!({ "feature_id": 3, "session_status": 12 }),
            ),
            (7500, TAG_IBI, json!({ "hr_bpm": [110, 120] })),
            (
                9000,
                TAG_SESSION,
                json!({ "feature_id": 3, "session_status": 2 }),
            ),
            // Another feature's session is not a workout.
            (
                9500,
                TAG_SESSION,
                json!({ "feature_id": 4, "session_status": 1 }),
            ),
            (
                9900,
                TAG_SESSION,
                json!({ "feature_id": 4, "session_status": 8 }),
            ),
        ];
        let a = Activity::build(&rows(ev));
        let found: Vec<_> = a
            .sessions
            .iter()
            .map(|s| (s.source, s.looks_like))
            .collect();
        assert_eq!(found, vec![("ring", "strength"), ("ring", "walking")]);
        assert_eq!(a.sessions[1].start, T0);
        assert_eq!(a.sessions[1].end, T0 + 1200);
    }

    #[test]
    fn counts_step_events_it_cannot_read_yet() {
        let ev = vec![
            (10, TAG_SUMMARY_1, json!({})),
            (20, TAG_STEPS_1, json!({})),
            (21, TAG_STEPS_2, json!({})),
        ];
        let a = Activity::build(&rows(ev));
        assert_eq!(a.steps.stored_events, 3);
        assert!(a.steps.hours.is_empty());
    }

    #[test]
    fn estimates_steps_from_motion_and_met_then_the_phone() {
        // Ten minutes walking (3 MET, minute bins) and two gait windows.
        let ev = vec![
            mets(600, &[3.0; 10]),
            (
                300,
                TAG_MOTION,
                json!({ "regularity": 1, "low_intensity": 30, "high_intensity": 0 }),
            ),
            (
                330,
                TAG_MOTION,
                json!({ "regularity": 1, "low_intensity": 30, "high_intensity": 0 }),
            ),
        ];
        let a = Activity::build(&rows(ev));
        assert_eq!(a.steps.sources, vec!["motion", "met"]);
        let total = |a: &Activity, f: fn(&steps::StepHour) -> Option<u32>| {
            a.steps.hours.iter().filter_map(f).sum::<u32>()
        };
        assert_eq!(total(&a, |h| h.met), 1050, "10 minutes at 105 a minute");
        assert_eq!(total(&a, |h| h.motion), 99, "60 s of gait at 1.65");
        // The phone joins in where it has a count.
        let hour = a.steps.hours[0].start;
        let mut phone = PhoneSteps::default();
        phone
            .merge(&[steps::PhoneHour {
                start: hour,
                steps: 900,
            }])
            .unwrap();
        let with = a.with_phone(&phone);
        assert_eq!(with.steps.sources, vec!["motion", "met", "phone"]);
        assert_eq!(with.steps.hours[0].phone, Some(900));
        assert_eq!(a.steps.hours[0].phone, None, "the cached one unchanged");
    }

    #[test]
    fn a_bin_sent_twice_counts_once() {
        let a = Activity::build(&rows(vec![mets(600, &[2.0; 10]), mets(600, &[2.0; 10])]));
        assert_eq!(a.buckets.iter().map(|b| b.worn_s).sum::<i64>(), 600);
    }

    #[test]
    fn looks_like_is_an_estimate_from_intensity() {
        assert_eq!(looks_like(Some(9.0), None), "running");
        assert_eq!(looks_like(Some(6.5), None), "vigorous");
        assert_eq!(looks_like(Some(3.5), Some(150.0)), "walking");
        assert_eq!(looks_like(Some(2.0), Some(120.0)), "strength");
        assert_eq!(looks_like(None, None), "other");
    }
}
