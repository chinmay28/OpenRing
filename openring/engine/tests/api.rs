//! The HTTP contract: who may call what, and the shapes the web client and
//! the shell will be compiled against.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use openring_engine::data::DataDir;
use openring_engine::engine::Engine;
use openring_engine::fake::{gen3_ring, FakeShell};
use openring_engine::gate::{Gate, SESSION_COOKIE};
use openring_engine::link::RelayLink;
use openring_engine::relay::{FromShell, Relay};
use serde_json::{json, Value};
use tower::ServiceExt;

const SECRET: &str = "0123456789abcdef0123456789abcdef";

struct App {
    router: axum::Router,
    relay: Relay,
    _dir: tempfile::TempDir,
}

fn app() -> App {
    let dir = tempfile::tempdir().unwrap();
    let relay = Relay::default();
    let link = Arc::new(RelayLink::new(relay.clone(), Duration::from_secs(1)));
    let engine = Engine::new(
        DataDir::open(dir.path()).unwrap(),
        link,
        Some(relay.clone()),
    )
    .with_quiet(Duration::from_millis(20));
    App {
        router: openring_engine::api::router(engine, Gate::new(SECRET).unwrap()),
        relay,
        _dir: dir,
    }
}

enum As {
    Shell,
    Page,
    Stranger,
}

async fn call(
    app: &App,
    who: As,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(path);
    req = match who {
        As::Shell => req.header(header::AUTHORIZATION, format!("Bearer {SECRET}")),
        As::Page => req.header(header::COOKIE, format!("{SESSION_COOKIE}={SECRET}")),
        As::Stranger => req,
    };
    let body = match body {
        Some(v) => {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let res = app
        .router
        .clone()
        .oneshot(req.body(body).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, value)
}

#[tokio::test]
async fn strangers_get_nothing_and_the_page_gets_only_the_api() {
    let app = app();
    for path in ["/api/health", "/api/ring", "/_engine/status", "/nope"] {
        let (status, body) = call(&app, As::Stranger, Method::GET, path, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(body, json!({ "error": "not allowed" }));
    }
    assert_eq!(
        call(&app, As::Page, Method::GET, "/api/health", None)
            .await
            .0,
        StatusCode::OK
    );
    for (method, path) in [
        (Method::GET, "/_engine/status"),
        (Method::PUT, "/_engine/key"),
        (Method::GET, "/_engine/link"),
    ] {
        assert_eq!(
            call(&app, As::Page, method, path, None).await.0,
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
    }
    let (status, body) = call(&app, As::Shell, Method::GET, "/nope", None).await;
    assert_eq!(
        (status, body),
        (StatusCode::NOT_FOUND, json!({ "error": "not found" }))
    );
}

#[tokio::test]
async fn health_names_the_build() {
    let (status, body) = call(&app(), As::Page, Method::GET, "/api/health", None).await;
    assert_eq!(status, StatusCode::OK);
    let keys: Vec<&str> = body
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["api_level", "upstream_rev", "version"]);
    assert_eq!(body["api_level"], 1);
    assert!(body["version"].as_str().unwrap().starts_with('v'));
}

#[tokio::test]
async fn the_shell_sets_up_the_ring_and_its_key() {
    let app = app();
    let (status, body) = call(&app, As::Shell, Method::GET, "/_engine/ring", None).await;
    assert_eq!((status, body), (StatusCode::OK, Value::Null));

    for bad in [
        json!({}),
        json!({ "address": "" }),
        json!({ "address": "x".repeat(65) }),
    ] {
        let (status, body) = call(&app, As::Shell, Method::PUT, "/_engine/ring", Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["error"].is_string());
    }
    let ring = json!({ "address": "A0:38:F8:00:11:22", "name": null });
    assert_eq!(
        call(
            &app,
            As::Shell,
            Method::PUT,
            "/_engine/ring",
            Some(ring.clone())
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, As::Shell, Method::GET, "/_engine/ring", None)
            .await
            .1,
        ring
    );

    for bad in [
        json!({ "key": "abcd" }),
        json!({ "key": "not hex" }),
        json!({}),
    ] {
        assert_eq!(
            call(&app, As::Shell, Method::PUT, "/_engine/key", Some(bad))
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
    }
    let key = json!({ "key": "4431967d8bacc2659743142b68391d9a" });
    assert_eq!(
        call(&app, As::Shell, Method::PUT, "/_engine/key", Some(key))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let ring_now = call(&app, As::Page, Method::GET, "/api/ring", None).await.1;
    assert_eq!(
        (ring_now["configured"].clone(), ring_now["has_key"].clone()),
        (json!(true), json!(true))
    );
    assert!(
        !ring_now.to_string().contains("4431967d"),
        "the key is never served"
    );

    assert_eq!(
        call(&app, As::Shell, Method::DELETE, "/_engine/key", None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, As::Page, Method::GET, "/api/ring", None).await.1["has_key"],
        json!(false)
    );
}

#[tokio::test]
async fn a_second_sync_waits_its_turn() {
    let app = app();
    call(
        &app,
        As::Shell,
        Method::PUT,
        "/_engine/ring",
        Some(json!({ "address": "AA" })),
    )
    .await;
    call(
        &app,
        As::Shell,
        Method::PUT,
        "/_engine/key",
        Some(json!({ "key": "00".repeat(16) })),
    )
    .await;
    // A shell that never brings the ring up: the first sync waits on connect.
    let mut silent = app.relay.attach();
    silent.deliver(FromShell::Hello { version: 1 }).unwrap();

    let (status, body) = call(&app, As::Page, Method::POST, "/api/ring/sync", None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(body["state"], "running");
    let (status, body) = call(&app, As::Page, Method::POST, "/api/ring/sync", None).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::CONFLICT,
            json!({ "error": "a sync is already running" })
        )
    );
}

#[tokio::test]
async fn a_sync_through_the_api_fills_in_the_ring() {
    let app = app();
    call(
        &app,
        As::Shell,
        Method::PUT,
        "/_engine/ring",
        Some(json!({ "address": "AA" })),
    )
    .await;
    call(
        &app,
        As::Shell,
        Method::PUT,
        "/_engine/key",
        Some(json!({ "key": "4431967d8bacc2659743142b68391d9a" })),
    )
    .await;
    let _shell = FakeShell::attach(&app.relay, gen3_ring());

    let (status, _) = call(&app, As::Page, Method::POST, "/api/ring/sync", None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let mut sync = Value::Null;
    for _ in 0..200 {
        sync = call(&app, As::Page, Method::GET, "/api/ring/sync", None)
            .await
            .1;
        if sync["state"] != "running" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(sync["state"], "succeeded", "{sync}");
    assert_eq!(
        sync["last_success"]["report"],
        json!({ "serial": "RNGTEST1", "events_synced": 2, "inserted": 2, "next_cursor": 3, "battery_percent": 72 })
    );

    let ring = call(&app, As::Page, Method::GET, "/api/ring", None).await.1;
    let mut keys: Vec<&str> = ring
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "address",
            "battery",
            "configured",
            "device",
            "events",
            "has_key",
            "link",
            "sync"
        ]
    );
    assert_eq!(ring["device"]["serial"], "RNGTEST1");
    assert_eq!(ring["device"]["firmware"], "3.4.3");
    assert_eq!(ring["battery"]["percent"], 72);
    assert_eq!(
        ring["events"],
        json!({ "total": 2, "decoded": ring["events"]["decoded"] })
    );
    assert_eq!(ring["link"]["kind"], "relay");
    assert_eq!(ring["link"]["shell"], true);
}

#[tokio::test]
async fn the_shell_pairs_a_reset_ring() {
    let app = app();
    let (status, body) = call(&app, As::Shell, Method::POST, "/_engine/pair", None).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::BAD_REQUEST,
            json!({ "error": "no ring set up yet" })
        )
    );
    assert_eq!(
        call(&app, As::Page, Method::POST, "/_engine/pair", None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );

    call(
        &app,
        As::Shell,
        Method::PUT,
        "/_engine/ring",
        Some(json!({ "address": "AA" })),
    )
    .await;
    let (status, body) = call(&app, As::Shell, Method::POST, "/_engine/pair", None).await;
    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "no shell to reach the ring: {body}"
    );

    let _shell = FakeShell::attach(&app.relay, openring_engine::fake::reset_ring());
    let (status, body) = call(&app, As::Shell, Method::POST, "/_engine/pair", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({ "serial": "RNGTEST1", "reused_key": false, "battery_percent": 72 })
    );
    assert_eq!(
        call(&app, As::Page, Method::GET, "/api/ring", None).await.1["has_key"],
        json!(true)
    );
}
