//! The ring's clock: when, on the calendar, a ring timestamp happened.
//!
//! The ring stamps events in deciseconds since it booted. It knows no
//! calendar; the calendar comes from `time_sync` events (tag `0x42`), which
//! pair a ring timestamp with the Unix time the phone told it (every sync
//! writes one), and from the phone anchors oura-store adds. A reboot starts
//! the counter again near zero, so the history is split into boot *epochs*,
//! each dated by its own anchors.
//!
//! This is a port of upstream's `tools/epoch_time.py` (itself mirroring
//! open_health's `RingClock`), kept behaviour for behaviour, including what
//! it refuses to date:
//! - a boot with no anchor, downloaded in one go (`MissingAnchor`);
//! - a counter that ran faster than wall time between two anchors
//!   (`AcceleratedCounter`: a fresh ring's first days do this);
//! - a stretch where the ring lost time across more than one reboot
//!   (`AmbiguousRebootStall`).
//!
//! Undated events are withheld rather than placed on a guessed day.

/// Within this many deciseconds below an epoch's highest timestamp, a row
/// still continues that epoch (six hours); a bigger drop is a reboot.
const EPOCH_RESET_SLACK_DS: i64 = 6 * 3600 * 10;
/// A dated event may lie this far after the moment it was downloaded.
const FUTURE_SLACK_S: f64 = 6.0 * 3600.0;
/// Two anchors of one boot agree when wall time and counter time differ by
/// less than this, or by less than [`ANCHOR_AGREEMENT_FRACTION`] of it.
const ANCHOR_AGREEMENT_S: f64 = 30.0 * 60.0;
const ANCHOR_AGREEMENT_FRACTION: f64 = 0.02;

const TAG_RING_START: u8 = 0x41;
const TAG_TIME_SYNC: u8 = 0x42;
const TAG_RTC: u8 = 0x85;

/// Why a timestamp has no calendar time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undated {
    MissingAnchor,
    AcceleratedCounter,
    AmbiguousRebootStall,
}

/// One row of the clock stream, in capture order.
#[derive(Clone, Copy, Debug)]
pub struct ClockRow {
    pub ds: i64,
    pub tag: u8,
    /// For time-sync rows: the Unix time they carry.
    pub unix: Option<i64>,
    pub captured: i64,
}

#[derive(Clone, Debug)]
struct Epoch {
    min_ds: i64,
    max_ds: i64,
    /// The capture time of the row with the highest timestamp.
    fallback_unix: i64,
    capture_min: i64,
    capture_max: i64,
    anchors: Vec<(i64, i64)>,
    boots: Vec<i64>,
}

impl Epoch {
    fn holds(&self, ds: i64) -> bool {
        self.min_ds - EPOCH_RESET_SLACK_DS <= ds && ds <= self.max_ds + EPOCH_RESET_SLACK_DS
    }

    fn capture_distance(&self, captured: i64) -> i64 {
        if captured < self.capture_min {
            self.capture_min - captured
        } else if captured > self.capture_max {
            captured - self.capture_max
        } else {
            0
        }
    }
}

enum Bracket {
    Consistent,
    Stalled((i64, i64), (i64, i64)),
    Erratic,
}

/// How the anchors either side of `ds` relate (anchors sorted by ds).
fn bracket(anchors: &[(i64, i64)], ds: i64) -> Bracket {
    let idx = anchors.partition_point(|&(a, _)| a < ds);
    if idx == 0 || idx >= anchors.len() || anchors[idx].0 == ds {
        return Bracket::Consistent;
    }
    let (prev, next) = (anchors[idx - 1], anchors[idx]);
    let wall_s = (next.1 - prev.1) as f64;
    let counter_s = (next.0 - prev.0) as f64 / 10.0;
    let tolerance = ANCHOR_AGREEMENT_S.max(counter_s * ANCHOR_AGREEMENT_FRACTION);
    if wall_s < counter_s - tolerance {
        Bracket::Erratic
    } else if wall_s > counter_s + tolerance {
        Bracket::Stalled(prev, next)
    } else {
        Bracket::Consistent
    }
}

/// The ring's clock, built once from the whole clock stream.
#[derive(Clone, Debug, Default)]
pub struct Clock {
    epochs: Vec<Epoch>,
}

impl Clock {
    /// Build the epochs. `rows` must be in capture order (as oura-store's
    /// `decoded_events` returns them): rows sharing a capture second keep
    /// their order, which is what shows a reboot.
    pub fn build(rows: impl IntoIterator<Item = ClockRow>) -> Clock {
        let mut epochs: Vec<Epoch> = Vec::new();
        for r in rows {
            match epochs.last_mut() {
                Some(e) if r.ds >= e.max_ds - EPOCH_RESET_SLACK_DS => {
                    if r.ds >= e.max_ds {
                        e.max_ds = r.ds;
                        e.fallback_unix = r.captured;
                    }
                    e.min_ds = e.min_ds.min(r.ds);
                    e.capture_min = e.capture_min.min(r.captured);
                    e.capture_max = e.capture_max.max(r.captured);
                }
                _ => epochs.push(Epoch {
                    min_ds: r.ds,
                    max_ds: r.ds,
                    fallback_unix: r.captured,
                    capture_min: r.captured,
                    capture_max: r.captured,
                    anchors: Vec::new(),
                    boots: Vec::new(),
                }),
            }
            let e = epochs.last_mut().expect("just pushed");
            if r.tag == TAG_RING_START {
                e.boots.push(r.ds);
            }
            if r.tag == TAG_TIME_SYNC || r.tag == TAG_RTC {
                if let Some(unix) = r.unix {
                    e.anchors.push((r.ds, unix));
                }
            }
        }
        for e in &mut epochs {
            e.anchors.sort();
        }
        Clock { epochs }
    }

    /// Whether any anchor exists at all: without one nothing can be dated.
    pub fn has_anchors(&self) -> bool {
        self.epochs.iter().any(|e| !e.anchors.is_empty())
    }

    /// The Unix time (seconds, fractional) of ring timestamp `ds`, captured
    /// at `captured`, or why it has none.
    pub fn date(&self, ds: i64, captured: i64) -> Result<f64, Undated> {
        let e = self.epoch_for(ds, captured).ok_or(Undated::MissingAnchor)?;
        if e.anchors.is_empty() {
            return Err(Undated::MissingAnchor);
        }
        let (anchor_ds, anchor_unix) = nearest(&e.anchors, ds);
        let predicted = anchor_unix as f64 + (ds - anchor_ds) as f64 / 10.0;
        let ceiling = captured as f64 + FUTURE_SLACK_S;
        match bracket(&e.anchors, ds) {
            Bracket::Erratic => Err(Undated::AcceleratedCounter),
            Bracket::Stalled(before, after) => {
                let late = after.1 as f64 - (after.0 - ds) as f64 / 10.0;
                let early = before.1 as f64 + (ds - before.0) as f64 / 10.0;
                let boots: Vec<i64> = e
                    .boots
                    .iter()
                    .copied()
                    .filter(|&b| before.0 < b && b <= after.0)
                    .collect();
                if let (Some(&first), Some(&last)) = (boots.iter().min(), boots.iter().max()) {
                    if first <= ds && ds < last {
                        return Err(Undated::AmbiguousRebootStall);
                    }
                    return Ok(if ds >= last { late } else { early });
                }
                Ok(if late <= ceiling { late } else { early })
            }
            Bracket::Consistent => {
                if predicted <= ceiling {
                    return Ok(predicted);
                }
                // Only borrow another boot's clock when this ds continues it.
                self.epochs
                    .iter()
                    .filter(|other| other.holds(ds))
                    .flat_map(|other| other.anchors.iter())
                    .map(|&(a_ds, a_unix)| a_unix as f64 + (ds - a_ds) as f64 / 10.0)
                    .filter(|&t| t <= ceiling)
                    .reduce(f64::max)
                    .ok_or(Undated::AcceleratedCounter)
            }
        }
    }

    /// The epoch `ds` belongs to: among those whose range holds it, the one
    /// downloaded closest to `captured`.
    fn epoch_for(&self, ds: i64, captured: i64) -> Option<&Epoch> {
        self.epochs
            .iter()
            .filter(|e| e.holds(ds))
            .min_by_key(|e| e.capture_distance(captured))
    }
}

fn nearest(anchors: &[(i64, i64)], ds: i64) -> (i64, i64) {
    *anchors
        .iter()
        .min_by_key(|(a, _)| (a - ds).abs())
        .expect("non-empty")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(ds: i64, captured: i64) -> ClockRow {
        ClockRow {
            ds,
            tag: 0x60,
            unix: None,
            captured,
        }
    }
    fn anchor(ds: i64, unix: i64, captured: i64) -> ClockRow {
        ClockRow {
            ds,
            tag: TAG_TIME_SYNC,
            unix: Some(unix),
            captured,
        }
    }
    fn boot(ds: i64, captured: i64) -> ClockRow {
        ClockRow {
            ds,
            tag: TAG_RING_START,
            unix: None,
            captured,
        }
    }

    const T0: i64 = 1_766_000_000; // a Unix time in Dec 2025
    const SYNC: i64 = T0 + 100_000; // when it was all downloaded

    #[test]
    fn a_time_sync_dates_its_boot_both_ways() {
        let c = Clock::build([
            row(1_000, SYNC),
            anchor(36_000, T0, SYNC),
            row(72_000, SYNC),
        ]);
        assert_eq!(c.date(36_000, SYNC), Ok(T0 as f64));
        assert_eq!(c.date(1_000, SYNC), Ok(T0 as f64 - 3_500.0));
        assert_eq!(c.date(72_000, SYNC), Ok(T0 as f64 + 3_600.0));
    }

    #[test]
    fn no_anchor_means_no_date() {
        let c = Clock::build([row(1_000, SYNC), row(2_000, SYNC)]);
        assert!(!c.has_anchors());
        assert_eq!(c.date(1_000, SYNC), Err(Undated::MissingAnchor));
    }

    #[test]
    fn a_reboot_starts_an_epoch_that_needs_its_own_anchor() {
        // Boot 1 is anchored; the ring rebooted (counter back near zero) and
        // boot 2 has no anchor: its rows are not dated with boot 1's clock.
        let c = Clock::build([
            anchor(1_000_000, T0, SYNC),
            row(1_100_000, SYNC),
            boot(50, SYNC),
            row(5_000, SYNC),
        ]);
        assert!(c.date(1_100_000, SYNC).is_ok());
        assert_eq!(c.date(5_000, SYNC), Err(Undated::MissingAnchor));
    }

    #[test]
    fn the_nearest_anchor_wins() {
        // Two consistent anchors 10 h apart, the second 5 s late: each half
        // of the night takes the nearer one.
        let c = Clock::build([
            anchor(0, T0, SYNC),
            row(100_000, SYNC),
            anchor(360_000, T0 + 36_005, SYNC),
        ]);
        assert_eq!(c.date(10, SYNC), Ok(T0 as f64 + 1.0));
        assert_eq!(c.date(350_000, SYNC), Ok(T0 as f64 + 35_005.0));
    }

    #[test]
    fn an_accelerated_counter_is_not_dated() {
        // 100 h of counter between anchors one hour apart on the wall.
        let c = Clock::build([
            anchor(0, T0, SYNC),
            row(1_800_000, SYNC),
            anchor(3_600_000, T0 + 3_600, SYNC),
        ]);
        assert_eq!(c.date(1_800_000, SYNC), Err(Undated::AcceleratedCounter));
    }

    #[test]
    fn a_stall_takes_the_later_anchor_after_the_reboot() {
        // The ring was off for a day between anchors (wall time ran on, the
        // counter didn't), with one reboot: before it the early clock, after
        // it the late one.
        let day = 86_400;
        let c = Clock::build([
            anchor(0, T0, SYNC),
            row(18_000, SYNC),
            boot(36_000, SYNC),
            row(54_000, SYNC),
            anchor(72_000, T0 + day + 7_200, SYNC),
        ]);
        assert_eq!(c.date(18_000, SYNC), Ok(T0 as f64 + 1_800.0));
        assert_eq!(
            c.date(54_000, SYNC),
            Ok((T0 + day + 7_200) as f64 - 1_800.0)
        );
    }

    #[test]
    fn a_stall_over_two_reboots_is_ambiguous_between_them() {
        let day = 86_400;
        let c = Clock::build([
            anchor(0, T0, SYNC),
            boot(20_000, SYNC),
            row(30_000, SYNC),
            boot(40_000, SYNC),
            anchor(72_000, T0 + day, SYNC),
        ]);
        assert_eq!(c.date(30_000, SYNC), Err(Undated::AmbiguousRebootStall));
        assert!(c.date(50_000, SYNC).is_ok());
    }

    #[test]
    fn a_date_far_after_its_download_is_refused() {
        // Extrapolating 10 days past an anchor lands after the download.
        let c = Clock::build([anchor(0, T0, T0), row(8_640_000, T0)]);
        assert_eq!(c.date(8_640_000, T0), Err(Undated::AcceleratedCounter));
    }
}
