//! The BLE relay: the ring reached through the Android shell.
//!
//! On a phone the shell holds the GATT connection and the engine speaks the
//! protocol. [`Relay`] is the meeting point. The shell attaches a
//! [`ShellSession`] (one WebSocket, see `api`), delivers what the ring sends,
//! and carries out the writes it is handed. The engine gets a
//! [`RelayTransport`], which is an ordinary `oura_link::Transport`, so
//! `OuraClient` and everything above it runs unchanged on top.
//!
//! Rules this module keeps:
//!
//! - **One shell at a time.** A new attach replaces the old one. The old
//!   session's outbound stream ends (so its socket closes), and any write in
//!   flight fails rather than hanging.
//! - **One write in flight.** Android's GATT allows a single outstanding
//!   operation, so writes are serialized here and each waits for the shell's
//!   result (the ring's write response) before the next is sent.
//! - **A lost link fails fast.** When the shell detaches or reports the ring
//!   disconnected, pending writes error at once. The drain's cursor is saved
//!   per batch, so the next sync resumes.

pub mod wire;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use oura_link::transport::Transport;
use thiserror::Error;
use tokio::sync::{broadcast, mpsc, oneshot, watch};

pub use wire::{FromShell, LinkState, ToShell};

/// How long a write may wait for the shell's result. GATT writes complete in
/// tens of milliseconds; this only catches a shell that stopped answering.
pub const DEFAULT_WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// Notifications buffered per subscriber. A drain batch arrives as a burst;
/// a lagging receiver loses frames, so this is generous.
const NOTIFY_CAPACITY: usize = 4096;

/// What the relay can see of the path to the ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct RelayStatus {
    /// A shell is attached.
    pub shell: bool,
    /// The shell's GATT connection to the ring.
    pub ring: LinkState,
}

/// A shell broke the relay protocol; its session should be closed.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SessionError {
    #[error(transparent)]
    Wire(#[from] wire::WireError),
    #[error("relay protocol version {got}, engine speaks {want}")]
    Version { got: u8, want: u8 },
    #[error("first relay message must be hello")]
    NoHello,
    #[error("session replaced by a newer shell")]
    Replaced,
}

/// The meeting point between the shell and the engine. Cheap to clone.
#[derive(Clone)]
pub struct Relay {
    inner: Arc<Inner>,
}

struct Inner {
    notify: broadcast::Sender<Vec<u8>>,
    status: watch::Sender<RelayStatus>,
    shell: Mutex<Option<Shell>>,
    pending: Mutex<HashMap<u32, oneshot::Sender<u8>>>,
    next_write: AtomicU32,
    next_session: AtomicU64,
    write_lock: tokio::sync::Mutex<()>,
    write_timeout: Duration,
}

struct Shell {
    session: u64,
    tx: mpsc::UnboundedSender<ToShell>,
}

impl Default for Relay {
    fn default() -> Self {
        Self::new(DEFAULT_WRITE_TIMEOUT)
    }
}

impl Relay {
    pub fn new(write_timeout: Duration) -> Relay {
        let (notify, _) = broadcast::channel(NOTIFY_CAPACITY);
        let (status, _) = watch::channel(RelayStatus {
            shell: false,
            ring: LinkState::Disconnected,
        });
        Relay {
            inner: Arc::new(Inner {
                notify,
                status,
                shell: Mutex::new(None),
                pending: Mutex::new(HashMap::new()),
                next_write: AtomicU32::new(1),
                next_session: AtomicU64::new(1),
                write_lock: tokio::sync::Mutex::new(()),
                write_timeout,
            }),
        }
    }

    pub fn status(&self) -> RelayStatus {
        *self.inner.status.borrow()
    }

    /// Watch the status change (a shell attaching, the ring connecting).
    pub fn watch(&self) -> watch::Receiver<RelayStatus> {
        self.inner.status.subscribe()
    }

    /// Attach a shell, replacing any other. The ring counts as disconnected
    /// until the new shell says otherwise.
    pub fn attach(&self) -> ShellSession {
        let session = self.inner.next_session.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::unbounded_channel();
        let previous = self
            .inner
            .shell
            .lock()
            .unwrap()
            .replace(Shell { session, tx });
        if previous.is_some() {
            tracing::info!("relay: a new shell replaced the attached one");
        }
        self.inner.fail_pending();
        self.inner.set_status(RelayStatus {
            shell: true,
            ring: LinkState::Disconnected,
        });
        ShellSession {
            relay: self.clone(),
            session,
            outbound: rx,
            greeted: false,
        }
    }

    /// The transport the protocol runs over. Writes fail while no ring is
    /// connected; see [`Relay::connect`].
    pub fn transport(&self) -> RelayTransport {
        RelayTransport {
            inner: self.inner.clone(),
        }
    }

    /// Ask the shell to connect to the ring at `address` and wait until it
    /// reports the link up. Already connected is success.
    pub async fn connect(
        &self,
        address: &str,
        timeout: Duration,
    ) -> oura_link::Result<RelayTransport> {
        let mut status = self.watch();
        if *status.borrow_and_update()
            == (RelayStatus {
                shell: true,
                ring: LinkState::Connected,
            })
        {
            return Ok(self.transport());
        }
        self.inner.send(ToShell::Connect {
            address: address.to_string(),
        })?;
        let up = tokio::time::timeout(timeout, async {
            loop {
                if status.changed().await.is_err() {
                    return Err(no_shell());
                }
                let now = *status.borrow_and_update();
                if !now.shell {
                    return Err(no_shell());
                }
                if now.ring == LinkState::Connected {
                    return Ok(());
                }
            }
        })
        .await;
        match up {
            Ok(Ok(())) => Ok(self.transport()),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(oura_link::Error::ConnectTimeout),
        }
    }

    /// Ask the shell to drop the ring's connection. Nothing to do without a shell.
    pub fn disconnect(&self) {
        let _ = self.inner.send(ToShell::Disconnect);
    }

    /// Drop the ring's connection and wait, up to `timeout`, for the shell to
    /// say it is down. Without the wait, a connect right after would find
    /// the link still "connected", and lose it to the late disconnect.
    pub async fn disconnect_and_wait(&self, timeout: Duration) {
        let mut status = self.watch();
        if self.inner.send(ToShell::Disconnect).is_err() {
            return;
        }
        let _ = tokio::time::timeout(timeout, status.wait_for(|s| s.ring != LinkState::Connected))
            .await;
    }
}

impl Inner {
    fn set_status(&self, status: RelayStatus) {
        self.status.send_replace(status);
    }

    fn send(&self, msg: ToShell) -> oura_link::Result<()> {
        let shell = self.shell.lock().unwrap();
        let shell = shell.as_ref().ok_or_else(no_shell)?;
        shell.tx.send(msg).map_err(|_| no_shell())
    }

    /// Fail every write waiting for a result: dropping its sender wakes it.
    fn fail_pending(&self) {
        self.pending.lock().unwrap().clear();
    }

    fn detach(&self, session: u64) {
        let mut shell = self.shell.lock().unwrap();
        if shell.as_ref().is_some_and(|s| s.session == session) {
            *shell = None;
            drop(shell);
            self.fail_pending();
            self.set_status(RelayStatus {
                shell: false,
                ring: LinkState::Disconnected,
            });
        }
    }

    fn is_current(&self, session: u64) -> bool {
        self.shell
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|s| s.session == session)
    }
}

fn no_shell() -> oura_link::Error {
    oura_link::Error::Ble("no shell attached to relay the ring".into())
}

/// One attached shell. Feed it what the shell sends with [`ShellSession::deliver`]
/// and send the shell what [`ShellSession::next`] yields. Dropping it detaches
/// the shell (if it is still the current one).
pub struct ShellSession {
    relay: Relay,
    session: u64,
    outbound: mpsc::UnboundedReceiver<ToShell>,
    greeted: bool,
}

impl ShellSession {
    /// The next message for the shell. `None` once a newer shell has replaced
    /// this one: close the connection.
    pub async fn next(&mut self) -> Option<ToShell> {
        self.outbound.recv().await
    }

    /// Take in one message from the shell. An error means the shell broke the
    /// protocol (or was replaced) and the connection should be closed.
    pub fn deliver(&mut self, msg: FromShell) -> Result<(), SessionError> {
        let inner = &self.relay.inner;
        if !inner.is_current(self.session) {
            return Err(SessionError::Replaced);
        }
        match msg {
            FromShell::Hello { version } if version == wire::VERSION => self.greeted = true,
            FromShell::Hello { version } => {
                return Err(SessionError::Version {
                    got: version,
                    want: wire::VERSION,
                })
            }
            _ if !self.greeted => return Err(SessionError::NoHello),
            FromShell::Notify(frame) => {
                // No receivers just means nobody is listening right now.
                let _ = inner.notify.send(frame);
            }
            FromShell::WriteResult { id, status } => {
                // A result for a write that already timed out is dropped.
                if let Some(done) = inner.pending.lock().unwrap().remove(&id) {
                    let _ = done.send(status);
                }
            }
            FromShell::Link(ring) => {
                if ring == LinkState::Disconnected {
                    inner.fail_pending();
                }
                inner.set_status(RelayStatus { shell: true, ring });
            }
        }
        Ok(())
    }

    /// Decode and deliver a raw relay frame.
    pub fn deliver_bytes(&mut self, frame: &[u8]) -> Result<(), SessionError> {
        self.deliver(FromShell::decode(frame)?)
    }
}

impl Drop for ShellSession {
    fn drop(&mut self) {
        self.relay.inner.detach(self.session);
    }
}

/// `oura_link::Transport` over the relay. Cheap to clone; every clone shares
/// the one link.
#[derive(Clone)]
pub struct RelayTransport {
    inner: Arc<Inner>,
}

#[async_trait]
impl Transport for RelayTransport {
    async fn write(&self, data: &[u8]) -> oura_link::Result<()> {
        let _one_at_a_time = self.inner.write_lock.lock().await;
        if self.inner.status.borrow().ring != LinkState::Connected {
            return Err(oura_link::Error::Ble("ring not connected".into()));
        }
        let id = self.inner.next_write.fetch_add(1, Ordering::Relaxed);
        let (done, result) = oneshot::channel();
        self.inner.pending.lock().unwrap().insert(id, done);
        if let Err(e) = self.inner.send(ToShell::Write {
            id,
            data: data.to_vec(),
        }) {
            self.inner.pending.lock().unwrap().remove(&id);
            return Err(e);
        }
        match tokio::time::timeout(self.inner.write_timeout, result).await {
            Ok(Ok(0)) => Ok(()),
            Ok(Ok(status)) => Err(oura_link::Error::Ble(format!(
                "GATT write failed with status {status}"
            ))),
            Ok(Err(_)) => Err(oura_link::Error::Ble("ring link lost during write".into())),
            Err(_) => {
                self.inner.pending.lock().unwrap().remove(&id);
                Err(oura_link::Error::Ble(
                    "shell did not finish the write in time".into(),
                ))
            }
        }
    }

    fn subscribe(&self) -> broadcast::Receiver<Vec<u8>> {
        self.inner.notify.subscribe()
    }
}

#[cfg(test)]
mod tests;
