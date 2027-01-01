//! The engine's version and the upstream commit it was built from, stamped at
//! build time by `scripts/version.mjs --cargo-env` (the one place the scheme
//! lives; see its header). An unstamped build (`cargo build`/`cargo test`
//! straight) reports `v0.0.0` and `unknown`: visibly not a release. Never
//! assert the stamped string in a test; it changes with every commit.

/// `vYEAR.MONTH.<commit count>`.
pub const VERSION: &str = match option_env!("OPENRING_VERSION") {
    Some(v) => v,
    None => "v0.0.0",
};

/// The open_oura commit this build's crates come from (short hash).
pub const UPSTREAM_REV: &str = match option_env!("OPENRING_UPSTREAM_REV") {
    Some(v) => v,
    None => "unknown",
};

/// Bumped whenever the API gains something a client may send or rely on.
/// 2: nights (`/api/nights`), live heart rate (`/api/live/hr`), the web client.
/// 3: the event log (`/api/events`).
/// 4: exports of the database (`/api/data/export`).
/// 5: activity (`/api/activity`), the ring's measurements (`/api/ring/features`),
///    factory reset and re-decoding on request.
/// 6: Health Connect beyond steps (`/_engine/health`): workouts labelling and
///    adding to activity's, measured weight and distance, the phone's
///    calories; weights over time (`/api/body`).
/// 7: estimated sleep stages (`stages.source` `estimated`, `available.estimating`),
///    stage times in night summaries, stage details (`waso_s`, `rem_latency_s`,
///    `longest_deep_s`).
/// 8: sleep and readiness scores (`sleep_score`, `readiness_score` in
///    summaries; `scores` with their contributors in a night).
/// 9: VO2 max (`/api/vo2max`), and Health Connect's VO2 max readings
///    (`vo2max` in `/_engine/health`).
/// 10: blood oxygen per night (`spo2` in a night, `breathing_dips_per_hour` in
///    summaries), from the ring's ratios when it sent no percentages.
/// 11: daytime stress and recovery, resilience (`/api/stress`).
/// 12: daytime naps apart from the nights (`naps` and `days` in `/api/nights`,
///    `kind` in summaries; `/api/nights/{id}` serves a nap too).
/// 13: an export brought back (`POST /api/data/import`).
/// 14: the first screen's factory reset (`POST /_engine/factory-reset`).
/// 15: Oura's account export beside the ring's records (`/api/data/oura`):
///    `source` in summaries (`ring`, `oura`), `oura` in a night (Oura's own
///    numbers for it), `stages.source` and `available.stages` `oura`.
pub const API_LEVEL: u32 = 15;
