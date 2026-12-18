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
//! - [`data`]: the data directory (database, ring, key)
//! - [`engine`]: all of it composed; [`api`] and [`gate`]: HTTP over it
//! - [`launcher`]: the contract with the process that starts the engine

pub mod api;
pub mod data;
pub mod engine;
pub mod fake;
pub mod gate;
pub mod jobs;
pub mod launcher;
pub mod link;
pub mod pair;
pub mod relay;
pub mod sync;
pub mod version;
