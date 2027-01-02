//! What an inner packet is: its first byte.

/// The kind of an inner packet.
///
/// A WHOOP 5 has second numbers for replies and history markers; they decode
/// the same and are folded in here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PacketType {
    /// A command, phone to strap (35).
    Command,
    /// The reply to a command (36, or a WHOOP 5's 38).
    CommandResponse,
    /// Live heart rate (40).
    RealtimeData,
    /// Live raw sensor records (43).
    RealtimeRaw,
    /// A stored record (47): see [`record`](crate::record).
    Historical,
    /// Something happened on the strap (48): wrist on or off, charging, a tap.
    Event,
    /// A history marker (49, or a WHOOP 5's 56): see [`history`](crate::history).
    Metadata,
    /// Firmware log text (50).
    ConsoleLogs,
    /// Anything else, by its number.
    Other(u8),
}

impl PacketType {
    /// The kind of this inner packet; `None` when it is empty.
    pub fn of(inner: &[u8]) -> Option<PacketType> {
        inner.first().map(|&byte| PacketType::from_byte(byte))
    }

    /// The kind a type byte names.
    pub fn from_byte(byte: u8) -> PacketType {
        match byte {
            35 => PacketType::Command,
            36 | 38 => PacketType::CommandResponse,
            40 => PacketType::RealtimeData,
            43 => PacketType::RealtimeRaw,
            47 => PacketType::Historical,
            48 => PacketType::Event,
            49 | 56 => PacketType::Metadata,
            50 => PacketType::ConsoleLogs,
            other => PacketType::Other(other),
        }
    }

    /// Whether this is stored history on its way over. A watchdog on a
    /// history hand-off is fed by these alone: live packets keep coming
    /// whether or not history is moving.
    pub fn is_history_traffic(self) -> bool {
        matches!(
            self,
            PacketType::Historical
                | PacketType::Event
                | PacketType::Metadata
                | PacketType::ConsoleLogs
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_numbers_of_a_whoop_5_fold_in() {
        assert_eq!(PacketType::of(&[36]), PacketType::of(&[38]));
        assert_eq!(PacketType::of(&[49]), PacketType::of(&[56]));
        assert_eq!(PacketType::of(&[0x2F, 0, 24]), Some(PacketType::Historical));
        assert_eq!(PacketType::of(&[0x99]), Some(PacketType::Other(0x99)));
        assert_eq!(PacketType::of(&[]), None);
    }

    #[test]
    fn live_packets_are_not_history_traffic() {
        assert!(PacketType::Historical.is_history_traffic());
        assert!(PacketType::Metadata.is_history_traffic());
        assert!(!PacketType::RealtimeData.is_history_traffic());
        assert!(!PacketType::RealtimeRaw.is_history_traffic());
        assert!(!PacketType::CommandResponse.is_history_traffic());
    }
}
