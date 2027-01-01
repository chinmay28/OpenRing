//! Open Ring's engine: the open_oura crates behind a local HTTP API.
//!
//! On Android the shell starts it as a child process and reaches the ring
//! for it through the [`relay`]; on a desktop `openring serve` runs the same
//! engine over btleplug. Upstream's crates are used as they are: this crate
//! only composes them.
//!
//! - [`relay`]: the ring through the Android shell (`oura_link::Transport`)
//! - [`link`]: relay or btleplug, behind one trait
//! - [`pair`]: install a key on a factory-reset ring
//! - [`sync`]: one drain into `oura-store`; [`jobs`]: one at a time, with status
//! - [`data`]: the data directory (database, ring, key; [`seal`]ed on the phone); [`export`]: a copy of the database to take away
//! - [`clock`], [`nights`], [`naps`], [`events`], [`analysis`]: the ring's events as dated nights, naps and a log
//! - [`oura`]: Oura's own numbers, from its account export, joined to the nights
//! - [`live`]: live heart rate, one stream shared by every listener
//! - [`engine`]: all of it composed; [`api`] and [`gate`]: HTTP over it; [`web`]: the client
//! - [`launcher`]: the contract with the process that starts the engine; [`token`]: the desktop server's

pub mod activity;
pub mod analysis;
pub mod api;
pub mod clock;
pub mod data;
pub mod engine;
pub mod events;
pub mod export;
pub mod fake;
pub mod gate;
pub mod health;
pub mod homeapi;
pub mod import;
pub mod jobs;
pub mod launcher;
pub mod link;
pub mod live;
pub mod localtime;
pub mod naps;
pub mod nights;
pub mod oura;
pub mod pair;
pub mod profile;
pub mod relay;
pub mod ringops;
pub mod scores;
pub mod seal;
pub mod spo2;
pub mod staging;
pub mod steps;
pub mod stress;
pub mod sync;
pub mod token;
pub mod version;
pub mod vo2max;
pub mod web;
