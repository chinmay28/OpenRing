//! What Health Connect adds, beyond the phone's steps ([`crate::steps`]).
//!
//! The shell reads it when the owner shares Health Connect and sends it here
//! (`PUT /_engine/health`) as a [`HealthUpdate`]: everything Health Connect
//! holds between `from` and `to`, for the kinds of data the owner allowed.
//! [`HealthData::merge`] replaces what was kept in that span, kind by kind,
//! so a workout deleted on the phone goes here too; a kind the update leaves
//! out (not allowed) is kept as it was. Kept in [`FILE`].
//!
//! - **workouts** (exercise sessions, from a watch or a phone app): their
//!   kind is a real label, where the ring's is an estimate;
//! - **weights**: measured, so calories can use them;
//! - **distance** and **active calories**, by the hour;
//! - **VO2 max** a watch or a fitness app measured (ml/kg/min).
//!
//! Pure. Activity joins it with the ring's data ([`crate::activity`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::steps::HOUR_S;

pub const FILE: &str = "health_connect.json";

/// Workouts and weights are kept this long back from the newest.
pub const KEEP_RECORDS_S: i64 = 2 * 366 * 24 * HOUR_S;
/// Hourly totals, as the phone's steps.
pub const KEEP_HOURS_S: i64 = crate::steps::PHONE_KEEP_S;
/// A workout longer than this is not believed.
pub const MAX_WORKOUT_S: i64 = 24 * HOUR_S;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workout {
    pub start: i64,
    pub end: i64,
    /// Health Connect's exercise type as a slug: `running`, `strength_training`…
    pub kind: String,
    /// The title the app that recorded it gave, if any.
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Weight {
    pub time: i64,
    pub kg: f64,
}

/// A VO2 max a watch or an app measured, ml/kg/min.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vo2Reading {
    pub time: i64,
    pub value: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct HourValue {
    pub start: i64,
    pub value: f64,
}

/// What the shell sends: everything in `[from, to)` for each kind present.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct HealthUpdate {
    pub from: i64,
    pub to: i64,
    #[serde(default)]
    pub workouts: Option<Vec<Workout>>,
    #[serde(default)]
    pub weights: Option<Vec<Weight>>,
    /// Metres by the hour.
    #[serde(default)]
    pub distance: Option<Vec<HourValue>>,
    /// Kilocalories by the hour.
    #[serde(default)]
    pub active_kcal: Option<Vec<HourValue>>,
    #[serde(default)]
    pub vo2max: Option<Vec<Vo2Reading>>,
}

/// Everything kept. Every field defaults, so a file from an older build
/// (or one with a kind it didn't know) reads back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HealthData {
    #[serde(default)]
    pub workouts: Vec<Workout>,
    #[serde(default)]
    pub weights: Vec<Weight>,
    #[serde(default)]
    pub distance: BTreeMap<i64, f64>,
    #[serde(default)]
    pub active_kcal: BTreeMap<i64, f64>,
    #[serde(default)]
    pub vo2max: Vec<Vo2Reading>,
}

impl HealthData {
    /// Take an update, or refuse it whole.
    pub fn merge(&mut self, u: &HealthUpdate) -> Result<(), String> {
        validate(u)?;
        let inside = |t: i64| t >= u.from && t < u.to;
        if let Some(ws) = &u.workouts {
            self.workouts.retain(|w| !inside(w.start));
            self.workouts.extend(ws.iter().cloned());
            self.workouts.sort_by_key(|w| (w.start, w.end));
            self.workouts.dedup();
        }
        if let Some(ws) = &u.weights {
            self.weights.retain(|w| !inside(w.time));
            self.weights.extend(ws.iter().copied());
            self.weights.sort_by_key(|w| w.time);
        }
        if let Some(vs) = &u.vo2max {
            self.vo2max.retain(|v| !inside(v.time));
            self.vo2max.extend(vs.iter().copied());
            self.vo2max.sort_by_key(|v| v.time);
            self.vo2max.dedup();
        }
        for (kept, sent) in [
            (&mut self.distance, &u.distance),
            (&mut self.active_kcal, &u.active_kcal),
        ] {
            if let Some(hours) = sent {
                kept.retain(|&t, _| !inside(t));
                for h in hours.iter().filter(|h| h.value > 0.0) {
                    kept.insert(h.start, h.value);
                }
            }
        }
        self.trim();
        Ok(())
    }

    fn trim(&mut self) {
        let newest = [
            self.workouts.last().map(|w| w.start),
            self.weights.last().map(|w| w.time),
            self.vo2max.last().map(|v| v.time),
        ]
        .into_iter()
        .flatten()
        .max();
        if let Some(n) = newest {
            self.workouts.retain(|w| w.start > n - KEEP_RECORDS_S);
            self.weights.retain(|w| w.time > n - KEEP_RECORDS_S);
            self.vo2max.retain(|v| v.time > n - KEEP_RECORDS_S);
        }
        for hours in [&mut self.distance, &mut self.active_kcal] {
            if let Some(&n) = hours.keys().next_back() {
                hours.retain(|&t, _| t > n - KEEP_HOURS_S);
            }
        }
    }

    /// The newest weight measured, with its time.
    pub fn latest_weight(&self) -> Option<Weight> {
        self.weights.last().copied()
    }
}

fn validate(u: &HealthUpdate) -> Result<(), String> {
    if u.from >= u.to {
        return Err("from must be before to".into());
    }
    for w in u.workouts.iter().flatten() {
        if w.end <= w.start || w.end - w.start > MAX_WORKOUT_S {
            return Err(format!(
                "a workout from {} to {} is not one",
                w.start, w.end
            ));
        }
        let slug = !w.kind.is_empty()
            && w.kind.len() <= 40
            && w.kind.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
        if !slug {
            return Err(format!("{:?} is not a kind of workout", w.kind));
        }
        if w.title.as_ref().is_some_and(|t| t.chars().count() > 100) {
            return Err("a workout's title is too long".into());
        }
    }
    for w in u.weights.iter().flatten() {
        if !(20.0..=400.0).contains(&w.kg) {
            return Err(format!("{} kg is not a weight", w.kg));
        }
    }
    for v in u.vo2max.iter().flatten() {
        if !(10.0..=100.0).contains(&v.value) {
            return Err(format!("{} ml/kg/min is not a VO2 max", v.value));
        }
    }
    for (what, max) in [("distance", 100_000.0), ("active_kcal", 10_000.0)] {
        let hours = if what == "distance" {
            &u.distance
        } else {
            &u.active_kcal
        };
        for h in hours.iter().flatten() {
            if h.start.rem_euclid(HOUR_S) != 0 {
                return Err(format!("{what}: {} is not the start of an hour", h.start));
            }
            if !(0.0..=max).contains(&h.value) {
                return Err(format!("{what}: {} in an hour is not a value", h.value));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 1_764_630_000;

    fn workout(start: i64, mins: i64, kind: &str) -> Workout {
        Workout {
            start,
            end: start + mins * 60,
            kind: kind.into(),
            title: None,
        }
    }

    fn update(from: i64, to: i64) -> HealthUpdate {
        HealthUpdate {
            from,
            to,
            ..HealthUpdate::default()
        }
    }

    #[test]
    fn an_update_replaces_its_span_kind_by_kind() {
        let mut d = HealthData::default();
        let mut u = update(H, H + 10 * HOUR_S);
        u.workouts = Some(vec![
            workout(H, 30, "running"),
            workout(H + 7200, 45, "yoga"),
        ]);
        u.weights = Some(vec![Weight { time: H, kg: 80.0 }]);
        u.distance = Some(vec![HourValue {
            start: H,
            value: 4000.0,
        }]);
        d.merge(&u).unwrap();
        assert_eq!(d.workouts.len(), 2);

        // The yoga was deleted on the phone; weights weren't read this time.
        let mut again = update(H + 3600, H + 10 * HOUR_S);
        again.workouts = Some(vec![]);
        d.merge(&again).unwrap();
        assert_eq!(
            d.workouts,
            vec![workout(H, 30, "running")],
            "outside the span kept"
        );
        assert_eq!(d.latest_weight(), Some(Weight { time: H, kg: 80.0 }));
        assert_eq!(d.distance.get(&H), Some(&4000.0));

        let mut v = update(H, H + 10 * HOUR_S);
        v.vo2max = Some(vec![Vo2Reading {
            time: H + 60,
            value: 46.5,
        }]);
        d.merge(&v).unwrap();
        assert_eq!(
            d.vo2max,
            vec![Vo2Reading {
                time: H + 60,
                value: 46.5
            }]
        );
        assert_eq!(d.workouts.len(), 1, "a VO2 max alone leaves workouts be");
    }

    #[test]
    fn hours_of_nothing_are_no_record() {
        let mut d = HealthData::default();
        let mut u = update(H, H + 2 * HOUR_S);
        u.active_kcal = Some(vec![
            HourValue {
                start: H,
                value: 0.0,
            },
            HourValue {
                start: H + HOUR_S,
                value: 120.0,
            },
        ]);
        d.merge(&u).unwrap();
        assert_eq!(d.active_kcal.len(), 1);
    }

    #[test]
    fn a_wrong_update_is_refused_whole() {
        let mut d = HealthData::default();
        for bad in [
            HealthUpdate {
                workouts: Some(vec![workout(H, 0, "running")]),
                ..update(H, H + 1)
            },
            HealthUpdate {
                workouts: Some(vec![workout(H, 30, "Running!")]),
                ..update(H, H + 1)
            },
            HealthUpdate {
                weights: Some(vec![Weight { time: H, kg: 4.0 }]),
                ..update(H, H + 1)
            },
            HealthUpdate {
                vo2max: Some(vec![Vo2Reading {
                    time: H,
                    value: 250.0,
                }]),
                ..update(H, H + 1)
            },
            HealthUpdate {
                distance: Some(vec![HourValue {
                    start: H + 5,
                    value: 1.0,
                }]),
                ..update(H, H + 1)
            },
            update(H, H),
        ] {
            assert!(d.merge(&bad).is_err(), "{bad:?}");
        }
        assert_eq!(d, HealthData::default());
    }

    #[test]
    fn old_records_go() {
        let mut d = HealthData::default();
        let mut u = update(H - KEEP_RECORDS_S - 10, H + 1);
        u.workouts = Some(vec![
            workout(H - KEEP_RECORDS_S - 5, 30, "walking"),
            workout(H, 30, "walking"),
        ]);
        d.merge(&u).unwrap();
        assert_eq!(d.workouts.len(), 1);
    }

    #[test]
    fn a_file_from_before_reads_back() {
        let d: HealthData = serde_json::from_str("{}").unwrap();
        assert_eq!(d, HealthData::default());
        let d: HealthData = serde_json::from_str(
            r#"{"workouts":[{"start":1,"end":2,"kind":"yoga"}],"later_field":true}"#,
        )
        .unwrap();
        assert_eq!(d.workouts[0].title, None);
    }
}
