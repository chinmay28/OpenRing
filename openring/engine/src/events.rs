//! The ring's events as a person can read them: how many of each kind, and
//! the newest ones, dated by the ring's clock.
//!
//! Pure over oura-store's `decoded_events` rows; [`crate::analysis`] caches it
//! with the nights. The phone's clock anchors, which oura-store merges into
//! those rows as `time_sync` events, are not the ring's and are left out.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use crate::nights::{ring_clock, EventRow};

/// How many of the newest events the log keeps.
pub const RECENT: usize = 100;

const TAG_TIME_SYNC: u8 = 0x42;

#[derive(Debug, Default, Serialize)]
pub struct EventLog {
    /// Decoded events from the ring.
    pub total: usize,
    /// One row per kind, the most frequent first.
    pub kinds: Vec<Kind>,
    /// The newest events, newest first.
    pub recent: Vec<Entry>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Kind {
    pub tag: u8,
    pub name: &'static str,
    pub count: usize,
    /// When the newest one happened, if the clock could date it.
    pub latest_unix: Option<i64>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Entry {
    pub tag: u8,
    pub name: &'static str,
    /// When it happened, if the clock could date it.
    pub unix: Option<i64>,
    /// The decoder's fields, as oura-store holds them.
    pub data: Value,
}

impl EventLog {
    /// The log of `rows` (in capture order), keeping the `keep` newest.
    pub fn build(rows: &[EventRow], keep: usize) -> EventLog {
        let clock = ring_clock(rows);
        let mut kinds: BTreeMap<u8, Kind> = BTreeMap::new();
        let mut ring = Vec::new();
        for (ds, tag, json, captured) in rows {
            let data: Value = serde_json::from_str(json).unwrap_or(Value::Null);
            if *tag == TAG_TIME_SYNC && data.get("source").and_then(Value::as_str) == Some("phone")
            {
                continue;
            }
            let unix = clock.date(*ds, *captured).ok().map(|u| u.round() as i64);
            let kind = kinds.entry(*tag).or_insert_with(|| Kind {
                tag: *tag,
                name: name(*tag),
                count: 0,
                latest_unix: None,
            });
            kind.count += 1;
            kind.latest_unix = kind.latest_unix.max(unix);
            ring.push((*tag, unix, data));
        }
        let total = ring.len();
        let recent = ring
            .into_iter()
            .rev()
            .take(keep)
            .map(|(tag, unix, data)| Entry {
                tag,
                name: name(tag),
                unix,
                data,
            })
            .collect();
        let mut kinds: Vec<Kind> = kinds.into_values().collect();
        kinds.sort_by(|a, b| b.count.cmp(&a.count).then(a.tag.cmp(&b.tag)));
        EventLog {
            total,
            kinds,
            recent,
        }
    }
}

fn name(tag: u8) -> &'static str {
    oura_protocol::events::event_name(tag)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const T0: i64 = 1_764_630_000;

    fn row(ds: i64, tag: u8, v: Value) -> EventRow {
        (ds, tag, v.to_string(), T0 + ds / 10 + 60)
    }

    fn rows() -> Vec<EventRow> {
        vec![
            // The ring's own clock sync dates everything after it.
            row(1_000, 0x42, json!({"unix_time": T0 + 100})),
            row(1_100, 0x46, json!({"temp_c": 34.5})),
            row(1_200, 0x46, json!({"temp_c": 34.7})),
            // A phone anchor: not one of the ring's events.
            row(
                1_250,
                0x42,
                json!({"unix_time": T0 + 125, "source": "phone"}),
            ),
            row(1_300, 0x60, json!({"ibi": [800]})),
        ]
    }

    #[test]
    fn counts_kinds_and_keeps_the_newest_first() {
        let log = EventLog::build(&rows(), 2);
        assert_eq!(log.total, 4, "the phone's anchor is left out");
        assert_eq!(
            log.kinds[0],
            Kind {
                tag: 0x46,
                name: name(0x46),
                count: 2,
                latest_unix: Some(T0 + 120),
            }
        );
        assert_eq!(log.kinds.len(), 3);
        assert_eq!(log.kinds[1].tag, 0x42, "ties by tag");
        let recent: Vec<(u8, Option<i64>)> = log.recent.iter().map(|e| (e.tag, e.unix)).collect();
        assert_eq!(recent, [(0x60, Some(T0 + 130)), (0x46, Some(T0 + 120))]);
        assert_eq!(log.recent[1].data, json!({"temp_c": 34.7}));
    }

    #[test]
    fn events_before_any_clock_sync_are_undated() {
        let log = EventLog::build(&[row(5, 0x46, json!({}))], RECENT);
        assert_eq!(log.recent[0].unix, None);
        assert_eq!(log.kinds[0].latest_unix, None);
    }

    #[test]
    fn as_json() {
        let v = serde_json::to_value(EventLog::build(&rows(), 1)).unwrap();
        assert_eq!(v["total"], 4);
        assert_eq!(v["recent"][0]["tag"], 0x60);
        assert!(v["recent"][0]["name"].is_string());
        assert_eq!(v["recent"][0]["data"], json!({"ibi": [800]}));
        assert!(v["kinds"][0]["latest_unix"].is_i64());
    }
}
