use super::*;
use crate::fake::{FakeShell, Script};
use oura_link::OuraClient;

const QUIET: Duration = Duration::from_millis(30);

fn connected(relay: &Relay) -> ShellSession {
    let mut s = relay.attach();
    s.deliver(FromShell::Hello {
        version: wire::VERSION,
    })
    .unwrap();
    s.deliver(FromShell::Link(LinkState::Connected)).unwrap();
    s
}

#[tokio::test]
async fn oura_client_runs_over_the_relay() {
    // Captured exchanges from oura-link's own tests.
    let script = Script::new();
    script
        .on("0803000000", &["091202000003040301000105000cffeeddccbbaa"])
        .on("2f012b", &["2f102c0e2d6a0a08c99b4365f458e6e97382"])
        .on("2f112da38a8772d3acb6db5c2b516dd56987c8", &["2f022e00"]);
    let relay = Relay::default();
    let _shell = FakeShell::attach(&relay, script.clone());

    let transport = relay
        .connect("AA:BB", Duration::from_secs(1))
        .await
        .unwrap();
    let client = OuraClient::new(transport).with_quiet(QUIET);
    assert_eq!(client.firmware().await.unwrap().firmware_version, "3.4.3");
    let key: [u8; 16] = hex::decode("4431967d8bacc2659743142b68391d9a")
        .unwrap()
        .try_into()
        .unwrap();
    assert!(client.authenticate(&key).await.unwrap().is_success());
    assert_eq!(script.writes()[0], "0803000000");
}

#[tokio::test]
async fn writes_fail_without_a_shell_or_a_ring() {
    let relay = Relay::default();
    let err = relay.transport().write(&[1]).await.unwrap_err();
    assert!(err.to_string().contains("not connected"), "{err}");

    let mut s = relay.attach();
    s.deliver(FromShell::Hello {
        version: wire::VERSION,
    })
    .unwrap();
    assert!(
        relay.transport().write(&[1]).await.is_err(),
        "shell attached, ring still down"
    );
    assert!(relay.connect("x", Duration::from_millis(1)).await.is_err());
}

#[tokio::test]
async fn connect_asks_the_shell_and_waits_for_the_link() {
    let relay = Relay::default();
    let err = relay
        .connect("AA", Duration::from_millis(50))
        .await
        .err()
        .unwrap();
    assert!(err.to_string().contains("no shell"), "{err}");

    let mut s = relay.attach();
    s.deliver(FromShell::Hello {
        version: wire::VERSION,
    })
    .unwrap();
    let r = relay.clone();
    let waiting =
        tokio::spawn(async move { r.connect("AA:BB", Duration::from_secs(2)).await.map(|_| ()) });
    assert_eq!(
        s.next().await,
        Some(ToShell::Connect {
            address: "AA:BB".into()
        })
    );
    s.deliver(FromShell::Link(LinkState::Connected)).unwrap();
    waiting.await.unwrap().unwrap();
    assert_eq!(
        relay.status(),
        RelayStatus {
            shell: true,
            ring: LinkState::Connected
        }
    );

    // Already up: no second connect request.
    relay
        .connect("AA:BB", Duration::from_millis(50))
        .await
        .unwrap();
    relay.disconnect();
    assert_eq!(s.next().await, Some(ToShell::Disconnect));
}

#[tokio::test]
async fn connect_times_out_when_the_ring_never_comes_up() {
    let relay = Relay::default();
    let mut s = relay.attach();
    s.deliver(FromShell::Hello {
        version: wire::VERSION,
    })
    .unwrap();
    let err = relay
        .connect("AA", Duration::from_millis(50))
        .await
        .err()
        .unwrap();
    assert!(matches!(err, oura_link::Error::ConnectTimeout), "{err}");
}

#[tokio::test]
async fn a_new_shell_replaces_the_old_one() {
    let relay = Relay::default();
    let mut old = connected(&relay);
    let _new = relay.attach();
    assert_eq!(old.next().await, None, "the old session's stream ends");
    assert_eq!(
        old.deliver(FromShell::Notify(vec![1])),
        Err(SessionError::Replaced)
    );
    drop(old); // must not detach the newer shell
    assert_eq!(
        relay.status(),
        RelayStatus {
            shell: true,
            ring: LinkState::Disconnected
        }
    );
}

#[tokio::test]
async fn losing_the_shell_or_the_ring_fails_a_write_at_once() {
    for lose_shell in [true, false] {
        let relay = Relay::new(Duration::from_secs(30));
        let mut s = connected(&relay);
        let t = relay.transport();
        let write = tokio::spawn(async move { t.write(&[0x08]).await });
        assert!(matches!(s.next().await, Some(ToShell::Write { .. })));
        if lose_shell {
            drop(s);
        } else {
            s.deliver(FromShell::Link(LinkState::Disconnected)).unwrap();
        }
        let err = tokio::time::timeout(Duration::from_secs(1), write)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert!(err.to_string().contains("lost"), "{err}");
    }
}

#[tokio::test]
async fn gatt_failures_and_silence_are_errors() {
    let relay = Relay::new(Duration::from_millis(50));
    let mut s = connected(&relay);
    let t = relay.transport();

    let w = tokio::spawn({
        let t = t.clone();
        async move { t.write(&[1]).await }
    });
    let Some(ToShell::Write { id, .. }) = s.next().await else {
        panic!()
    };
    s.deliver(FromShell::WriteResult { id, status: 0x85 })
        .unwrap();
    assert!(w.await.unwrap().unwrap_err().to_string().contains("133"));

    // The shell never answers: the write times out, and a late answer is ignored.
    let err = t.write(&[2]).await.unwrap_err();
    assert!(err.to_string().contains("in time"), "{err}");
    let Some(ToShell::Write { id, .. }) = s.next().await else {
        panic!()
    };
    s.deliver(FromShell::WriteResult { id, status: 0 }).unwrap();
}

#[tokio::test]
async fn writes_are_sent_one_at_a_time() {
    let relay = Relay::default();
    let mut s = connected(&relay);
    let (a, b) = (relay.transport(), relay.transport());
    let first = tokio::spawn(async move { a.write(&[0xa]).await });
    let Some(ToShell::Write { id, data }) = s.next().await else {
        panic!()
    };
    let second = tokio::spawn(async move { b.write(&[0xb]).await });
    // While the first write is unanswered, nothing else goes out.
    assert!(tokio::time::timeout(Duration::from_millis(100), s.next())
        .await
        .is_err());
    s.deliver(FromShell::WriteResult { id, status: 0 }).unwrap();
    first.await.unwrap().unwrap();
    let Some(ToShell::Write {
        id: id2,
        data: data2,
    }) = s.next().await
    else {
        panic!()
    };
    assert_ne!(data, data2);
    s.deliver(FromShell::WriteResult { id: id2, status: 0 })
        .unwrap();
    second.await.unwrap().unwrap();
}

#[tokio::test]
async fn notifications_reach_subscribers() {
    let relay = Relay::default();
    let mut s = connected(&relay);
    let mut rx = relay.transport().subscribe();
    s.deliver_bytes(&[0x02, 0xde, 0xad]).unwrap();
    assert_eq!(rx.recv().await.unwrap(), vec![0xde, 0xad]);
}

#[test]
fn a_shell_must_say_hello_in_its_version() {
    let relay = Relay::default();
    let mut s = relay.attach();
    assert_eq!(
        s.deliver(FromShell::Notify(vec![])),
        Err(SessionError::NoHello)
    );
    assert_eq!(
        s.deliver(FromShell::Hello { version: 9 }),
        Err(SessionError::Version {
            got: 9,
            want: wire::VERSION
        })
    );
    assert!(matches!(
        s.deliver_bytes(&[0x7f]),
        Err(SessionError::Wire(_))
    ));
}
