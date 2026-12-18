//! Live heart rate, shared by every page that watches it.
//!
//! The first listener starts one stream from the ring; later ones join it;
//! the stream stops soon after the last one leaves, or at a cap, because a
//! connection left open costs the ring's battery. [`LiveHub`] is only that
//! bookkeeping, with no ring in it: [`stream`] is what talks to the ring.
//!
//! [`stream`] runs upstream's `live_heart_rate` once, for the whole session,
//! and stops it from outside. It must not be run in short pieces: each piece
//! ends by putting the heart-rate sensor back in its automatic mode, and a
//! real sensor needs longer than a short piece to find a pulse again, so the
//! page would wait for beats forever (it did, on a Ring 4). Stopping drops
//! upstream's future, so [`stream`] then sends upstream's restore itself.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use oura_link::client::HeartRateSample;
use oura_link::transport::Transport;
use oura_link::OuraClient;
use oura_protocol::protocol::{
    self, feature, feature_mode, req_set_feature_mode, req_set_feature_subscription,
};
use serde::Serialize;
use tokio::sync::broadcast;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveState {
    /// Nobody is watching.
    Idle,
    /// The ring is busy (a sync); the stream starts when it is done.
    Waiting,
    Connecting,
    Streaming,
    /// The stream stopped: listeners left, the cap, or a sync wanted the ring.
    Ended,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LiveStatus {
    pub state: LiveState,
    pub message: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Beat {
    pub bpm: u16,
    pub ibi_ms: u16,
    /// When the engine received it.
    pub unix_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveEvent {
    Status(LiveStatus),
    Beat(Beat),
}

/// How often a stream looks whether to stop, and how long it may run in all.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// How often to look whether anyone still watches and no sync wants the ring.
    pub check: Duration,
    /// The longest a stream runs.
    pub cap: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            check: Duration::from_millis(500),
            cap: Duration::from_secs(10 * 60),
        }
    }
}

/// What a listener gets: the state now, then every event after it.
pub struct Subscription {
    pub status: LiveStatus,
    pub events: broadcast::Receiver<LiveEvent>,
}

pub struct LiveHub {
    tx: broadcast::Sender<LiveEvent>,
    shared: Arc<Shared>,
}

struct Shared {
    running: AtomicBool,
    status: Mutex<LiveStatus>,
}

impl Default for LiveHub {
    fn default() -> LiveHub {
        LiveHub {
            tx: broadcast::channel(256).0,
            shared: Arc::new(Shared {
                running: AtomicBool::new(false),
                status: Mutex::new(LiveStatus {
                    state: LiveState::Idle,
                    message: None,
                }),
            }),
        }
    }
}

impl LiveHub {
    /// Join the stream. If none is running, `start` is called with the
    /// [`Session`] that runs one; it must drive it to its end (dropping the
    /// session is what lets the next listener start another).
    pub fn join(&self, start: impl FnOnce(Session)) -> Subscription {
        let events = self.tx.subscribe();
        let status = self.status();
        if !self.shared.running.swap(true, Ordering::SeqCst) {
            start(Session {
                tx: self.tx.clone(),
                shared: self.shared.clone(),
            });
        }
        Subscription { status, events }
    }

    pub fn status(&self) -> LiveStatus {
        self.shared.status.lock().unwrap().clone()
    }

    pub fn listeners(&self) -> usize {
        self.tx.receiver_count()
    }
}

/// The running stream's side of the hub.
pub struct Session {
    tx: broadcast::Sender<LiveEvent>,
    shared: Arc<Shared>,
}

impl Session {
    /// Someone is still listening.
    pub fn wanted(&self) -> bool {
        self.tx.receiver_count() > 0
    }

    pub fn status(&self, state: LiveState, message: Option<String>) {
        let s = LiveStatus { state, message };
        *self.shared.status.lock().unwrap() = s.clone();
        let _ = self.tx.send(LiveEvent::Status(s));
    }

    pub fn beat(&self, sample: HeartRateSample) {
        let unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let _ = self.tx.send(LiveEvent::Beat(Beat {
            bpm: sample.bpm,
            ibi_ms: sample.ibi_ms,
            unix_ms,
        }));
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.running.store(false, Ordering::SeqCst);
    }
}

/// Stream from an authenticated client, as one run of upstream's
/// `live_heart_rate`, while `keep_going` and someone listens, up to the cap. Reports `Streaming`, then `Ended` or
/// `Failed`; the caller closes the connection.
pub async fn stream<T: Transport>(
    client: &OuraClient<T>,
    session: &Session,
    limits: Limits,
    keep_going: impl Fn() -> bool,
) {
    session.status(LiveState::Streaming, None);
    let run = client.live_heart_rate(limits.cap, false, |s| session.beat(s));
    let stop = async {
        while session.wanted() && keep_going() {
            tokio::time::sleep(limits.check).await;
        }
    };
    let why = tokio::select! {
        r = run => match r {
            Ok(()) => "the stream reached its time limit",
            Err(e) => return session.status(LiveState::Failed, Some(e.to_string())),
        },
        () = stop => {
            restore(client.transport()).await;
            if session.wanted() { "a sync needs the ring" } else { "nobody is watching" }
        }
    };
    session.status(LiveState::Ended, Some(why.into()));
}

/// What upstream's `live_heart_rate` sends on its way out, for a stream
/// stopped from outside: the sensor back to automatic, no live subscription.
async fn restore<T: Transport>(t: &T) {
    let _ = t
        .write(&req_set_feature_mode(
            feature::DAYTIME_HR,
            feature_mode::AUTOMATIC,
        ))
        .await;
    let _ = t
        .write(&req_set_feature_subscription(
            feature::DAYTIME_HR,
            protocol::subscription_mode::OFF,
        ))
        .await;
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::fake::{FakeShell, Script};
    use crate::relay::Relay;

    /// The live exchange from oura-link's `live_heart_rate_runs_the_ring4_burst`:
    /// after each burst one valid 733 ms beat (81 bpm) and one the ring flags
    /// invalid.
    pub(crate) fn live_ring(s: &Script) {
        s.on("2f03220203", &["2f03230200"]).on(
            "2f03260202",
            &[
                "2f03270200",
                "2f0f280201020000dd1200000000420c7f",
                "2f0f280201020000b62300000000420c7f",
            ],
        );
    }

    #[test]
    fn the_first_listener_starts_one_stream_and_others_join_it() {
        let hub = LiveHub::default();
        let mut started = Vec::new();
        let a = hub.join(|s| started.push(s));
        let b = hub.join(|_| panic!("already running"));
        assert_eq!(started.len(), 1);
        assert_eq!(a.status.state, LiveState::Idle);
        assert_eq!(hub.listeners(), 2);
        let session = started.pop().unwrap();
        assert!(session.wanted());
        drop((a, b));
        assert!(!session.wanted(), "gone when every listener has");
        // A finished session lets the next listener start another.
        drop(session);
        let mut again = 0;
        let _c = hub.join(|_| again += 1);
        assert_eq!(again, 1);
    }

    #[tokio::test]
    async fn streams_without_resetting_the_sensor_and_stops_when_nobody_listens() {
        let relay = Relay::default();
        let script = Script::new();
        live_ring(&script);
        let _shell = FakeShell::attach(&relay, script.clone());
        let t = relay.connect("AA", Duration::from_secs(1)).await.unwrap();
        let client = OuraClient::new(t).with_quiet(Duration::from_millis(20));

        let hub = LiveHub::default();
        let mut session = None;
        let mut sub = hub.join(|s| session = Some(s));
        let session = session.unwrap();
        let limits = Limits {
            check: Duration::from_millis(20),
            cap: Duration::from_secs(5),
        };
        let run = async {
            stream(&client, &session, limits, || true).await;
        };
        let watch = async {
            loop {
                match sub.events.recv().await.unwrap() {
                    LiveEvent::Beat(b) => {
                        assert_eq!((b.bpm, b.ibi_ms), (81, 733));
                        break;
                    }
                    LiveEvent::Status(s) => assert_eq!(s.state, LiveState::Streaming),
                }
            }
            // Keep watching for many checks: the stream must not restart.
            tokio::time::sleep(Duration::from_millis(300)).await;
            drop(sub);
        };
        tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(run, watch) })
            .await
            .expect("stops once the listener leaves");
        assert_eq!(
            hub.status(),
            LiveStatus {
                state: LiveState::Ended,
                message: Some("nobody is watching".into())
            }
        );
        // The sensor goes live once and back to automatic once, at the end: a
        // real one needs time to find a pulse, so it is never reset meanwhile.
        let w = script.writes();
        let count = |x: &str| w.iter().filter(|y| *y == x).count();
        assert_eq!(count("2f03220203"), 1, "{w:?}");
        assert_eq!(count("2f03220201"), 1, "{w:?}");
        assert_eq!(w.last().map(String::as_str), Some("2f03260200"));
    }

    #[tokio::test]
    async fn a_sync_ends_the_stream() {
        let relay = Relay::default();
        let script = Script::new();
        live_ring(&script);
        let _shell = FakeShell::attach(&relay, script);
        let t = relay.connect("AA", Duration::from_secs(1)).await.unwrap();
        let client = OuraClient::new(t).with_quiet(Duration::from_millis(20));
        let hub = LiveHub::default();
        let mut session = None;
        let _sub = hub.join(|s| session = Some(s));
        stream(&client, &session.unwrap(), Limits::default(), || false).await;
        assert_eq!(
            hub.status(),
            LiveStatus {
                state: LiveState::Ended,
                message: Some("a sync needs the ring".into())
            }
        );
    }
}
