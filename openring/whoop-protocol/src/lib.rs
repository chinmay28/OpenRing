//! The WHOOP strap's Bluetooth protocol, as bytes: no I/O, no dependencies.
//!
//! A strap is a sensor pipe. It stores about one record a second and hands
//! them over on request; recovery, strain and sleep are computed elsewhere.
//! This crate turns the strap's notifications into records and builds the few
//! commands a sync needs:
//!
//! - [`Family`]: which strap, from the GATT service it advertises.
//! - [`frame`]: the envelope (`encode`, `decode`) and the [`Reassembler`] that
//!   cuts notifications into frames.
//! - [`PacketType`]: what a frame's inner packet is.
//! - [`command`]: the commands that may be sent. Nothing that erases, reboots
//!   or reconfigures a strap can be built here.
//! - [`history`]: the stored-history hand-off. A chunk's acknowledgement can
//!   only be had by saying the chunk was stored ([`Chunk::stored`]).
//! - [`record`]: a stored record's heart rate, beat intervals and motion.
//!
//! Everything past [`frame::decode`] works on the *inner* packet, whose
//! offsets are the same whatever envelope carried it.
//!
//! What is known and how well is in the crate's `README.md`.

pub mod command;
mod crc;
mod family;
pub mod frame;
pub mod history;
mod packet;
pub mod record;

pub use crc::{crc16_modbus, crc32, crc8};
pub use family::Family;
pub use frame::{FrameError, Reassembler};
pub use history::{Ack, Chunk, Drain, Marker, Step};
pub use packet::PacketType;
pub use record::Sample;
