//! A scripted ring behind a scripted shell, for tests (here, in the
//! integration tests, and eventually in the Android shell's own tests).
//!
//! [`Script`] answers each write with canned notification frames, keyed by the
//! write's full hex: the same shape as upstream's `MockTransport`, so captured
//! exchanges from `oura-link`'s tests can be pasted in. [`FakeShell::attach`]
//! runs one on a [`Relay`] the way the Android shell would: hello, connect on
//! request, a write result for every write.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::relay::{FromShell, LinkState, Relay, ToShell};

/// The notification frames a write provokes.
type Frames = Vec<Vec<u8>>;

/// Canned answers, and a record of what was written.
#[derive(Clone, Default)]
pub struct Script {
    answers: Arc<Mutex<HashMap<String, Frames>>>,
    /// Answers for any write starting with a prefix, for writes that carry
    /// something random (a fresh key). An exact answer wins over these.
    prefixed: Arc<Mutex<Vec<(String, Frames)>>>,
    writes: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl Script {
    pub fn new() -> Script {
        Script::default()
    }

    /// Answer a write of `request_hex` with these frames, in order.
    pub fn on(&self, request_hex: &str, frames: &[&str]) -> &Script {
        let frames = frames
            .iter()
            .map(|f| hex::decode(f).expect("frame hex"))
            .collect();
        self.answers
            .lock()
            .unwrap()
            .insert(request_hex.to_string(), frames);
        self
    }

    /// Answer any write whose hex starts with `prefix_hex`. A later prefix
    /// replaces an earlier identical one; the longest matching prefix wins.
    pub fn on_prefix(&self, prefix_hex: &str, frames: &[&str]) -> &Script {
        let frames = frames
            .iter()
            .map(|f| hex::decode(f).expect("frame hex"))
            .collect();
        let mut prefixed = self.prefixed.lock().unwrap();
        prefixed.retain(|(p, _)| p != prefix_hex);
        prefixed.push((prefix_hex.to_string(), frames));
        self
    }

    /// The frames the ring sends back for a write (none if unscripted, which
    /// the client sees as the ring staying quiet).
    pub fn answer(&self, data: &[u8]) -> Vec<Vec<u8>> {
        self.writes.lock().unwrap().push(data.to_vec());
        let hex = hex::encode(data);
        if let Some(frames) = self.answers.lock().unwrap().get(&hex) {
            return frames.clone();
        }
        self.prefixed
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, _)| hex.starts_with(p.as_str()))
            .max_by_key(|(p, _)| p.len())
            .map(|(_, f)| f.clone())
            .unwrap_or_default()
    }

    /// Every write so far, as hex.
    pub fn writes(&self) -> Vec<String> {
        self.writes
            .lock()
            .unwrap()
            .iter()
            .map(hex::encode)
            .collect()
    }

    /// The shell's side of one engine message: what it sends back.
    pub fn respond(&self, msg: ToShell) -> Vec<FromShell> {
        match msg {
            ToShell::Connect { .. } => vec![FromShell::Link(LinkState::Connected)],
            ToShell::Disconnect => vec![FromShell::Link(LinkState::Disconnected)],
            ToShell::Write { id, data } => {
                // As on Android: the write's result comes back before the
                // notifications it provokes.
                let mut out = vec![FromShell::WriteResult { id, status: 0 }];
                out.extend(self.answer(&data).into_iter().map(FromShell::Notify));
                out
            }
        }
    }
}

/// An in-process shell running a [`Script`].
pub struct FakeShell;

impl FakeShell {
    /// Attach a shell that plays `script` until a newer shell replaces it or
    /// the task is aborted.
    pub fn attach(relay: &Relay, script: Script) -> tokio::task::JoinHandle<()> {
        let mut session = relay.attach();
        session
            .deliver(FromShell::Hello {
                version: crate::relay::wire::VERSION,
            })
            .unwrap();
        tokio::spawn(async move {
            while let Some(msg) = session.next().await {
                for reply in script.respond(msg) {
                    if session.deliver(reply).is_err() {
                        return;
                    }
                }
            }
        })
    }
}

/// The key the scripted rings accept (from oura-link's auth test).
pub const KEY_HEX: &str = "4431967d8bacc2659743142b68391d9a";

pub fn key() -> [u8; 16] {
    hex::decode(KEY_HEX).unwrap().try_into().unwrap()
}

/// A Gen 3 ring with two events of history, as captured in oura-link's drain
/// tests, behind the auth exchange from its auth test. Serial `RNGTEST1`,
/// firmware 3.4.3, battery 72%. Draining it ends at cursor 3; asked again
/// from there it has nothing new.
pub fn gen3_ring() -> Script {
    let s = Script::new();
    s.on("2f012b", &["2f102c0e2d6a0a08c99b4365f458e6e97382"])
        .on("2f112da38a8772d3acb6db5c2b516dd56987c8", &["2f022e00"])
        // product::SERIAL -> "RNGTEST1"
        .on("1803080010", &["190900524e475445535431"])
        .on("0803000000", &["091202000003040301000105000cffeeddccbbaa"])
        // battery: 72%
        .on("0c00", &["0d03480000"])
        .on("280100", &["290100"])
        .on(
            "2f0c410000000000000000000010",
            &["2f09430600aa430364bbcc2f0a42010000000000000000"],
        )
        .on(
            "2f0c4100c8000000000000000010",
            &["2f0a430700aa4304c801bbcc2f0a42010000000000000000"],
        )
        .on(
            "2f0c41002c010000000000000010",
            &["2f0a42000000000000000000"],
        );
    s
}

/// The same ring after a factory reset: it takes a new key (`set_auth_key`,
/// `24 10 <key>`, status 0) and then accepts authentication with any key.
pub fn reset_ring() -> Script {
    let s = gen3_ring();
    s.on_prefix("2410", &["250100"])
        .on_prefix("2f112d", &["2f022e00"]);
    s
}

#[cfg(test)]
mod tests {
    use oura_protocol::protocol::{self, Packet};

    #[test]
    fn exact_answers_win_and_the_longest_prefix_next() {
        let s = super::Script::new();
        s.on("0102", &["aa"])
            .on_prefix("01", &["bb"])
            .on_prefix("0103", &["cc"]);
        assert_eq!(s.answer(&[1, 2]), vec![vec![0xaa]]);
        assert_eq!(s.answer(&[1, 3, 9]), vec![vec![0xcc]]);
        assert_eq!(s.answer(&[1, 9]), vec![vec![0xbb]]);
        assert!(s.answer(&[2]).is_empty());
    }

    /// The script's hand-written frames are what oura-protocol would encode.
    #[test]
    fn scripted_frames_match_the_protocol() {
        let serial = Packet::new(0x19, [&[0u8][..], b"RNGTEST1"].concat()).encode();
        assert_eq!(hex::encode(protocol::product::SERIAL), "1803080010");
        assert_eq!(hex::encode(serial), "190900524e475445535431");
        assert_eq!(hex::encode(protocol::req_battery()), "0c00");
    }
}
