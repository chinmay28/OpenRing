//! The envelope around every packet, and cutting a notification stream into
//! frames.
//!
//! ```text
//! WHOOP 4    AA | len u16 | crc8(len)                   | inner | crc32(inner)
//! WHOOP 5    AA | 01 | len u16 | 00 01 | crc16(first 6) | inner | crc32(inner)
//! ```
//!
//! `len` counts the inner packet and the four bytes of CRC-32 after it,
//! little-endian like every number here. A WHOOP 5's inner packet is
//! zero-padded to a multiple of four bytes before it is counted and checked.

use crate::crc::{crc16_modbus, crc32, crc8};
use crate::Family;

/// Every frame's first byte.
const START: u8 = 0xAA;
/// A WHOOP 5 header's format byte, and the two after its length.
const W5_FORMAT: u8 = 0x01;
const W5_REQUEST: [u8; 2] = [0x00, 0x01];
/// The CRC-32 after the inner packet.
const TRAILER: usize = 4;

/// Why bytes are not a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    /// The first byte is not `AA`.
    NoStart,
    /// Shorter than any frame of this family.
    TooShort,
    /// The header's length and the bytes given disagree: cut short, or with
    /// something after it.
    Length { declared: usize, got: usize },
    /// The header's own checksum is wrong.
    HeaderChecksum,
    /// The inner packet's CRC-32 is wrong.
    PayloadChecksum,
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FrameError::NoStart => write!(f, "a frame starts with AA"),
            FrameError::TooShort => write!(f, "too short to be a frame"),
            FrameError::Length { declared, got } => {
                write!(f, "the frame says {declared} bytes and has {got}")
            }
            FrameError::HeaderChecksum => write!(f, "the frame's header checksum is wrong"),
            FrameError::PayloadChecksum => write!(f, "the frame's payload checksum is wrong"),
        }
    }
}

impl std::error::Error for FrameError {}

/// Wrap an inner packet in the family's envelope.
///
/// A WHOOP 5's inner packet is padded here. A WHOOP 4's is sent as it is: the
/// public decoders disagree on whether its firmware wants padding too, so
/// [`command`](crate::command) only builds packets that are already a multiple
/// of four bytes, where the question does not arise.
///
/// # Panics
///
/// If the inner packet is too long for the 16-bit length (over 65 531 bytes);
/// a real one is a few dozen.
pub fn encode(family: Family, inner: &[u8]) -> Vec<u8> {
    let mut inner = inner.to_vec();
    if family == Family::Whoop5 {
        inner.resize(inner.len().next_multiple_of(4), 0);
    }
    let declared = u16::try_from(inner.len() + TRAILER)
        .expect("an inner packet fits a 16-bit length")
        .to_le_bytes();

    let mut frame = Vec::with_capacity(family.header_len() + inner.len() + TRAILER);
    frame.push(START);
    match family {
        Family::Whoop4 => {
            frame.extend_from_slice(&declared);
            frame.push(crc8(&declared));
        }
        Family::Whoop5 => {
            frame.push(W5_FORMAT);
            frame.extend_from_slice(&declared);
            frame.extend_from_slice(&W5_REQUEST);
            let check = crc16_modbus(&frame).to_le_bytes();
            frame.extend_from_slice(&check);
        }
    }
    frame.extend_from_slice(&inner);
    frame.extend_from_slice(&crc32(&inner).to_le_bytes());
    frame
}

/// A header read: the whole frame's length, and whether its checksum holds.
struct Header {
    total: usize,
    sound: bool,
}

/// Read the header at the start of `bytes`; `None` until all of it is there.
fn header(family: Family, bytes: &[u8]) -> Option<Header> {
    let head = bytes.get(..family.header_len())?;
    let (declared, sound) = match family {
        Family::Whoop4 => (
            u16::from_le_bytes([head[1], head[2]]),
            crc8(&head[1..3]) == head[3],
        ),
        Family::Whoop5 => (
            u16::from_le_bytes([head[2], head[3]]),
            crc16_modbus(&head[..6]) == u16::from_le_bytes([head[6], head[7]]),
        ),
    };
    Some(Header {
        total: family.header_len() + usize::from(declared),
        sound,
    })
}

/// Check one whole frame and give its inner packet.
///
/// A WHOOP 5's inner packet comes with its padding, up to three zero bytes
/// at the end.
pub fn decode(family: Family, frame: &[u8]) -> Result<&[u8], FrameError> {
    if frame.first() != Some(&START) {
        return Err(FrameError::NoStart);
    }
    if frame.len() < family.min_frame_len() {
        return Err(FrameError::TooShort);
    }
    let header = header(family, frame).ok_or(FrameError::TooShort)?;
    if !header.sound {
        return Err(FrameError::HeaderChecksum);
    }
    if header.total < family.min_frame_len() {
        return Err(FrameError::TooShort);
    }
    if header.total != frame.len() {
        return Err(FrameError::Length {
            declared: header.total,
            got: frame.len(),
        });
    }
    let (inner, check) =
        frame[family.header_len()..].split_at(header.total - family.header_len() - TRAILER);
    if crc32(inner).to_le_bytes() != check {
        return Err(FrameError::PayloadChecksum);
    }
    Ok(inner)
}

/// Cuts one characteristic's notifications into frames.
///
/// A frame is longer than a notification, and sensor data is full of `AA`
/// bytes, so a frame can only be found by its header: the length it declares,
/// trusted once the header's own checksum holds. An `AA` that is no frame
/// start fails that check (all but 1 in 256 on a WHOOP 4, 1 in 65 536 on a
/// WHOOP 5) and is skipped, which is also how a stream joined mid-frame finds
/// its feet.
///
/// One per characteristic per connection: two streams in one buffer make
/// frames nobody sent. The frames given are whole and their headers sound;
/// [`decode`] still has the payload's checksum to say.
#[derive(Debug)]
pub struct Reassembler {
    family: Family,
    pending: Vec<u8>,
    skipped: u64,
}

impl Reassembler {
    /// The longest frame believed: about four times the largest a strap sends
    /// (a 2 140-byte optical record). A longer one is a misread length, and
    /// waiting for it would swallow the real frames after it.
    pub const MAX_FRAME_LEN: usize = 8192;

    pub fn new(family: Family) -> Reassembler {
        Reassembler {
            family,
            pending: Vec::new(),
            skipped: 0,
        }
    }

    /// Take one notification; give every frame it completed, in order.
    pub fn push(&mut self, notification: &[u8]) -> Vec<Vec<u8>> {
        self.pending.extend_from_slice(notification);
        let mut frames = Vec::new();
        let mut at = 0;
        loop {
            let Some(start) = self.pending[at..].iter().position(|&b| b == START) else {
                self.skipped += (self.pending.len() - at) as u64;
                at = self.pending.len();
                break;
            };
            self.skipped += start as u64;
            at += start;
            let Some(header) = header(self.family, &self.pending[at..]) else {
                break; // the rest of the header is still to come
            };
            let believable = header.sound
                && (self.family.min_frame_len()..=Self::MAX_FRAME_LEN).contains(&header.total);
            if !believable {
                self.skipped += 1;
                at += 1;
                continue;
            }
            let Some(frame) = self.pending.get(at..at + header.total) else {
                break; // the rest of the frame is still to come
            };
            frames.push(frame.to_vec());
            at += header.total;
        }
        self.pending.drain(..at);
        frames
    }

    /// Bytes held for a frame that has not finished.
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// Bytes passed over because no frame started there. More than a few
    /// after the first notification means a lossy link.
    pub fn skipped(&self) -> u64 {
        self.skipped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    /// The opening commands of a WHOOP 4 session, from an HCI snoop
    /// (OpenStrap's protocol reference): the frame, and its inner packet.
    const WHOOP4_CAPTURED: [(&str, [u8; 4]); 5] = [
        ("aa0800a823002300ada86a2d", [0x23, 0x00, 0x23, 0x00]),
        ("aa0800a823014c00f2b5cdce", [0x23, 0x01, 0x4C, 0x00]),
        ("aa0800a823022200824df537", [0x23, 0x02, 0x22, 0x00]),
        ("aa0800a823034301c54dd63d", [0x23, 0x03, 0x43, 0x01]),
        ("aa0800a823041600c7c25288", [0x23, 0x04, 0x16, 0x00]),
    ];

    /// The hello a WHOOP 5 is sent first (whoop-rs's `WHOOP5_CLIENT_HELLO`).
    const WHOOP5_HELLO: &str = "aa0108000001e67123019101363e5c8d";

    #[test]
    fn a_captured_whoop_4_frame_decodes_and_is_rebuilt_byte_for_byte() {
        for (frame, inner) in WHOOP4_CAPTURED {
            let frame = hex(frame);
            assert_eq!(decode(Family::Whoop4, &frame), Ok(&inner[..]));
            assert_eq!(encode(Family::Whoop4, &inner), frame);
        }
    }

    #[test]
    fn the_whoop_5_hello_decodes_and_is_rebuilt_byte_for_byte() {
        let frame = hex(WHOOP5_HELLO);
        let inner = [0x23, 0x01, 0x91, 0x01];
        assert_eq!(decode(Family::Whoop5, &frame), Ok(&inner[..]));
        assert_eq!(encode(Family::Whoop5, &inner), frame);
    }

    #[test]
    fn a_whoop_5_inner_packet_is_padded_to_four_and_a_whoop_4s_is_not() {
        let inner = [0x23, 0x07, 0x1A, 0x00, 0x01];
        let five = encode(Family::Whoop5, &inner);
        assert_eq!(
            decode(Family::Whoop5, &five).unwrap(),
            [0x23, 0x07, 0x1A, 0x00, 0x01, 0, 0, 0]
        );
        let four = encode(Family::Whoop4, &inner);
        assert_eq!(decode(Family::Whoop4, &four).unwrap(), inner);
    }

    #[test]
    fn one_families_frame_is_not_the_others() {
        assert!(decode(Family::Whoop5, &hex(WHOOP4_CAPTURED[0].0)).is_err());
        assert!(decode(Family::Whoop4, &hex(WHOOP5_HELLO)).is_err());
    }

    #[test]
    fn each_way_a_frame_is_wrong_has_its_name() {
        let good = hex(WHOOP4_CAPTURED[0].0);
        let decode4 = |bytes: &[u8]| decode(Family::Whoop4, bytes).unwrap_err();

        assert_eq!(decode4(&[]), FrameError::NoStart);
        assert_eq!(decode4(&good[1..]), FrameError::NoStart);
        assert_eq!(decode4(&good[..10]), FrameError::TooShort);
        assert_eq!(
            decode4(&good[..11]),
            FrameError::Length {
                declared: 12,
                got: 11
            }
        );
        let mut tail = good.clone();
        tail.push(0);
        assert_eq!(
            decode4(&tail),
            FrameError::Length {
                declared: 12,
                got: 13
            }
        );

        let mut header = good.clone();
        header[3] ^= 1;
        assert_eq!(decode4(&header), FrameError::HeaderChecksum);
        // A wrong length is caught by the header's checksum before it is believed.
        let mut length = good.clone();
        length[1] += 4;
        assert_eq!(decode4(&length), FrameError::HeaderChecksum);

        for flipped in 4..good.len() {
            let mut payload = good.clone();
            payload[flipped] ^= 0x10;
            assert_eq!(decode4(&payload), FrameError::PayloadChecksum);
        }

        let five = hex(WHOOP5_HELLO);
        let mut header = five.clone();
        header[4] ^= 1;
        assert_eq!(
            decode(Family::Whoop5, &header),
            Err(FrameError::HeaderChecksum)
        );
        let mut payload = five;
        payload[9] ^= 1;
        assert_eq!(
            decode(Family::Whoop5, &payload),
            Err(FrameError::PayloadChecksum)
        );
    }

    #[test]
    fn a_header_declaring_less_than_a_frame_is_too_short() {
        // Sound header, length 4: nothing but a CRC-32, and padding to hide it.
        let mut frame = vec![START, 4, 0, crc8(&[4, 0])];
        frame.extend_from_slice(&[0; 7]);
        assert_eq!(decode(Family::Whoop4, &frame), Err(FrameError::TooShort));
    }

    /// A frame whose payload is full of start bytes, as sensor data is.
    fn noisy(family: Family, seed: u8, len: usize) -> Vec<u8> {
        let mut inner = vec![0x2F, seed, 24];
        inner.extend((0..len).map(|i| if i % 3 == 0 { START } else { seed ^ i as u8 }));
        encode(family, &inner)
    }

    #[test]
    fn frames_come_out_whole_however_the_stream_is_cut() {
        for family in Family::ALL {
            let frames: Vec<Vec<u8>> = (0..6)
                .map(|i| noisy(family, i, 40 + 7 * i as usize))
                .collect();
            let stream = frames.concat();
            for cut in [1, 2, 3, 5, 20, 23, 244, stream.len()] {
                let mut reassembler = Reassembler::new(family);
                let got: Vec<Vec<u8>> = stream
                    .chunks(cut)
                    .flat_map(|c| reassembler.push(c))
                    .collect();
                assert_eq!(got, frames, "{family:?} cut every {cut}");
                assert_eq!(reassembler.pending(), 0);
                assert_eq!(reassembler.skipped(), 0);
                for frame in &got {
                    assert!(decode(family, frame).is_ok());
                }
            }
        }
    }

    #[test]
    fn a_stream_joined_mid_frame_finds_the_next_frame() {
        for family in Family::ALL {
            let first = noisy(family, 1, 60);
            let second = noisy(family, 2, 60);
            let third = noisy(family, 3, 60);
            // Every place the stream could have been joined inside the first
            // frame, start bytes in its payload included.
            for joined in 1..first.len() {
                let mut reassembler = Reassembler::new(family);
                let mut got = reassembler.push(&first[joined..]);
                got.extend(reassembler.push(&second));
                got.extend(reassembler.push(&third));
                let whole: Vec<&Vec<u8>> =
                    got.iter().filter(|f| decode(family, f).is_ok()).collect();
                assert!(
                    whole.ends_with(&[&third]),
                    "{family:?} joined at {joined}: the stream never recovered"
                );
                assert!(reassembler.skipped() > 0);
            }
        }
    }

    #[test]
    fn noise_between_frames_is_skipped_and_counted() {
        let frame = hex(WHOOP4_CAPTURED[2].0);
        let mut reassembler = Reassembler::new(Family::Whoop4);
        let mut stream = vec![0x00, 0x11, 0x22];
        stream.extend_from_slice(&frame);
        stream.extend_from_slice(&[0x33, 0x44]);
        stream.extend_from_slice(&frame);
        assert_eq!(reassembler.push(&stream), vec![frame.clone(), frame]);
        assert_eq!(reassembler.skipped(), 5);
        assert_eq!(reassembler.pending(), 0);
    }

    #[test]
    fn an_unbelievable_length_does_not_stall_the_stream() {
        // A sound header declaring 60 000 bytes, then a real frame.
        let declared = 60_000u16.to_le_bytes();
        let mut stream = vec![START, declared[0], declared[1], crc8(&declared)];
        let frame = hex(WHOOP4_CAPTURED[4].0);
        stream.extend_from_slice(&frame);
        let mut reassembler = Reassembler::new(Family::Whoop4);
        assert_eq!(reassembler.push(&stream), vec![frame]);
    }

    #[test]
    fn half_a_header_waits_for_the_rest() {
        let frame = hex(WHOOP5_HELLO);
        let mut reassembler = Reassembler::new(Family::Whoop5);
        assert!(reassembler.push(&frame[..5]).is_empty());
        assert_eq!(reassembler.pending(), 5);
        assert_eq!(reassembler.push(&frame[5..]), vec![frame]);
        assert_eq!(reassembler.skipped(), 0);
    }
}
