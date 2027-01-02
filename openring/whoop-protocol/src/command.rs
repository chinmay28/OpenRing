//! The commands a sync sends, as whole frames ready to write.
//!
//! This is an allow-list. A strap also has commands that erase its history,
//! reboot it, rewrite its firmware or leave its sensor lit until the battery
//! is flat; none can be built here, and there is no way to send a bare
//! opcode.
//!
//! `seq` is the caller's counter: the strap's reply carries it back.
//!
//! Every packet built here is a multiple of four bytes, so the two families'
//! padding rules (see [`frame::encode`](crate::frame::encode)) never differ
//! in what goes on the air.

use crate::frame::encode;
use crate::history::Ack;
use crate::Family;

const COMMAND: u8 = 35;

const ABORT_HISTORY: u8 = 20;
const SEND_HISTORY: u8 = 22;
const HISTORY_RESULT: u8 = 23;
const BATTERY_LEVEL: u8 = 26;
const DATA_RANGE: u8 = 34;
const HELLO_WHOOP4: u8 = 35;
const HELLO_WHOOP5: u8 = 145;

/// The body most reads take.
const ZERO: [u8; 1] = [0];
/// Revision 1: the first byte of a WHOOP 5's revisioned bodies, and "success"
/// in a history acknowledgement.
const ONE: [u8; 1] = [1];

fn command(family: Family, seq: u8, opcode: u8, body: &[u8]) -> Vec<u8> {
    let mut inner = vec![COMMAND, seq, opcode];
    inner.extend_from_slice(body);
    debug_assert!(inner.len() % 4 == 0, "commands are built four-aligned");
    encode(family, &inner)
}

/// Ask who the strap is. The first thing to send: a WHOOP 5 answers nothing
/// else before it.
pub fn hello(family: Family, seq: u8) -> Vec<u8> {
    match family {
        Family::Whoop4 => command(family, seq, HELLO_WHOOP4, &ZERO),
        Family::Whoop5 => command(family, seq, HELLO_WHOOP5, &ONE),
    }
}

/// Ask for the battery level.
pub fn battery_level(family: Family, seq: u8) -> Vec<u8> {
    command(family, seq, BATTERY_LEVEL, &ZERO)
}

/// Ask how much history the strap holds.
pub fn data_range(family: Family, seq: u8) -> Vec<u8> {
    command(family, seq, DATA_RANGE, &ZERO)
}

/// Ask for the stored history: see [`history`](crate::history).
pub fn send_history(family: Family, seq: u8) -> Vec<u8> {
    command(family, seq, SEND_HISTORY, &ZERO)
}

/// Stop a hand-off. Erases nothing; the strap may not reply.
pub fn abort_history(family: Family, seq: u8) -> Vec<u8> {
    command(family, seq, ABORT_HISTORY, &ZERO)
}

/// Tell the strap a chunk arrived, which lets it forget the chunk. An
/// [`Ack`] only exists for a chunk that was stored.
pub fn history_ack(family: Family, seq: u8, ack: &Ack) -> Vec<u8> {
    let mut body = ONE.to_vec();
    body.extend_from_slice(&ack.0);
    command(family, seq, HISTORY_RESULT, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::decode;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// The frames an HCI snoop caught being sent to a WHOOP 4.
    #[test]
    fn the_whoop_4_commands_are_the_captured_bytes() {
        assert_eq!(hex(&hello(Family::Whoop4, 0)), "aa0800a823002300ada86a2d");
        assert_eq!(
            hex(&data_range(Family::Whoop4, 2)),
            "aa0800a823022200824df537"
        );
        assert_eq!(
            hex(&send_history(Family::Whoop4, 4)),
            "aa0800a823041600c7c25288"
        );
    }

    #[test]
    fn the_whoop_5_hello_is_the_captured_bytes() {
        assert_eq!(
            hex(&hello(Family::Whoop5, 1)),
            "aa0108000001e67123019101363e5c8d"
        );
    }

    #[test]
    fn an_ack_echoes_the_chunks_eight_bytes_after_a_one() {
        let token = [0x81, 0xB7, 0x01, 0x00, 0x07, 0x00, 0x00, 0x00];
        for family in Family::ALL {
            let frame = history_ack(family, 6, &Ack(token));
            let inner = decode(family, &frame).unwrap();
            assert_eq!(inner[..4], [35, 6, 23, 1]);
            assert_eq!(inner[4..], token);
        }
        // 12 bytes inside: a 20-byte frame on a WHOOP 4.
        assert_eq!(history_ack(Family::Whoop4, 6, &Ack(token)).len(), 20);
    }

    #[test]
    fn every_command_is_a_sound_four_aligned_frame_carrying_its_seq() {
        let ack = Ack([9; 8]);
        for family in Family::ALL {
            for (frame, opcode) in [
                (battery_level(family, 200), 26),
                (data_range(family, 200), 34),
                (send_history(family, 200), 22),
                (abort_history(family, 200), 20),
                (history_ack(family, 200, &ack), 23),
            ] {
                let inner = decode(family, &frame).unwrap();
                assert_eq!(inner[..3], [35, 200, opcode]);
                assert_eq!(inner.len() % 4, 0);
            }
        }
    }
}
