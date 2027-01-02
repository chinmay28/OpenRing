//! The stored-history hand-off, and the one rule that keeps it safe.
//!
//! Asked for its history ([`command::send_history`](crate::command::send_history)),
//! a strap sends records in chunks. Each chunk closes with an *end* marker
//! carrying eight bytes the strap wants echoed back; the whole attempt closes
//! with a *complete* marker.
//!
//! **Echoing those bytes lets the strap forget the chunk.** So the echo may
//! only be sent once the chunk is stored, and that is the shape of this
//! module: a [`Chunk`] gives up its [`Ack`] only through [`Chunk::stored`],
//! and only an `Ack` makes the command
//! ([`command::history_ack`](crate::command::history_ack)). A chunk that could
//! not be stored is dropped, the strap is told nothing, and it sends the chunk
//! again.
//!
//! This is not exactly-once: a strap resends what was never acknowledged, so
//! the same record can arrive twice and the store has to take that.

use crate::PacketType;

/// A history marker: a metadata packet's meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marker {
    /// Records follow.
    Start,
    /// A chunk is closed and waits to be acknowledged.
    End(End),
    /// The attempt is over. Records may remain on the strap all the same:
    /// ask again rather than take this as "everything".
    Complete,
}

/// What an end marker carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct End {
    /// The strap's clock when it closed the chunk.
    pub unix_seconds: u32,
    /// The strap's read position, for a progress line. Never a substitute for
    /// the token it is the first half of.
    pub cursor: Option<u32>,
    token: Option<[u8; 8]>,
}

/// Where a marker keeps its kind, its time and the bytes to echo.
const KIND: usize = 2;
const TIME: usize = 3;
const TOKEN: usize = 13;

impl Marker {
    /// Read a metadata packet; `None` for any other packet or an unknown kind.
    pub fn parse(inner: &[u8]) -> Option<Marker> {
        if PacketType::of(inner) != Some(PacketType::Metadata) {
            return None;
        }
        match *inner.get(KIND)? {
            1 => Some(Marker::Start),
            2 => {
                let time = inner.get(TIME..TIME + 4)?;
                let token: Option<[u8; 8]> = inner
                    .get(TOKEN..TOKEN + 8)
                    .map(|bytes| bytes.try_into().expect("eight bytes"));
                Some(Marker::End(End {
                    unix_seconds: u32::from_le_bytes(time.try_into().expect("four bytes")),
                    cursor: token.map(|t| u32::from_le_bytes([t[0], t[1], t[2], t[3]])),
                    token,
                }))
            }
            3 => Some(Marker::Complete),
            _ => None,
        }
    }
}

/// Leave to tell the strap a chunk arrived. Only [`Chunk::stored`] makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ack(pub(crate) [u8; 8]);

/// One closed chunk of history, not yet acknowledged.
///
/// Store [`packets`](Chunk::packets), then call [`stored`](Chunk::stored) and
/// send what it gives. If storing failed, drop the chunk.
#[derive(Debug)]
pub struct Chunk {
    /// The chunk's inner packets as they arrived: stored records
    /// ([`record::decode`](crate::record::decode) reads them) and the events
    /// among them. Kept whole, so a layout nobody reads yet is not lost.
    pub packets: Vec<Vec<u8>>,
    /// The strap's clock when it closed the chunk.
    pub unix_seconds: u32,
    /// The strap's read position, for a progress line.
    pub cursor: Option<u32>,
    token: Option<[u8; 8]>,
}

impl Chunk {
    /// Say the chunk is stored; take the leave to acknowledge it.
    ///
    /// `None` when the end marker came without its eight bytes: there is
    /// nothing to echo, the strap will send the chunk again, and what was
    /// stored is then stored twice over.
    pub fn stored(self) -> Option<Ack> {
        self.token.map(Ack)
    }
}

/// What to do after a packet.
#[derive(Debug)]
pub enum Step {
    /// Keep reading.
    Nothing,
    /// A chunk closed: store it, then acknowledge it.
    Chunk(Chunk),
    /// The attempt is over. Packets after the last end marker were never
    /// closed, so they are not given: the strap still has them.
    Complete,
}

/// Gathers a hand-off's packets into chunks.
///
/// Feed it every inner packet of the connection, in arrival order; it keeps
/// the stored records and events and passes over the rest.
#[derive(Debug, Default)]
pub struct Drain {
    open: Vec<Vec<u8>>,
    complete: bool,
}

impl Drain {
    pub fn new() -> Drain {
        Drain::default()
    }

    /// Take one inner packet.
    pub fn feed(&mut self, inner: &[u8]) -> Step {
        if self.complete {
            return Step::Nothing;
        }
        match PacketType::of(inner) {
            Some(PacketType::Historical | PacketType::Event) => {
                self.open.push(inner.to_vec());
                Step::Nothing
            }
            Some(PacketType::Metadata) => match Marker::parse(inner) {
                // A fast hand-off sends one start and then end after end, so
                // a start opens nothing that was not already open.
                Some(Marker::Start) | None => Step::Nothing,
                Some(Marker::End(end)) => Step::Chunk(Chunk {
                    packets: std::mem::take(&mut self.open),
                    unix_seconds: end.unix_seconds,
                    cursor: end.cursor,
                    token: end.token,
                }),
                Some(Marker::Complete) => {
                    self.complete = true;
                    self.open.clear();
                    Step::Complete
                }
            },
            _ => Step::Nothing,
        }
    }

    /// Whether the strap has closed the attempt.
    pub fn is_complete(&self) -> bool {
        self.complete
    }

    /// Packets waiting for their end marker.
    pub fn open(&self) -> usize {
        self.open.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: [u8; 8] = [0x81, 0xB7, 0x01, 0x00, 0x07, 0x00, 0x00, 0x00];

    fn start() -> Vec<u8> {
        vec![49, 0, 1, 0, 0, 0, 0]
    }

    /// An end marker as a strap sends it: time at 3, the token at 13.
    fn end(kind: u8, unix: u32, token: &[u8]) -> Vec<u8> {
        let mut inner = vec![kind, 9, 2];
        inner.extend_from_slice(&unix.to_le_bytes());
        inner.extend_from_slice(&[0xEE; 6]);
        inner.extend_from_slice(token);
        inner
    }

    fn complete() -> Vec<u8> {
        vec![49, 0, 3]
    }

    fn record(n: u8) -> Vec<u8> {
        vec![47, 24, 5, n, 0, 0, 0]
    }

    #[test]
    fn an_end_marker_gives_its_time_cursor_and_token() {
        for kind in [49, 56] {
            let Some(Marker::End(end)) = Marker::parse(&end(kind, 1_760_230_740, &TOKEN)) else {
                panic!("an end marker");
            };
            assert_eq!(end.unix_seconds, 1_760_230_740);
            assert_eq!(end.cursor, Some(112_513));
            assert_eq!(end.token, Some(TOKEN));
        }
    }

    #[test]
    fn the_other_markers_and_other_packets() {
        assert_eq!(Marker::parse(&start()), Some(Marker::Start));
        assert_eq!(Marker::parse(&complete()), Some(Marker::Complete));
        assert_eq!(Marker::parse(&[49, 0, 9]), None);
        assert_eq!(Marker::parse(&[49, 0]), None);
        assert_eq!(Marker::parse(&record(1)), None);
        assert_eq!(Marker::parse(&[]), None);
    }

    #[test]
    fn an_end_marker_cut_short_has_no_token() {
        let Some(Marker::End(end)) = Marker::parse(&end(49, 7, &TOKEN[..7])) else {
            panic!("an end marker");
        };
        assert_eq!((end.cursor, end.token), (None, None));
        // Without even its time it is no marker at all.
        assert_eq!(Marker::parse(&[49, 0, 2, 1, 2, 3]), None);
    }

    #[test]
    fn a_chunk_is_its_packets_in_order_then_its_ack() {
        let mut drain = Drain::new();
        assert!(matches!(drain.feed(&start()), Step::Nothing));
        for n in 0..3 {
            assert!(matches!(drain.feed(&record(n)), Step::Nothing));
        }
        assert!(matches!(drain.feed(&[48, 0, 9, 0]), Step::Nothing)); // wrist on
        assert!(matches!(drain.feed(&[40, 0, 60]), Step::Nothing)); // live HR: not history
        assert_eq!(drain.open(), 4);

        let Step::Chunk(chunk) = drain.feed(&end(49, 1_700_000_000, &TOKEN)) else {
            panic!("a chunk");
        };
        assert_eq!(
            chunk.packets,
            vec![record(0), record(1), record(2), vec![48, 0, 9, 0]]
        );
        assert_eq!(chunk.unix_seconds, 1_700_000_000);
        assert_eq!(chunk.cursor, Some(112_513));
        assert_eq!(drain.open(), 0);
        assert_eq!(chunk.stored(), Some(Ack(TOKEN)));
    }

    #[test]
    fn chunks_follow_one_another_without_a_second_start() {
        let mut drain = Drain::new();
        drain.feed(&start());
        drain.feed(&record(1));
        let Step::Chunk(first) = drain.feed(&end(49, 1, &TOKEN)) else {
            panic!("a chunk");
        };
        drain.feed(&record(2));
        drain.feed(&record(3));
        let Step::Chunk(second) = drain.feed(&end(49, 2, &TOKEN)) else {
            panic!("a chunk");
        };
        assert_eq!(first.packets, vec![record(1)]);
        assert_eq!(second.packets, vec![record(2), record(3)]);
    }

    #[test]
    fn an_empty_chunk_is_still_acknowledged() {
        let mut drain = Drain::new();
        let Step::Chunk(chunk) = drain.feed(&end(49, 1, &TOKEN)) else {
            panic!("a chunk");
        };
        assert!(chunk.packets.is_empty());
        assert!(chunk.stored().is_some());
    }

    #[test]
    fn a_chunk_without_a_token_cannot_be_acknowledged() {
        let mut drain = Drain::new();
        drain.feed(&record(1));
        let Step::Chunk(chunk) = drain.feed(&end(49, 1, &[])) else {
            panic!("a chunk");
        };
        assert_eq!(chunk.packets.len(), 1);
        assert_eq!(chunk.stored(), None);
    }

    #[test]
    fn complete_drops_what_no_end_marker_closed() {
        let mut drain = Drain::new();
        drain.feed(&record(1));
        assert!(matches!(drain.feed(&complete()), Step::Complete));
        assert!(drain.is_complete());
        assert_eq!(drain.open(), 0);
        // Nothing after it is gathered: the next attempt is a new drain.
        assert!(matches!(drain.feed(&record(2)), Step::Nothing));
        assert!(matches!(drain.feed(&end(49, 1, &TOKEN)), Step::Nothing));
        assert_eq!(drain.open(), 0);
    }
}
