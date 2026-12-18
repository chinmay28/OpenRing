//! How the engine reaches a ring: over the shell's relay on a phone, over
//! btleplug on a desktop. Everything above this (sync, live data) sees an
//! [`Opened`] connection, which is an ordinary `oura_link::Transport`.

use std::time::Duration;

use async_trait::async_trait;
use oura_link::transport::Transport;
use serde::Serialize;
use tokio::sync::broadcast;

use crate::data::RingConfig;
use crate::relay::{LinkState, Relay, RelayTransport};

/// What the API reports about the path to the ring.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LinkStatus {
    /// `relay` or `ble`.
    pub kind: &'static str,
    /// Relay only: whether a shell is attached.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell: Option<bool>,
    /// Relay only: the shell's connection to the ring.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring: Option<LinkState>,
}

/// A way to open a connection to the configured ring.
#[async_trait]
pub trait Link: Send + Sync + 'static {
    async fn open(&self, ring: &RingConfig) -> oura_link::Result<Opened>;
    fn status(&self) -> LinkStatus;
}

/// One open connection to a ring. Close it when done; a relay connection
/// left open costs the ring battery.
#[async_trait]
pub trait Connection: Transport {
    async fn close(&self);
}

/// An open connection of any kind, usable as an `OuraClient`'s transport.
pub struct Opened(Box<dyn Connection>);

impl Opened {
    pub fn new(conn: impl Connection + 'static) -> Opened {
        Opened(Box::new(conn))
    }

    pub async fn close(&self) {
        self.0.close().await
    }
}

#[async_trait]
impl Transport for Opened {
    async fn write(&self, data: &[u8]) -> oura_link::Result<()> {
        self.0.write(data).await
    }

    fn subscribe(&self) -> broadcast::Receiver<Vec<u8>> {
        self.0.subscribe()
    }
}

/// How long closing waits for the shell to report the ring's link down.
const DISCONNECT_WAIT: Duration = Duration::from_secs(3);

/// The ring through the Android shell.
pub struct RelayLink {
    relay: Relay,
    connect_timeout: Duration,
}

impl RelayLink {
    pub fn new(relay: Relay, connect_timeout: Duration) -> RelayLink {
        RelayLink {
            relay,
            connect_timeout,
        }
    }
}

#[async_trait]
impl Link for RelayLink {
    async fn open(&self, ring: &RingConfig) -> oura_link::Result<Opened> {
        let address = ring
            .address
            .as_deref()
            .filter(|a| !a.trim().is_empty())
            .ok_or_else(|| oura_link::Error::Ble("the relay needs the ring's address".into()))?;
        let transport = self.relay.connect(address, self.connect_timeout).await?;
        Ok(Opened::new(RelayConnection {
            relay: self.relay.clone(),
            transport,
        }))
    }

    fn status(&self) -> LinkStatus {
        let s = self.relay.status();
        LinkStatus {
            kind: "relay",
            shell: Some(s.shell),
            ring: Some(s.ring),
        }
    }
}

struct RelayConnection {
    relay: Relay,
    transport: RelayTransport,
}

#[async_trait]
impl Transport for RelayConnection {
    async fn write(&self, data: &[u8]) -> oura_link::Result<()> {
        self.transport.write(data).await
    }

    fn subscribe(&self) -> broadcast::Receiver<Vec<u8>> {
        self.transport.subscribe()
    }
}

#[async_trait]
impl Connection for RelayConnection {
    async fn close(&self) {
        self.relay.disconnect_and_wait(DISCONNECT_WAIT).await;
    }
}

/// The ring over the host's own Bluetooth (btleplug), for the desktop.
#[cfg(feature = "ble")]
pub mod ble {
    use super::*;
    use oura_link::ble::BleTransport;

    pub struct BleLink {
        pub scan_timeout: Duration,
    }

    #[async_trait]
    impl Link for BleLink {
        async fn open(&self, ring: &RingConfig) -> oura_link::Result<Opened> {
            let name = ring.name.as_deref().unwrap_or("Oura");
            let t = BleTransport::connect(name, ring.address.as_deref(), self.scan_timeout).await?;
            Ok(Opened::new(BleConnection(t)))
        }

        fn status(&self) -> LinkStatus {
            LinkStatus {
                kind: "ble",
                shell: None,
                ring: None,
            }
        }
    }

    struct BleConnection(BleTransport);

    #[async_trait]
    impl Transport for BleConnection {
        async fn write(&self, data: &[u8]) -> oura_link::Result<()> {
            self.0.write(data).await
        }

        fn subscribe(&self) -> broadcast::Receiver<Vec<u8>> {
            self.0.subscribe()
        }
    }

    #[async_trait]
    impl Connection for BleConnection {
        async fn close(&self) {
            let _ = self.0.disconnect().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeShell, Script};

    /// Closing waits for the link to go down, so opening again at once gets
    /// a fresh link, not the old one a moment before it drops.
    #[tokio::test]
    async fn reopening_right_after_a_close_gets_a_live_link() {
        let relay = Relay::default();
        let link = RelayLink::new(relay.clone(), Duration::from_secs(1));
        let script = Script::new();
        script.on("0c00", &["0d03480000"]);
        let _shell = FakeShell::attach(&relay, script);
        let ring = RingConfig {
            address: Some("AA".into()),
            name: None,
        };
        for _ in 0..20 {
            let opened = link.open(&ring).await.unwrap();
            opened.write(&[0x0c, 0x00]).await.unwrap();
            opened.close().await;
        }
    }

    #[tokio::test]
    async fn relay_link_opens_by_address_and_closes_the_ring() {
        let relay = Relay::default();
        let link = RelayLink::new(relay.clone(), Duration::from_secs(1));
        let no_address = RingConfig {
            address: None,
            name: Some("Oura".into()),
        };
        assert!(link.open(&no_address).await.is_err());

        let _shell = FakeShell::attach(&relay, Script::new());
        let opened = link
            .open(&RingConfig {
                address: Some("AA".into()),
                name: None,
            })
            .await
            .unwrap();
        assert_eq!(link.status().ring, Some(LinkState::Connected));
        opened.close().await;
        let mut watch = relay.watch();
        watch
            .wait_for(|s| s.ring == LinkState::Disconnected)
            .await
            .unwrap();
    }
}
