//! The real `openring-engine` binary, driven the way the Android shell will
//! drive it: started with the secret in its environment, found by its ready
//! line, given a ring and a key, attached to over the relay WebSocket (here
//! playing a scripted ring), asked to sync, and stopped by closing stdin.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use futures::{SinkExt, StreamExt};
use openring_engine::fake::{gen3_ring, KEY_HEX};
use openring_engine::launcher::Ready;
use openring_engine::relay::{FromShell, ToShell};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

const SECRET: &str = "e2e-secret-e2e-secret-e2e-secret-0";

fn start(data: &std::path::Path) -> (Child, Ready) {
    start_with(data, &[])
}

fn start_with(data: &std::path::Path, env: &[(&str, &str)]) -> (Child, Ready) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_openring-engine"))
        .args(["--data", data.to_str().unwrap(), "--tz", "Europe/Paris"])
        .env("OPENRING_ENGINE_SECRET", SECRET)
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = lines.next().expect("a ready line").unwrap();
    let ready = Ready::parse(&line).unwrap_or_else(|| panic!("not a ready line: {line}"));
    (child, ready)
}

/// Minimal HTTP/1.1, enough for the API, with the shell's bearer.
async fn http(port: u16, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {SECRET}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut res = String::new();
    s.read_to_string(&mut res).await.unwrap();
    let status = res[9..12].parse().unwrap();
    let body = res.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
    (
        status,
        if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(body).unwrap()
        },
    )
}

#[tokio::test]
async fn the_shell_contract_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let (mut child, ready) = start(dir.path());
    assert_eq!(ready.api, openring_engine::version::API_LEVEL);
    let port = ready.port;

    // Nothing without the secret.
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    s.write_all(b"GET /api/health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut res = String::new();
    s.read_to_string(&mut res).await.unwrap();
    assert!(res.starts_with("HTTP/1.1 401"), "{res}");

    assert_eq!(
        http(
            port,
            "PUT",
            "/_engine/ring",
            Some(json!({ "address": "AA:BB" }))
        )
        .await
        .0,
        204
    );
    assert_eq!(
        http(port, "PUT", "/_engine/key", Some(json!({ "key": KEY_HEX })))
            .await
            .0,
        204
    );

    // The shell attaches over the relay and plays the ring.
    let mut req = format!("ws://127.0.0.1:{port}/_engine/link")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("Authorization", format!("Bearer {SECRET}").parse().unwrap());
    let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    let (mut tx, mut rx) = ws.split();
    tx.send(Message::Binary(
        FromShell::Hello { version: 1 }.encode().into(),
    ))
    .await
    .unwrap();
    let script = gen3_ring();
    let shell = tokio::spawn(async move {
        let mut connects = 0;
        while let Some(Ok(msg)) = rx.next().await {
            let Message::Binary(bytes) = msg else {
                continue;
            };
            let msg = ToShell::decode(&bytes).unwrap();
            connects +=
                matches!(msg, ToShell::Connect { ref address } if address == "AA:BB") as u32;
            for reply in script.respond(msg) {
                tx.send(Message::Binary(reply.encode().into()))
                    .await
                    .unwrap();
            }
        }
        connects
    });

    assert_eq!(http(port, "POST", "/api/ring/sync", None).await.0, 202);
    let started = Instant::now();
    let sync = loop {
        let (_, s) = http(port, "GET", "/api/ring/sync", None).await;
        if s["state"] != "running" {
            break s;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "sync still running: {s}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(sync["state"], "succeeded", "{sync}");
    assert_eq!(sync["last_success"]["report"]["inserted"], 2);

    let (_, ring) = http(port, "GET", "/api/ring", None).await;
    assert_eq!(ring["device"]["serial"], "RNGTEST1");
    assert_eq!(ring["battery"]["percent"], 72);
    assert_eq!(ring["link"]["shell"], true);

    // Closing stdin stops the engine, which closes the relay.
    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(5);
    while child.try_wait().unwrap().is_none() {
        assert!(
            Instant::now() < deadline,
            "engine did not exit on stdin EOF"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(child.wait().unwrap().success());
    assert_eq!(shell.await.unwrap(), 1, "one connect for one sync");
    assert!(dir.path().join("openring.sqlite").exists());
}

/// Stop the engine the way the shell does, and check it exits cleanly.
fn stop(mut child: Child) {
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
}

#[tokio::test]
async fn an_update_seals_the_key_an_earlier_version_left_plain() {
    let dir = tempfile::tempdir().unwrap();
    // What a version from before sealing left behind.
    std::fs::write(dir.path().join("ring.key"), format!("{KEY_HEX}\n")).unwrap();
    std::fs::write(dir.path().join("ring.json"), r#"{"address":"AA"}"#).unwrap();

    let seal = "ab".repeat(32);
    let (child, ready) = start_with(dir.path(), &[("OPENRING_ENGINE_SEAL", &seal)]);
    let (status, ring) = http(ready.port, "GET", "/api/ring", None).await;
    assert_eq!((status, ring["has_key"].clone()), (200, json!(true)));
    assert!(!dir.path().join("ring.key").exists(), "no plain copy left");
    assert!(dir.path().join("ring.key.sealed").exists());
    stop(child);

    // The next launch, with the same seal, still has the key.
    let (child, ready) = start_with(dir.path(), &[("OPENRING_ENGINE_SEAL", &seal)]);
    let (_, ring) = http(ready.port, "GET", "/api/ring", None).await;
    assert_eq!(ring["has_key"], true);
    stop(child);
}

#[test]
fn refuses_a_malformed_seal() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_openring-engine"))
        .args(["--data", dir.path().to_str().unwrap()])
        .env("OPENRING_ENGINE_SECRET", SECRET)
        .env("OPENRING_ENGINE_SEAL", "abcd")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("OPENRING_ENGINE_SEAL"));
}

#[test]
fn refuses_to_start_without_a_secret() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_openring-engine"))
        .args(["--data", dir.path().to_str().unwrap()])
        .env_remove("OPENRING_ENGINE_SECRET")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("OPENRING_ENGINE_SECRET"));
    assert!(out.stdout.is_empty(), "no ready line");
}
