//! The HomeAPI copy end to end: the engine's API, a real sync, and a fake
//! HomeAPI server speaking HomeAPI's API over HTTP.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use http_body_util::BodyExt;
use openring_engine::data::DataDir;
use openring_engine::engine::Engine;
use openring_engine::fake::{gen3_ring, FakeShell, KEY_HEX};
use openring_engine::gate::Gate;
use openring_engine::link::RelayLink;
use openring_engine::relay::Relay;
use serde_json::{json, Value};
use tower::ServiceExt;

const SECRET: &str = "0123456789abcdef0123456789abcdef";

/// Entries by key: (category, value). And every Authorization header seen.
#[derive(Clone, Default)]
struct Home {
    entries: Arc<Mutex<BTreeMap<String, (String, Value)>>>,
    auth: Arc<Mutex<Vec<String>>>,
    writes: Arc<Mutex<usize>>,
}

async fn fake_homeapi() -> (String, Home) {
    let home = Home::default();
    let seen = |h: &Home, headers: &HeaderMap| {
        if let Some(a) = headers.get(header::AUTHORIZATION) {
            h.auth.lock().unwrap().push(a.to_str().unwrap().into());
        }
    };
    let app = Router::new()
        .route(
            "/api/health",
            get(|| async { Json(json!({ "status": "ok", "version": "v2026.12.99" })) }),
        )
        .route(
            "/api/entries/{key}",
            get(
                |State(h): State<Home>, Path(key): Path<String>| async move {
                    match h.entries.lock().unwrap().get(&key) {
                        Some((c, v)) => (
                            StatusCode::OK,
                            Json(json!({ "id": 1, "category": c, "key": key, "value": v })),
                        ),
                        None => (
                            StatusCode::NOT_FOUND,
                            Json(json!({ "error": "Entry not found", "code": "NOT_FOUND" })),
                        ),
                    }
                },
            )
            .put(
                move |State(h): State<Home>,
                      headers: HeaderMap,
                      Path(key): Path<String>,
                      body: Bytes| async move {
                    seen(&h, &headers);
                    let b: Value = serde_json::from_slice(&body).unwrap();
                    let mut e = h.entries.lock().unwrap();
                    if !e.contains_key(&key) {
                        return (
                            StatusCode::NOT_FOUND,
                            Json(json!({ "error": "Entry not found" })),
                        );
                    }
                    *h.writes.lock().unwrap() += 1;
                    e.insert(
                        key,
                        (b["category"].as_str().unwrap().into(), b["value"].clone()),
                    );
                    (StatusCode::OK, Json(json!({})))
                },
            ),
        )
        .route(
            "/api/entries",
            post(
                move |State(h): State<Home>, headers: HeaderMap, body: Bytes| async move {
                    seen(&h, &headers);
                    let b: Value = serde_json::from_slice(&body).unwrap();
                    *h.writes.lock().unwrap() += 1;
                    h.entries.lock().unwrap().insert(
                        b["key"].as_str().unwrap().into(),
                        (b["category"].as_str().unwrap().into(), b["value"].clone()),
                    );
                    (StatusCode::CREATED, Json(json!({})))
                },
            ),
        )
        .with_state(home.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), home)
}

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

async fn call(app: &App, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {SECRET}"))
        .body(body.map_or(Body::empty(), |v| Body::from(v.to_string())))
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        },
    )
}

#[tokio::test]
async fn a_sync_is_copied_and_a_new_install_restores_the_ring() {
    let (url, home) = fake_homeapi().await;
    let app = app();
    let (status, body) = call(&app, Method::GET, "/api/homeapi", None).await;
    assert_eq!(
        (status, body["configured"].clone()),
        (StatusCode::OK, json!(false))
    );
    assert_eq!(
        call(&app, Method::POST, "/api/homeapi/push", None).await,
        (
            StatusCode::BAD_REQUEST,
            json!({ "error": "no HomeAPI set up" })
        )
    );

    for bad in [
        json!({ "url": "nas:9999" }),
        json!({ "url": &url, "every_minutes": 1 }),
        json!({}),
    ] {
        assert_eq!(
            call(&app, Method::PUT, "/api/homeapi", Some(bad)).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        call(
            &app,
            Method::PUT,
            "/api/homeapi",
            Some(json!({ "url": "http://127.0.0.1:9/" }))
        )
        .await
        .0,
        StatusCode::BAD_GATEWAY,
        "nothing listens there"
    );
    let with_password = url.replacen("http://", "http://me:secret@", 1);
    let (status, body) = call(
        &app,
        Method::PUT,
        "/api/homeapi",
        Some(json!({ "url": with_password, "backup_key": true })),
    )
    .await;
    assert_eq!(
        (status, body),
        (StatusCode::OK, json!({ "version": "v2026.12.99" }))
    );
    let (_, status) = call(&app, Method::GET, "/api/homeapi", None).await;
    assert_eq!(status["url"], url.replacen("http://", "http://me:•••@", 1));
    assert!(
        !status.to_string().contains("secret"),
        "the password is never served"
    );
    assert_eq!(
        (status["category"].clone(), status["every_minutes"].clone()),
        (json!("openring"), json!(60))
    );

    // A sync copies the ring (no nights in the scripted history yet).
    call(
        &app,
        Method::PUT,
        "/_engine/ring",
        Some(json!({ "address": "A0:38:F8:00:11:22" })),
    )
    .await;
    call(
        &app,
        Method::PUT,
        "/_engine/key",
        Some(json!({ "key": KEY_HEX })),
    )
    .await;
    let _shell = FakeShell::attach(&app.relay, gen3_ring());
    call(&app, Method::POST, "/api/ring/sync", None).await;
    let mut copied = false;
    for _ in 0..200 {
        if home.entries.lock().unwrap().contains_key("openring-ring") {
            copied = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(copied, "the sync was followed by a push");
    let entries = home.entries.lock().unwrap().clone();
    assert_eq!(
        entries["openring-ring"],
        (
            "openring".to_string(),
            json!({ "address": "A0:38:F8:00:11:22", "name": null, "key": KEY_HEX })
        )
    );
    assert_eq!(entries["openring-latest"].1["ring"]["serial"], "RNGTEST1");
    assert_eq!(entries["openring-latest"].1["ring"]["battery_percent"], 72);
    assert!(home
        .auth
        .lock()
        .unwrap()
        .iter()
        .all(|a| a == "Basic bWU6c2VjcmV0"));

    // Nothing changed: a push writes nothing. The sync's own push may still
    // be finishing (409 while it runs), so this one waits its turn.
    let mut answer = (StatusCode::CONFLICT, json!(null));
    for _ in 0..200 {
        let writes = *home.writes.lock().unwrap();
        answer = call(&app, Method::POST, "/api/homeapi/push", None).await;
        if answer.0 != StatusCode::CONFLICT {
            assert_eq!(*home.writes.lock().unwrap(), writes);
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let writes = *home.writes.lock().unwrap();
    let (status, report) = answer;
    assert_eq!(
        (status, report),
        (StatusCode::OK, json!({ "written": 0, "unchanged": 2 }))
    );
    assert_eq!(*home.writes.lock().unwrap(), writes);

    // A new install: the ring, its key and the HomeAPI settings come back.
    let fresh = self::app();
    assert_eq!(
        call(
            &fresh,
            Method::POST,
            "/_engine/restore",
            Some(json!({ "url": with_password, "category": "health" }))
        )
        .await,
        (
            StatusCode::NOT_FOUND,
            json!({ "error": "HomeAPI has no Open Ring setup in \"health\"" })
        )
    );
    let (status, body) = call(
        &fresh,
        Method::POST,
        "/_engine/restore",
        Some(json!({ "url": with_password })),
    )
    .await;
    assert_eq!(
        (status, body),
        (StatusCode::OK, json!({ "key_restored": true }))
    );
    let (_, ring) = call(&fresh, Method::GET, "/api/ring", None).await;
    assert_eq!(
        (ring["configured"].clone(), ring["has_key"].clone()),
        (json!(true), json!(true))
    );
    assert_eq!(ring["address"], "A0:38:F8:00:11:22");
    assert_eq!(
        call(&fresh, Method::GET, "/api/homeapi", None).await.1["configured"],
        true
    );

    // Stopping keeps what HomeAPI has.
    assert_eq!(
        call(&app, Method::DELETE, "/api/homeapi", None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, Method::GET, "/api/homeapi", None).await.1["configured"],
        false
    );
    assert!(home.entries.lock().unwrap().contains_key("openring-ring"));
}

#[tokio::test]
async fn the_page_cannot_restore() {
    let app = app();
    let req = Request::post("/_engine/restore")
        .header(header::COOKIE, format!("openring_session={SECRET}"))
        .body(Body::from(json!({ "url": "http://h" }).to_string()))
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}
