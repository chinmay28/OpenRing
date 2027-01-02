//! Which strap: the GATT service it advertises decides the whole dialect.

/// A strap generation, as far as the protocol can tell them apart.
///
/// WHOOP 5.0 and MG speak one dialect. A strap's name is the owner's to
/// change, so a family is only ever read from a service UUID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    /// WHOOP 4.0: service `61080001-…`, header checked by CRC-8.
    Whoop4,
    /// WHOOP 5.0 and MG: service `fd4b0001-…`, header checked by CRC-16.
    Whoop5,
}

const W4: u128 = 0x6108_0000_8d6d_82b8_614a_1c8c_b0f8_dcc6;
const W5: u128 = 0xfd4b_0000_cce1_4033_93ce_002d_5875_f58a;

/// A family's UUID with its 16-bit short id in place.
const fn uuid(base: u128, short: u128) -> u128 {
    base | (short << 96)
}

const W4_NOTIFY: [u128; 3] = [uuid(W4, 3), uuid(W4, 4), uuid(W4, 5)];
const W5_NOTIFY: [u128; 4] = [uuid(W5, 3), uuid(W5, 4), uuid(W5, 5), uuid(W5, 7)];

impl Family {
    /// Both families, for a scan filter.
    pub const ALL: [Family; 2] = [Family::Whoop4, Family::Whoop5];

    /// The family that advertises this service, if it is a strap's.
    pub fn from_service(uuid: u128) -> Option<Family> {
        Family::ALL.into_iter().find(|f| f.service() == uuid)
    }

    /// The strap's own GATT service. A scan has to filter by it: a strap's
    /// advertisement is otherwise anonymous.
    pub const fn service(self) -> u128 {
        match self {
            Family::Whoop4 => uuid(W4, 1),
            Family::Whoop5 => uuid(W5, 1),
        }
    }

    /// Where commands are written (with response).
    pub const fn command_characteristic(self) -> u128 {
        match self {
            Family::Whoop4 => uuid(W4, 2),
            Family::Whoop5 => uuid(W5, 2),
        }
    }

    /// The characteristics to subscribe to: command replies, events, data
    /// (and, on a WHOOP 5, a fourth). Each is its own byte stream and needs
    /// its own [`Reassembler`](crate::Reassembler).
    pub const fn notify_characteristics(self) -> &'static [u128] {
        match self {
            Family::Whoop4 => &W4_NOTIFY,
            Family::Whoop5 => &W5_NOTIFY,
        }
    }

    /// Bytes before the inner packet.
    pub(crate) const fn header_len(self) -> usize {
        match self {
            Family::Whoop4 => 4,
            Family::Whoop5 => 8,
        }
    }

    /// The shortest frame a strap sends.
    pub(crate) const fn min_frame_len(self) -> usize {
        match self {
            Family::Whoop4 => 11,
            Family::Whoop5 => 13,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uuids_are_the_straps() {
        assert_eq!(
            Family::Whoop4.service(),
            0x61080001_8d6d_82b8_614a_1c8cb0f8dcc6
        );
        assert_eq!(
            Family::Whoop4.command_characteristic(),
            0x61080002_8d6d_82b8_614a_1c8cb0f8dcc6
        );
        assert_eq!(
            Family::Whoop4.notify_characteristics()[2],
            0x61080005_8d6d_82b8_614a_1c8cb0f8dcc6
        );
        assert_eq!(
            Family::Whoop5.service(),
            0xfd4b0001_cce1_4033_93ce_002d5875f58a
        );
        assert_eq!(
            Family::Whoop5.notify_characteristics()[3],
            0xfd4b0007_cce1_4033_93ce_002d5875f58a
        );
    }

    #[test]
    fn a_family_is_known_by_its_service_only() {
        for family in Family::ALL {
            assert_eq!(Family::from_service(family.service()), Some(family));
            assert_eq!(Family::from_service(family.command_characteristic()), None);
        }
        // The standard heart-rate service says nothing about the family.
        assert_eq!(
            Family::from_service(0x0000180d_0000_1000_8000_00805f9b34fb),
            None
        );
    }
}
