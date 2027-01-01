//! Naps: daytime sleep, told apart from a night's and counted beside it.
//!
//! The ring reports every sleep it detects as a bedtime period, a doze on
//! the sofa as much as a night. [`kind`] says which one a bedtime is: a nap
//! is short (under [`MAX_NAP_S`] in bed) *and* in the daytime (its midpoint
//! from [`DAY_FROM_H`] to [`DAY_TO_H`], local time). Anything else is a
//! night: a long sleep in the day is somebody's main sleep (a night shift),
//! and a short one in the small hours is a piece of a broken night.
//!
//! [`days`] puts both on the calendar: for each local day, the sleep of the
//! night that ended on it and of the naps taken in it. Pure: the local UTC
//! offset comes in as a function, so tests choose the time zone.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::export::civil;
use crate::nights::Summary;

/// A bedtime this long or longer is never a nap.
pub const MAX_NAP_S: i64 = 3 * 3600;
/// The daytime, in local hours: a nap's midpoint is at or after
/// [`DAY_FROM_H`] and before [`DAY_TO_H`].
pub const DAY_FROM_H: f64 = 9.0;
pub const DAY_TO_H: f64 = 21.0;

const DAY_S: i64 = 86_400;

/// What a bedtime is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Night,
    Nap,
}

/// Whether the bedtime from `start_unix` to `end_unix` is a night or a nap.
/// `utc_offset_s` gives the local offset at a time.
pub fn kind(start_unix: i64, end_unix: i64, utc_offset_s: &dyn Fn(i64) -> i64) -> Kind {
    if end_unix - start_unix >= MAX_NAP_S {
        return Kind::Night;
    }
    let mid = start_unix + (end_unix - start_unix) / 2;
    let hour = (mid + utc_offset_s(mid)).rem_euclid(DAY_S) as f64 / 3600.0;
    if (DAY_FROM_H..DAY_TO_H).contains(&hour) {
        Kind::Nap
    } else {
        Kind::Night
    }
}

/// One local day's sleep.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Day {
    /// Local date, `YYYY-MM-DD`; `start` is its midnight.
    pub date: String,
    pub start: i64,
    /// Sleep in the nights that ended this day; `None` when none did.
    pub night_s: Option<i64>,
    /// How many naps ended this day, and the sleep in them.
    pub naps: usize,
    pub nap_s: i64,
    /// Night and naps together.
    pub total_s: i64,
}

/// The time asleep in a bedtime: by its stages, else its time in bed.
pub fn asleep_s(s: &Summary) -> i64 {
    s.total_sleep_s.map_or(s.time_in_bed_s, i64::from)
}

/// Sleep by local day, oldest first: each night and nap counts for the day
/// it ended on. Only days with some sleep are listed: a day without is a
/// day without data (the ring on its charger), not a day without sleep.
pub fn days<'a>(
    nights: impl IntoIterator<Item = &'a Summary>,
    naps: impl IntoIterator<Item = &'a Summary>,
    utc_offset_s: &dyn Fn(i64) -> i64,
) -> Vec<Day> {
    let mut days: BTreeMap<i64, Day> = BTreeMap::new();
    for (n, nap) in nights
        .into_iter()
        .map(|n| (n, false))
        .chain(naps.into_iter().map(|n| (n, true)))
    {
        let offset = utc_offset_s(n.end_unix);
        let d = (n.end_unix + offset).div_euclid(DAY_S);
        let day = days.entry(d).or_insert_with(|| {
            let (y, m, dd) = civil(d);
            Day {
                date: format!("{y:04}-{m:02}-{dd:02}"),
                start: d * DAY_S - offset,
                night_s: None,
                naps: 0,
                nap_s: 0,
                total_s: 0,
            }
        });
        if nap {
            day.naps += 1;
            day.nap_s += asleep_s(n);
        } else {
            *day.night_s.get_or_insert(0) += asleep_s(n);
        }
    }
    let mut days: Vec<Day> = days.into_values().collect();
    for d in &mut days {
        d.total_s = d.night_s.unwrap_or(0) + d.nap_s;
    }
    days
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nights::Baselines;

    /// 1 Dec 2025, 00:00 UTC.
    const MIDNIGHT: i64 = 1_764_547_200;
    const H: i64 = 3600;

    fn utc(_: i64) -> i64 {
        0
    }

    /// A bedtime from `from_h` hours after [`MIDNIGHT`], `hours` long.
    fn bed(from_h: f64, hours: f64, asleep_s: Option<u32>) -> Summary {
        let start = MIDNIGHT + (from_h * H as f64) as i64;
        let end = start + (hours * H as f64) as i64;
        Summary {
            id: start,
            kind: kind(start, end, &utc),
            source: "ring",
            start_unix: start,
            end_unix: end,
            time_in_bed_s: end - start,
            total_sleep_s: asleep_s,
            efficiency: None,
            stages_source: None,
            deep_s: None,
            light_s: None,
            rem_s: None,
            awake_s: None,
            sleep_score: None,
            readiness_score: None,
            hr_lowest: None,
            hr_average: None,
            hrv_average: None,
            temperature: None,
            temperature_deviation: None,
            spo2_average: None,
            breathing_dips_per_hour: None,
            baselines: Baselines::default(),
        }
    }

    fn kind_at(from_h: f64, hours: f64) -> Kind {
        let s = bed(from_h, hours, None);
        kind(s.start_unix, s.end_unix, &utc)
    }

    #[test]
    fn a_short_sleep_in_the_day_is_a_nap() {
        assert_eq!(kind_at(14.0, 0.75), Kind::Nap, "after lunch");
        assert_eq!(kind_at(8.5, 1.0), Kind::Nap, "its midpoint is 09:00");
        assert_eq!(kind_at(19.5, 2.5), Kind::Nap, "its midpoint is 20:45");
        assert_eq!(kind_at(13.0, 2.99), Kind::Nap);
    }

    #[test]
    fn long_or_at_night_is_a_night() {
        assert_eq!(kind_at(23.0, 8.0), Kind::Night);
        assert_eq!(kind_at(13.0, 3.0), Kind::Night, "three hours is no nap");
        assert_eq!(kind_at(9.0, 7.0), Kind::Night, "a night shift's sleep");
        assert_eq!(kind_at(2.0, 1.5), Kind::Night, "a piece of a broken night");
        assert_eq!(kind_at(7.0, 1.5), Kind::Night, "back to sleep at dawn");
        assert_eq!(kind_at(20.5, 1.0), Kind::Night, "its midpoint is 21:00");
    }

    #[test]
    fn the_daytime_is_local() {
        // 03:00–04:00 UTC is 14:00–15:00 in UTC+11, and the reverse.
        let (start, end) = (MIDNIGHT + 3 * H, MIDNIGHT + 4 * H);
        assert_eq!(kind(start, end, &utc), Kind::Night);
        assert_eq!(kind(start, end, &|_| 11 * H), Kind::Nap);
        let (start, end) = (MIDNIGHT + 14 * H, MIDNIGHT + 15 * H);
        assert_eq!(kind(start, end, &|_| 11 * H), Kind::Night);
    }

    #[test]
    fn days_count_the_night_that_ended_and_the_naps_taken() {
        let nights = [
            bed(-1.0, 8.0, Some(7 * 3600)), // Sun 23:00 → Mon 07:00
            bed(23.0, 8.0, None),           // Mon 23:00 → Tue 07:00, not staged
            bed(72.5, 6.0, Some(5 * 3600)), // Thu 00:30 → 06:30
        ];
        let naps = [
            bed(13.0, 1.0, Some(2_700)),
            bed(17.0, 0.5, None),
            bed(24.0 + 14.0, 1.0, Some(3_000)),
        ];
        let days = days(&nights, &naps, &utc);
        assert_eq!(
            days,
            [
                Day {
                    date: "2025-12-01".into(),
                    start: MIDNIGHT,
                    night_s: Some(7 * 3600),
                    naps: 2,
                    nap_s: 2_700 + 1_800,
                    total_s: 7 * 3600 + 4_500,
                },
                Day {
                    date: "2025-12-02".into(),
                    start: MIDNIGHT + 86_400,
                    night_s: Some(8 * 3600),
                    naps: 1,
                    nap_s: 3_000,
                    total_s: 8 * 3600 + 3_000,
                },
                // Wednesday had no sleep recorded: not listed.
                Day {
                    date: "2025-12-04".into(),
                    start: MIDNIGHT + 3 * 86_400,
                    night_s: Some(5 * 3600),
                    naps: 0,
                    nap_s: 0,
                    total_s: 5 * 3600,
                },
            ]
        );
    }

    #[test]
    fn a_day_is_the_local_one() {
        // A night ending 23:30 UTC on Monday ends on Tuesday in UTC+2; a
        // broken night's two pieces add up.
        let nights = [bed(15.5, 8.0, Some(1_000)), bed(23.6, 1.0, Some(500))];
        let days = days(&nights, &[], &|_| 2 * H);
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].date, "2025-12-02");
        assert_eq!(days[0].start, MIDNIGHT + 86_400 - 2 * H);
        assert_eq!(days[0].night_s, Some(1_500));
        assert_eq!((days[0].naps, days[0].total_s), (0, 1_500));
    }

    #[test]
    fn as_json() {
        assert_eq!(serde_json::to_value(Kind::Nap).unwrap(), "nap");
        assert_eq!(serde_json::to_value(Kind::Night).unwrap(), "night");
        let d = &days(&[bed(-1.0, 8.0, None)], &[], &utc)[0];
        assert_eq!(
            serde_json::to_value(d).unwrap(),
            serde_json::json!({
                "date": "2025-12-01", "start": MIDNIGHT, "night_s": 28_800,
                "naps": 0, "nap_s": 0, "total_s": 28_800
            })
        );
    }
}
