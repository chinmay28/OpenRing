//! The relay's wire format: what the Android shell and the engine say to each
//! other about the ring, one message per WebSocket binary frame.
//!
//! The shell owns the GATT connection (Android's BLE stack only speaks Java);
//! the engine owns the protocol. So the shell relays raw notification bytes
//! up and performs raw writes it is told to, and knows nothing of what they
//! mean. Mirrored by the Kotlin side's `RelayWire`; change both together and
//! bump [`VERSION`].
//!
//! Every message is a one-byte type followed by its body. Integers are
//! big-endian.
//!
//! | type | direction | body | meaning |
//! |------|-----------|------|---------|
//! | 0x01 | shell → engine | `u8 version` | hello, first message on a connection |
//! | 0x02 | shell → engine | bytes | one GATT notification, exactly as received |
//! | 0x03 | shell → engine | `u32 id`, `u8 status` | a write finished; GATT status, 0 = success |
//! | 0x04 | shell → engine | `u8 state` | the ring link went up (1) or down (0) |
//! | 0x81 | engine → shell | `u32 id`, bytes | write these bytes, with response |
//! | 0x82 | engine → shell | UTF-8 address | connect to the ring at this address |
//! | 0x83 | engine → shell | — | disconnect from the ring |

use thiserror::Error;

/// The relay protocol version, sent by the shell in its hello.
pub const VERSION: u8 = 1;

/// A message from the shell to the engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromShell {
    Hello { version: u8 },
    Notify(Vec<u8>),
    WriteResult { id: u32, status: u8 },
    Link(LinkState),
}

/// A message from the engine to the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToShell {
    Write { id: u32, data: Vec<u8> },
    Connect { address: String },
    Disconnect,
}

/// Whether the shell has a GATT connection to the ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    Disconnected,
    Connected,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum WireError {
    #[error("empty relay message")]
    Empty,
    #[error("unknown relay message type 0x{0:02x}")]
    UnknownType(u8),
    #[error("relay message type 0x{kind:02x} is {len} bytes, want {want}")]
    BadLength {
        kind: u8,
        len: usize,
        want: &'static str,
    },
    #[error("unknown link state {0}")]
    BadLinkState(u8),
    #[error("connect address is not UTF-8")]
    BadAddress,
}

impl FromShell {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            FromShell::Hello { version } => vec![0x01, *version],
            FromShell::Notify(data) => tagged(0x02, data),
            FromShell::WriteResult { id, status } => {
                let mut out = vec![0x03];
                out.extend_from_slice(&id.to_be_bytes());
                out.push(*status);
                out
            }
            FromShell::Link(state) => vec![
                0x04,
                match state {
                    LinkState::Disconnected => 0,
                    LinkState::Connected => 1,
                },
            ],
        }
    }

    pub fn decode(msg: &[u8]) -> Result<FromShell, WireError> {
        let (&kind, body) = msg.split_first().ok_or(WireError::Empty)?;
        match kind {
            0x01 => match body {
                [version] => Ok(FromShell::Hello { version: *version }),
                _ => Err(bad_len(kind, body, "1")),
            },
            0x02 => Ok(FromShell::Notify(body.to_vec())),
            0x03 => match body {
                [a, b, c, d, status] => Ok(FromShell::WriteResult {
                    id: u32::from_be_bytes([*a, *b, *c, *d]),
                    status: *status,
                }),
                _ => Err(bad_len(kind, body, "5")),
            },
            0x04 => match body {
                [0] => Ok(FromShell::Link(LinkState::Disconnected)),
                [1] => Ok(FromShell::Link(LinkState::Connected)),
                [other] => Err(WireError::BadLinkState(*other)),
                _ => Err(bad_len(kind, body, "1")),
            },
            other => Err(WireError::UnknownType(other)),
        }
    }
}

impl ToShell {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            ToShell::Write { id, data } => {
                let mut out = Vec::with_capacity(5 + data.len());
                out.push(0x81);
                out.extend_from_slice(&id.to_be_bytes());
                out.extend_from_slice(data);
                out
            }
            ToShell::Connect { address } => tagged(0x82, address.as_bytes()),
            ToShell::Disconnect => vec![0x83],
        }
    }

    pub fn decode(msg: &[u8]) -> Result<ToShell, WireError> {
        let (&kind, body) = msg.split_first().ok_or(WireError::Empty)?;
        match kind {
            0x81 if body.len() >= 4 => Ok(ToShell::Write {
                id: u32::from_be_bytes([body[0], body[1], body[2], body[3]]),
                data: body[4..].to_vec(),
            }),
            0x81 => Err(bad_len(kind, body, "at least 4")),
            0x82 => String::from_utf8(body.to_vec())
                .map(|address| ToShell::Connect { address })
                .map_err(|_| WireError::BadAddress),
            0x83 if body.is_empty() => Ok(ToShell::Disconnect),
            0x83 => Err(bad_len(kind, body, "0")),
            other => Err(WireError::UnknownType(other)),
        }
    }
}

fn tagged(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + body.len());
    out.push(kind);
    out.extend_from_slice(body);
    out
}

fn bad_len(kind: u8, body: &[u8], want: &'static str) -> WireError {
    WireError::BadLength {
        kind,
        len: body.len(),
        want,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_messages_round_trip_with_pinned_bytes() {
        let cases = [
            (FromShell::Hello { version: 1 }, "0101"),
            (
                FromShell::Notify(vec![0x2f, 0x02, 0x2e, 0x00]),
                "022f022e00",
            ),
            (FromShell::Notify(vec![]), "02"),
            (
                FromShell::WriteResult {
                    id: 0x0102_0304,
                    status: 0,
                },
                "030102030400",
            ),
            (
                FromShell::WriteResult {
                    id: 7,
                    status: 0x85,
                },
                "030000000785",
            ),
            (FromShell::Link(LinkState::Connected), "0401"),
            (FromShell::Link(LinkState::Disconnected), "0400"),
        ];
        for (msg, bytes) in cases {
            assert_eq!(hex::encode(msg.encode()), bytes, "{msg:?}");
            assert_eq!(FromShell::decode(&hex::decode(bytes).unwrap()), Ok(msg));
        }
    }

    #[test]
    fn engine_messages_round_trip_with_pinned_bytes() {
        let cases = [
            (
                ToShell::Write {
                    id: 1,
                    data: vec![0x08, 0x03, 0x00],
                },
                "8100000001080300",
            ),
            (
                ToShell::Connect {
                    address: "A0:B1".into(),
                },
                "8241303a4231",
            ),
            (ToShell::Disconnect, "83"),
        ];
        for (msg, bytes) in cases {
            assert_eq!(hex::encode(msg.encode()), bytes, "{msg:?}");
            assert_eq!(ToShell::decode(&hex::decode(bytes).unwrap()), Ok(msg));
        }
    }

    #[test]
    fn malformed_messages_are_refused() {
        assert_eq!(FromShell::decode(&[]), Err(WireError::Empty));
        assert_eq!(
            FromShell::decode(&[0x7f]),
            Err(WireError::UnknownType(0x7f))
        );
        // A direction mix-up is an unknown type, not a misread.
        assert_eq!(
            FromShell::decode(&[0x83]),
            Err(WireError::UnknownType(0x83))
        );
        assert_eq!(
            ToShell::decode(&[0x02, 1]),
            Err(WireError::UnknownType(0x02))
        );
        assert!(matches!(
            FromShell::decode(&[0x01]),
            Err(WireError::BadLength { .. })
        ));
        assert!(matches!(
            FromShell::decode(&[0x03, 0, 0, 1]),
            Err(WireError::BadLength { .. })
        ));
        assert_eq!(
            FromShell::decode(&[0x04, 2]),
            Err(WireError::BadLinkState(2))
        );
        assert!(matches!(
            ToShell::decode(&[0x81, 0, 0]),
            Err(WireError::BadLength { .. })
        ));
        assert!(matches!(
            ToShell::decode(&[0x83, 0]),
            Err(WireError::BadLength { .. })
        ));
        assert_eq!(ToShell::decode(&[0x82, 0xff]), Err(WireError::BadAddress));
    }
}
