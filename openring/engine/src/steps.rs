//! Steps: an average of up to three estimates, hour by hour.
//!
//! The ring keeps no step count anyone has decoded (see [`crate::activity`]),
//! so each hour takes the mean of the estimates it has:
//!
//! - **motion**: the ring's motion records (`motion_event`, `0x47`): seconds
//!   of rhythmic gait and of light and hard movement in each window. The
//!   cadences are sbilling/cracked-oura's (MIT): a gait window counts
//!   [`WALK_CADENCE`] steps a second of light movement and
//!   [`RUN_CADENCE`] (or [`SPRINT_CADENCE`] above [`SPRINT_SECONDS`]) a
//!   second of hard movement; without gait, [`ARHYTHMIC_CADENCE`] a hard second;
//! - **met**: the ring's MET levels (`activity_information`, `0x50`):
//!   [`MET_RUN_RATE`] steps a minute at or above [`MET_RUN`],
//!   [`MET_WALK_RATE`] at or above [`MET_WALK`], none below. These rates
//!   are Th0rgal/open_health's (MIT), from the same author as upstream;
//! - **phone**: the phone's own count, from Health Connect, when the owner
//!   turns it on. The shell sends it by the hour ([`PhoneSteps`]); an hour
//!   the phone recorded nothing (left on a desk) has no phone estimate,
//!   rather than a zero.
//!
//! An hour's estimate is the mean of those it has, rounded. Pure: the ring's
//! side comes from [`RingHours`], built with the activity; the phone's is
//! merged in when activity is served, as it changes apart from the database.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const HOUR_S: i64 = 3600;

pub const WALK_CADENCE: f64 = 1.65;
pub const RUN_CADENCE: f64 = 2.1;
pub const SPRINT_CADENCE: f64 = 2.7;
pub const SPRINT_SECONDS: u8 = 20;
pub const ARHYTHMIC_CADENCE: f64 = 1.4;

pub const MET_RUN: f64 = 7.0;
pub const MET_WALK: f64 = 2.5;
pub const MET_RUN_RATE: f64 = 150.0;
pub const MET_WALK_RATE: f64 = 105.0;

/// The phone's hours kept, back from the newest (Activity shows weeks).
pub const PHONE_KEEP_S: i64 = 90 * 24 * HOUR_S;
/// More in one hour is no phone's count.
pub const PHONE_MAX_PER_HOUR: u32 = 40_000;

/// The data dir's file for the phone's hours.
pub const PHONE_FILE: &str = "phone_steps.json";

/// Steps in one motion window, from upstream's `motion_event` fields.
pub fn from_motion(regular: bool, low: u8, high: u8) -> f64 {
    if regular {
        let walking = low.saturating_sub(high) as f64;
        let cadence = if high >= SPRINT_SECONDS {
            SPRINT_CADENCE
        } else {
            RUN_CADENCE
        };
        high as f64 * cadence + walking * WALK_CADENCE
    } else {
        high as f64 * ARHYTHMIC_CADENCE
    }
}

/// Steps in one MET bin of `bin_s` seconds.
pub fn from_met(met: f64, bin_s: i64) -> f64 {
    let rate = if met >= MET_RUN {
        MET_RUN_RATE
    } else if met >= MET_WALK {
        MET_WALK_RATE
    } else {
        0.0
    };
    rate * bin_s as f64 / 60.0
}

/// The start of the hour `t` falls in.
pub fn hour_of(t: i64) -> i64 {
    t - t.rem_euclid(HOUR_S)
}

/// The ring's two estimates, by the hour. An hour is present for a source
/// when the ring sent that source's records in it, even if they say zero.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RingHours {
    pub motion: BTreeMap<i64, f64>,
    pub met: BTreeMap<i64, f64>,
}

impl RingHours {
    pub fn add_motion(&mut self, t: i64, steps: f64) {
        *self.motion.entry(hour_of(t)).or_default() += steps;
    }

    pub fn add_met(&mut self, t: i64, steps: f64) {
        *self.met.entry(hour_of(t)).or_default() += steps;
    }
}

/// The phone's count by the hour, as the shell last sent it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PhoneSteps {
    /// Hour start (unix seconds) → steps.
    #[serde(default)]
    pub hours: BTreeMap<i64, u32>,
}

/// One hour the shell sends.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct PhoneHour {
    pub start: i64,
    pub steps: u32,
}

impl PhoneSteps {
    /// Take the shell's hours: each replaces what was there for its hour
    /// (a count grows while the hour is still running), and hours older than
    /// [`PHONE_KEEP_S`] before the newest go. Refused whole if one is wrong.
    pub fn merge(&mut self, hours: &[PhoneHour]) -> Result<(), String> {
        for h in hours {
            if h.start.rem_euclid(HOUR_S) != 0 || h.start <= 0 {
                return Err(format!("{} is not the start of an hour", h.start));
            }
            if h.steps > PHONE_MAX_PER_HOUR {
                return Err(format!("{} steps in an hour is not a count", h.steps));
            }
        }
        for h in hours {
            if h.steps == 0 {
                self.hours.remove(&h.start);
            } else {
                self.hours.insert(h.start, h.steps);
            }
        }
        if let Some(&newest) = self.hours.keys().next_back() {
            self.hours.retain(|&t, _| t > newest - PHONE_KEEP_S);
        }
        Ok(())
    }
}

/// One hour of steps: each estimate it has, and their mean.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StepHour {
    /// Unix seconds, the start of the hour.
    pub start: i64,
    pub motion: Option<u32>,
    pub met: Option<u32>,
    pub phone: Option<u32>,
    /// The mean of the estimates present, rounded.
    pub steps: u32,
    /// Metres: Health Connect's measured distance for the hour when it has
    /// one, else the steps at [`STRIDE_M`] (ecore's `actinfo_steps_to_meters`).
    pub distance_m: f64,
    /// Whether [`StepHour::distance_m`] was measured (Health Connect).
    pub distance_measured: bool,
}

/// Metres a step, as upstream's `metabolic::steps_to_meters`.
pub const STRIDE_M: f64 = 0.762;

/// Steps as served: every hour any estimate covers, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Steps {
    /// Always an estimate: there is no decoded step count to give.
    pub estimated: bool,
    /// Which estimates appear anywhere: `motion`, `met`, `phone`.
    pub sources: Vec<&'static str>,
    pub hours: Vec<StepHour>,
    /// The ring's own step events (`0x51`, `0x52`, `0x7e`, `0x7f`), kept
    /// for when a decoder can read them.
    pub stored_events: usize,
}

impl Steps {
    /// `distance`: metres by the hour that Health Connect measured.
    pub fn combine(
        ring: &RingHours,
        phone: &PhoneSteps,
        distance: &BTreeMap<i64, f64>,
        stored_events: usize,
    ) -> Steps {
        let round = |v: f64| v.max(0.0).round() as u32;
        let mut hours: BTreeMap<i64, StepHour> = BTreeMap::new();
        fn at(hours: &mut BTreeMap<i64, StepHour>, t: i64) -> &mut StepHour {
            hours.entry(t).or_insert(StepHour {
                start: t,
                motion: None,
                met: None,
                phone: None,
                steps: 0,
                distance_m: 0.0,
                distance_measured: false,
            })
        }
        for (&t, &v) in &ring.motion {
            at(&mut hours, t).motion = Some(round(v));
        }
        for (&t, &v) in &ring.met {
            at(&mut hours, t).met = Some(round(v));
        }
        for (&t, &v) in &phone.hours {
            at(&mut hours, t).phone = Some(v);
        }
        for (&t, &m) in distance {
            let h = at(&mut hours, t);
            h.distance_m = m;
            h.distance_measured = true;
        }
        let mut hours: Vec<StepHour> = hours.into_values().collect();
        for h in &mut hours {
            let present: Vec<u32> = [h.motion, h.met, h.phone].into_iter().flatten().collect();
            if !present.is_empty() {
                h.steps =
                    round(present.iter().map(|&v| v as f64).sum::<f64>() / present.len() as f64);
            }
            if !h.distance_measured {
                h.distance_m = h.steps as f64 * STRIDE_M;
            }
            h.distance_m = h.distance_m.round();
        }
        let mut sources = Vec::new();
        for (name, any) in [
            ("motion", hours.iter().any(|h| h.motion.is_some())),
            ("met", hours.iter().any(|h| h.met.is_some())),
            ("phone", hours.iter().any(|h| h.phone.is_some())),
        ] {
            if any {
                sources.push(name);
            }
        }
        Steps {
            estimated: true,
            sources,
            hours,
            stored_events,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 1_764_630_000 - 1_764_630_000 % HOUR_S;

    #[test]
    fn motion_counts_gait_as_walking_and_hard_seconds_faster() {
        // 30 s of rhythmic gait, 10 of them hard: 20 × 1.65 + 10 × 2.1.
        assert!((from_motion(true, 30, 10) - (33.0 + 21.0)).abs() < 1e-9);
        // Hard enough to be a sprint.
        assert!((from_motion(true, 25, 25) - 25.0 * 2.7).abs() < 1e-9);
        // No gait: only hard movement counts, slowly.
        assert!((from_motion(false, 30, 10) - 14.0).abs() < 1e-9);
        assert_eq!(from_motion(false, 30, 0), 0.0, "fidgeting is no steps");
    }

    #[test]
    fn met_counts_by_intensity_and_bin_length() {
        assert_eq!(from_met(1.2, 60), 0.0);
        assert_eq!(from_met(3.0, 60), 105.0);
        assert_eq!(from_met(8.0, 60), 150.0);
        assert_eq!(from_met(3.0, 30), 52.5);
    }

    #[test]
    fn each_hour_is_the_mean_of_the_estimates_it_has() {
        let mut ring = RingHours::default();
        ring.add_motion(H + 10, 900.0);
        ring.add_motion(H + 20, 100.0); // the same hour: 1000
        ring.add_met(H + 30, 2000.0);
        ring.add_met(H + HOUR_S + 5, 600.0); // the next hour: MET only
        let mut phone = PhoneSteps::default();
        phone
            .merge(&[
                PhoneHour {
                    start: H,
                    steps: 1500,
                },
                PhoneHour {
                    start: H + 2 * HOUR_S,
                    steps: 300,
                },
            ])
            .unwrap();
        let s = Steps::combine(&ring, &phone, &BTreeMap::new(), 4);
        assert!(s.estimated);
        assert_eq!(s.sources, vec!["motion", "met", "phone"]);
        assert_eq!(s.stored_events, 4);
        let got: Vec<_> = s
            .hours
            .iter()
            .map(|h| (h.start - H, h.motion, h.met, h.phone, h.steps))
            .collect();
        assert_eq!(s.hours[0].distance_m, (1500.0 * STRIDE_M).round());
        assert!(!s.hours[0].distance_measured);
        assert_eq!(
            got,
            vec![
                (0, Some(1000), Some(2000), Some(1500), 1500),
                (HOUR_S, None, Some(600), None, 600),
                (2 * HOUR_S, None, None, Some(300), 300),
            ]
        );
    }

    #[test]
    fn a_ring_hour_of_zero_still_counts_as_an_estimate() {
        // Sitting all hour: the ring says 0, the phone (carried) says 400.
        let mut ring = RingHours::default();
        ring.add_met(H, 0.0);
        let mut phone = PhoneSteps::default();
        phone
            .merge(&[PhoneHour {
                start: H,
                steps: 400,
            }])
            .unwrap();
        assert_eq!(
            Steps::combine(&ring, &phone, &BTreeMap::new(), 0).hours[0].steps,
            200
        );
    }

    #[test]
    fn measured_distance_wins_and_an_hour_of_only_distance_has_no_steps() {
        let mut ring = RingHours::default();
        ring.add_met(H, 1000.0);
        let distance = BTreeMap::from([(H, 900.0), (H + HOUR_S, 300.0)]);
        let s = Steps::combine(&ring, &PhoneSteps::default(), &distance, 0);
        assert_eq!(
            (s.hours[0].distance_m, s.hours[0].distance_measured),
            (900.0, true)
        );
        assert_eq!((s.hours[1].steps, s.hours[1].distance_m), (0, 300.0));
        assert_eq!(s.sources, vec!["met"], "distance is no step estimate");
    }

    #[test]
    fn nothing_at_all_is_no_hours_and_no_sources() {
        let s = Steps::combine(
            &RingHours::default(),
            &PhoneSteps::default(),
            &BTreeMap::new(),
            0,
        );
        assert_eq!((s.hours.len(), s.sources.len()), (0, 0));
    }

    #[test]
    fn the_phone_replaces_an_hour_and_forgets_old_ones() {
        let mut p = PhoneSteps::default();
        let hour = |start, steps| PhoneHour { start, steps };
        p.merge(&[hour(H, 100), hour(H + HOUR_S, 50)]).unwrap();
        p.merge(&[hour(H + HOUR_S, 80)]).unwrap();
        assert_eq!(p.hours.get(&(H + HOUR_S)), Some(&80), "a later count wins");
        p.merge(&[hour(H, 0)]).unwrap();
        assert!(!p.hours.contains_key(&H), "zero is no record");
        p.merge(&[hour(H + PHONE_KEEP_S + HOUR_S, 10)]).unwrap();
        assert!(
            !p.hours.contains_key(&(H + HOUR_S)),
            "older than the window"
        );
    }

    #[test]
    fn the_phone_is_refused_whole_for_a_wrong_hour() {
        let mut p = PhoneSteps::default();
        let bad = [
            PhoneHour {
                start: H,
                steps: 10,
            },
            PhoneHour {
                start: H + 60,
                steps: 10,
            },
        ];
        assert!(p.merge(&bad).is_err());
        assert!(p.hours.is_empty());
        assert!(p
            .merge(&[PhoneHour {
                start: H,
                steps: 50_000
            }])
            .is_err());
    }

    #[test]
    fn a_file_from_before_reads_back() {
        let p: PhoneSteps = serde_json::from_str("{}").unwrap();
        assert!(p.hours.is_empty());
        let p: PhoneSteps = serde_json::from_str(&format!("{{\"hours\":{{\"{H}\":12}}}}")).unwrap();
        assert_eq!(p.hours.get(&H), Some(&12));
    }
}
