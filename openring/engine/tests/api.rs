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
    .with_quiet(Duration::from_millis(20))
    .with_live_limits(openring_engine::live::Limits {
        check: Duration::from_millis(20),
        cap: Duration::from_secs(30),
    });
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
    for path in ["/api/nope", "/_engine/nope"] {
        let (status, body) = call(&app, As::Shell, Method::GET, path, None).await;
        assert_eq!(
            (status, body),
            (StatusCode::NOT_FOUND, json!({ "error": "not found" })),
            "{path}"
        );
    }
}

/// A raw request: status, headers and body text.
async fn raw(app: &App, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, String) {
    let res = app.router.clone().oneshot(req).await.unwrap();
    let (parts, body) = res.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (
        parts.status,
        parts.headers,
        String::from_utf8_lossy(&bytes).into(),
    )
}

#[tokio::test]
async fn any_other_page_is_the_web_client() {
    let app = app();
    for path in ["/", "/night/1764630000", "/trends"] {
        let req = Request::get(path)
            .header(header::COOKIE, format!("{SESSION_COOKIE}={SECRET}"))
            .body(Body::empty())
            .unwrap();
        let (status, headers, body) = raw(&app, req).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/html"));
        assert!(body.contains("Open Ring"), "{path}");
    }
    let head = Request::head("/trends")
        .header(header::COOKIE, format!("{SESSION_COOKIE}={SECRET}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(raw(&app, head).await.0, StatusCode::OK);
    let post = Request::post("/trends")
        .header(header::COOKIE, format!("{SESSION_COOKIE}={SECRET}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(raw(&app, post).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_desktop_browser_logs_in_with_the_secret() {
    let app = app();
    for bad in ["/_login", "/_login?token=nope", "/_login?token="] {
        let (status, _, _) = raw(&app, Request::get(bad).body(Body::empty()).unwrap()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{bad}");
    }
    let req = Request::get(format!("/_login?token={SECRET}"))
        .body(Body::empty())
        .unwrap();
    let (status, headers, _) = raw(&app, req).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers[header::LOCATION], "/");
    assert_eq!(
        headers[header::SET_COOKIE],
        format!("{SESSION_COOKIE}={SECRET}; Path=/; HttpOnly; SameSite=Strict").as_str()
    );
}

#[tokio::test]
async fn nights_list_and_detail() {
    let app = app();
    let (status, body) = call(&app, As::Page, Method::GET, "/api/nights", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "nights": [],
            "naps": [],
            "days": [],
            "undated_nights": 0,
            "available": { "stages": "pending", "estimating": 0, "hr": false, "hrv": false, "temperature": false, "spo2": false }
        })
    );
    let (status, body) = call(&app, As::Page, Method::GET, "/api/events", None).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::OK,
            json!({ "total": 0, "kinds": [], "recent": [] })
        )
    );
    let (status, body) = call(&app, As::Page, Method::POST, "/api/data/export", None).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::NOT_FOUND,
            json!({ "error": "nothing to export yet: sync the ring first" })
        )
    );
    for path in ["/api/nights/1764630000", "/api/nights/yesterday"] {
        let (status, body) = call(&app, As::Page, Method::GET, path, None).await;
        assert_eq!(
            (status, body),
            (StatusCode::NOT_FOUND, json!({ "error": "no such night" })),
            "{path}"
        );
    }
}

/// A night and an afternoon doze, as the ring stores them: the nap is in
/// its own list, with the nights' shape, and served by its id.
#[tokio::test]
async fn a_daytime_nap_is_listed_apart_from_the_nights() {
    use oura_protocol::events::RingEvent;
    const T0: i64 = 1_764_630_000; // 1 Dec 2025, 23:00 UTC
    const DS0: u32 = 1_000_000;
    let app = app();
    let event = |tag: u8, name: &'static str, timestamp: u32, body: Vec<u8>| RingEvent {
        tag,
        name,
        timestamp,
        decoded: oura_protocol::events::decode_event_body(tag, &body),
        body,
    };
    let bedtime = |from_s: u32, to_s: u32| {
        let (start, end) = (DS0 + from_s * 10, DS0 + to_s * 10);
        let body = [start.to_le_bytes(), end.to_le_bytes()].concat();
        event(0x76, "bedtime_period", end + 600, body)
    };
    {
        let store = oura_store::Store::open(app._dir.path().join("openring.sqlite")).unwrap();
        // The ring's clock, set by the sync before the night.
        let sync = event(0x42, "time_sync", DS0, (T0 as u32).to_le_bytes().to_vec());
        for e in [
            sync,
            bedtime(0, 8 * 3600),
            bedtime(15 * 3600, 15 * 3600 + 45 * 60),
        ] {
            assert!(store.insert_event("RNG", &e).unwrap());
        }
    }
    let (status, body) = call(&app, As::Page, Method::GET, "/api/nights", None).await;
    assert_eq!(status, StatusCode::OK);

    // Which of the two short sleeps is a nap depends on where the test runs
    // (the daytime is local); eight hours never are.
    let offset = openring_engine::localtime::utc_offset_s;
    let (doze, doze_end) = (T0 + 15 * 3600, T0 + 15 * 3600 + 45 * 60);
    let nap =
        openring_engine::naps::kind(doze, doze_end, &offset) == openring_engine::naps::Kind::Nap;
    let ids = |list: &Value| -> Vec<i64> {
        let list = list.as_array().unwrap();
        list.iter().map(|n| n["id"].as_i64().unwrap()).collect()
    };
    if nap {
        assert_eq!(ids(&body["nights"]), [T0]);
        assert_eq!(ids(&body["naps"]), [doze]);
        assert_eq!(body["naps"][0]["kind"], "nap");
        assert_eq!(body["naps"][0]["time_in_bed_s"], 45 * 60);
        assert_eq!(body["naps"][0]["sleep_score"], Value::Null);
    } else {
        assert_eq!(ids(&body["nights"]), [T0, doze]);
        assert_eq!(ids(&body["naps"]), Vec::<i64>::new());
    }
    assert_eq!(body["nights"][0]["kind"], "night");
    let days = body["days"].as_array().unwrap();
    let naps: u64 = days.iter().map(|d| d["naps"].as_u64().unwrap()).sum();
    let total: i64 = days.iter().map(|d| d["total_s"].as_i64().unwrap()).sum();
    assert_eq!(naps, u64::from(nap));
    assert_eq!(total, 8 * 3600 + 45 * 60, "every sleep is in some day");
    let keys: Vec<&str> = days[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        ["date", "nap_s", "naps", "night_s", "start", "total_s"]
    );

    // By its id, whichever list it is in.
    let (status, one) = call(
        &app,
        As::Page,
        Method::GET,
        &format!("/api/nights/{doze}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(one["kind"], if nap { "nap" } else { "night" });
    assert_eq!(one["end_unix"], doze_end);
    assert!(one["series"].is_object() && one["scores"].is_object());
}

/// Read Server-Sent Events from `path` until `enough` says so (or 5 s).
async fn events(
    app: &App,
    path: &str,
    mut enough: impl FnMut(&[(String, Value)]) -> bool,
) -> Vec<(String, Value)> {
    let req = Request::get(path)
        .header(header::COOKIE, format!("{SESSION_COOKIE}={SECRET}"))
        .body(Body::empty())
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "text/event-stream");
    let mut body = res.into_body();
    let mut text = String::new();
    let mut seen = Vec::new();
    let read = async {
        while !enough(&seen) {
            let Some(frame) = body.frame().await else {
                break;
            };
            if let Ok(data) = frame.unwrap().into_data() {
                text.push_str(&String::from_utf8_lossy(&data));
            }
            while let Some(end) = text.find("\n\n") {
                let block: String = text.drain(..end + 2).collect();
                let mut name = String::new();
                let mut data = String::new();
                for line in block.lines() {
                    if let Some(v) = line.strip_prefix("event: ") {
                        name = v.into();
                    } else if let Some(v) = line.strip_prefix("data: ") {
                        data = v.into();
                    }
                }
                if !name.is_empty() {
                    seen.push((name, serde_json::from_str(&data).unwrap()));
                }
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), read)
        .await
        .unwrap_or_else(|_| panic!("timed out; saw {seen:?}"));
    seen
}

#[tokio::test]
async fn live_heart_rate_without_a_ring_says_why() {
    let app = app();
    let seen = events(&app, "/api/live/hr", |s| {
        s.iter().any(|(_, v)| v["state"] == "failed")
    })
    .await;
    assert_eq!(
        seen[0],
        ("status".into(), json!({ "state": "idle", "message": null }))
    );
    assert_eq!(
        seen.last().unwrap().1,
        json!({ "state": "failed", "message": "no ring set up yet" })
    );
}

#[tokio::test]
async fn live_heart_rate_streams_beats_from_the_ring() {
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
    let ring = gen3_ring();
    // oura-link's captured live exchange: one 733 ms beat per burst.
    ring.on("2f03220203", &["2f03230200"]).on(
        "2f03260202",
        &["2f03270200", "2f0f280201020000dd1200000000420c7f"],
    );
    let _shell = FakeShell::attach(&app.relay, ring.clone());
    let seen = events(&app, "/api/live/hr", |s| s.iter().any(|(n, _)| n == "beat")).await;
    let states: Vec<&Value> = seen
        .iter()
        .filter(|(n, _)| n == "status")
        .map(|(_, v)| &v["state"])
        .collect();
    assert_eq!(states, ["idle", "connecting", "streaming"]);
    let beat = &seen.last().unwrap().1;
    assert_eq!(
        (beat["bpm"].clone(), beat["ibi_ms"].clone()),
        (json!(81), json!(733))
    );
    assert!(beat["unix_ms"].as_i64().unwrap() > 1_700_000_000_000);
    // The page went away: the stream ends and the ring is let go.
    let mut watch = app.relay.watch();
    tokio::time::timeout(
        Duration::from_secs(5),
        watch.wait_for(|s| s.ring == openring_engine::relay::LinkState::Disconnected),
    )
    .await
    .expect("the connection is closed")
    .unwrap();
    assert_eq!(ring.writes().last().map(String::as_str), Some("2f03260200"));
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
    assert_eq!(body["api_level"], 15);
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

    // A copy of the database to take away, served only under its own name.
    let (status, export) = call(&app, As::Page, Method::POST, "/api/data/export", None).await;
    assert_eq!(status, StatusCode::OK);
    let name = export["name"].as_str().unwrap().to_string();
    assert!(
        name.starts_with("openring-") && name.ends_with(".sqlite"),
        "{name}"
    );
    let req = Request::get(format!("/api/data/export/{name}"))
        .header(header::COOKIE, format!("{SESSION_COOKIE}={SECRET}"))
        .body(Body::empty())
        .unwrap();
    let (status, headers, body) = raw(&app, req).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers[header::CONTENT_DISPOSITION],
        format!("attachment; filename=\"{name}\"").as_str()
    );
    assert!(body.starts_with("SQLite format 3"));
    assert_eq!(
        headers[header::CONTENT_LENGTH].to_str().unwrap(),
        export["bytes"].to_string()
    );
    for path in [
        "/api/data/export/openring.sqlite",
        "/api/data/export/ring.key",
    ] {
        let (status, _) = call(&app, As::Page, Method::GET, path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }

    // The events behind that total, for the page that lists them.
    let (status, log) = call(&app, As::Page, Method::GET, "/api/events", None).await;
    assert_eq!(status, StatusCode::OK);
    let mut keys: Vec<_> = log.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["kinds", "recent", "total"]);
    let decoded = ring["events"]["decoded"].as_u64().unwrap();
    assert_eq!(log["total"].as_u64().unwrap(), decoded);
    let counted: u64 = log["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["count"].as_u64().unwrap())
        .sum();
    assert_eq!(counted, decoded);
    assert_eq!(log["recent"].as_array().unwrap().len() as u64, decoded);
    for e in log["recent"].as_array().unwrap() {
        let mut keys: Vec<_> = e.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["data", "name", "tag", "unix"]);
    }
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

/// The first screen's reset: the shell's alone, and it needs a ring to tell.
#[tokio::test]
async fn the_shell_resets_a_ring_that_will_not_pair() {
    let app = app();
    let reset = |who| call(&app, who, Method::POST, "/_engine/factory-reset", None);
    assert_eq!(reset(As::Page).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        reset(As::Shell).await,
        (
            StatusCode::BAD_REQUEST,
            json!({ "error": "no ring set up yet" })
        )
    );
    call(
        &app,
        As::Shell,
        Method::PUT,
        "/_engine/ring",
        Some(json!({ "address": "AA" })),
    )
    .await;
    let (status, body) = reset(As::Shell).await;
    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "no shell to reach the ring: {body}"
    );

    let ring = gen3_ring();
    let _shell = FakeShell::attach(&app.relay, ring.clone());
    assert_eq!(
        reset(As::Shell).await,
        (StatusCode::OK, json!({ "authenticated": false })),
        "the key was lost: sent without it"
    );
    assert!(ring.writes().contains(&"1a00".to_string()));
}

async fn set_up_ring(app: &App) {
    call(
        app,
        As::Shell,
        Method::PUT,
        "/_engine/ring",
        Some(json!({ "address": "AA" })),
    )
    .await;
    call(
        app,
        As::Shell,
        Method::PUT,
        "/_engine/key",
        Some(json!({ "key": "4431967d8bacc2659743142b68391d9a" })),
    )
    .await;
}

async fn sync_to_end(app: &App) {
    let (status, _) = call(app, As::Page, Method::POST, "/api/ring/sync", None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    for _ in 0..200 {
        let sync = call(app, As::Page, Method::GET, "/api/ring/sync", None)
            .await
            .1;
        if sync["state"] != "running" {
            assert_eq!(sync["state"], "succeeded", "{sync}");
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the sync didn't end");
}

#[tokio::test]
async fn activity_says_what_it_has_and_steps_are_estimates() {
    let app = app();
    let (status, body) = call(&app, As::Page, Method::GET, "/api/activity", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "bin_seconds": 0, "buckets": [], "sessions": [], "weight_kg": null,
            "weight_source": null, "phone_kcal": [],
            "steps": { "estimated": true, "sources": [], "hours": [], "stored_events": 0 },
            "undated": 0
        })
    );
    let (status, _) = call(&app, As::Stranger, Method::GET, "/api/activity", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_phones_steps_are_the_shells_to_send_and_join_activity() {
    let app = app();
    let hours = json!({ "hours": [
        { "start": 1_764_630_000, "steps": 1200 },
        { "start": 1_764_630_000 + 3600, "steps": 40 }
    ]});
    let path = "/_engine/phone-steps";
    let (status, _) = call(&app, As::Page, Method::PUT, path, Some(hours.clone())).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "the page can't write them"
    );
    let (status, body) = call(&app, As::Shell, Method::PUT, path, Some(hours)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let (_, body) = call(&app, As::Page, Method::GET, "/api/activity", None).await;
    let steps = &body["steps"];
    assert_eq!(steps["sources"], json!(["phone"]));
    assert_eq!(
        steps["hours"][0],
        json!({ "start": 1_764_630_000,
                "motion": null, "met": null, "phone": 1200, "steps": 1200,
                "distance_m": 914.0, "distance_measured": false })
    );
    assert_eq!(steps["hours"].as_array().unwrap().len(), 2);

    let bad = json!({ "hours": [{ "start": 1_764_630_001, "steps": 5 }] });
    let (status, _) = call(&app, As::Shell, Method::PUT, path, Some(bad)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "not the start of an hour");
    let (status, _) = call(&app, As::Shell, Method::PUT, path, Some(json!({}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = call(&app, As::Shell, Method::DELETE, path, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = call(&app, As::Page, Method::GET, "/api/activity", None).await;
    assert_eq!(body["steps"]["hours"], json!([]), "forgotten");
}

#[tokio::test]
async fn health_connect_joins_activity_and_body() {
    let app = app();
    let h = 1_764_630_000;
    let update = json!({
        "from": h - 86_400, "to": h + 86_400,
        "workouts": [{ "start": h, "end": h + 1800, "kind": "strength_training", "title": "Legs" }],
        "weights": [{ "time": h - 3600, "kg": 72.5 }],
        "distance": [{ "start": h, "value": 2500.0 }],
        "active_kcal": [{ "start": h, "value": 180.0 }]
    });
    let path = "/_engine/health";
    let (status, _) = call(&app, As::Page, Method::PUT, path, Some(update.clone())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "the page can't write it");
    let (status, body) = call(&app, As::Shell, Method::PUT, path, Some(update)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let (_, a) = call(&app, As::Page, Method::GET, "/api/activity", None).await;
    assert_eq!(a["weight_kg"], json!(72.5));
    assert_eq!(a["weight_source"], json!("health"));
    assert_eq!(a["phone_kcal"], json!([{ "start": h, "kcal": 180.0 }]));
    let w = &a["sessions"][0];
    assert_eq!(
        (&w["source"], &w["kind"], &w["title"], &w["looks_like"]),
        (
            &json!("health"),
            &json!("strength_training"),
            &json!("Legs"),
            &json!("other")
        )
    );
    assert_eq!(a["steps"]["hours"][0]["distance_m"], json!(2500.0));
    assert_eq!(a["steps"]["hours"][0]["distance_measured"], json!(true));

    let (status, b) = call(&app, As::Page, Method::GET, "/api/body", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        b,
        json!({ "weights": [{ "time": h - 3600, "kg": 72.5 }], "ring_weight": null })
    );

    let bad = json!({ "from": h, "to": h + 1, "weights": [{ "time": h, "kg": 2.0 }] });
    let (status, _) = call(&app, As::Shell, Method::PUT, path, Some(bad)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = call(&app, As::Shell, Method::DELETE, path, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, a) = call(&app, As::Page, Method::GET, "/api/activity", None).await;
    assert_eq!(a["sessions"], json!([]), "forgotten");
}

#[tokio::test]
async fn stress_says_what_it_needs() {
    let app = app();
    let (status, v) = call(&app, As::Page, Method::GET, "/api/stress", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        v,
        json!({
            "days": [], "resilience": null, "baseline": null,
            "missing": "no_daytime_hr", "slots": 0, "slots_needed": 24
        })
    );
    let (status, _) = call(&app, As::Stranger, Method::GET, "/api/stress", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn vo2max_from_a_watch_or_not_yet() {
    let app = app();
    let (status, v) = call(&app, As::Page, Method::GET, "/api/vo2max", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        v,
        json!({
            "current": null, "estimate": null, "estimates": [], "measured": [],
            "typical": null, "level": null, "missing": "age"
        })
    );
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let update = json!({ "from": now - 86_400, "to": now + 1, "vo2max": [{ "time": now - 60, "value": 44.5 }] });
    let (status, body) = call(
        &app,
        As::Shell,
        Method::PUT,
        "/_engine/health",
        Some(update),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (_, v) = call(&app, As::Page, Method::GET, "/api/vo2max", None).await;
    assert_eq!(
        v["current"],
        json!({ "value": 44.5, "source": "measured", "time": now - 60 })
    );
    assert_eq!(v["measured"], json!([{ "time": now - 60, "value": 44.5 }]));
}

#[tokio::test]
async fn measurements_are_read_switched_and_remembered() {
    let app = app();
    let (status, cached) = call(&app, As::Page, Method::GET, "/api/ring/features", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        cached,
        json!({ "read_unix": null, "features": [] }),
        "never read: nothing to show"
    );

    let (status, body) = call(
        &app,
        As::Page,
        Method::POST,
        "/api/ring/features/read",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    set_up_ring(&app).await;
    let ring = gen3_ring();
    ring.on("2f022002", &["2f0621020100000000"])
        .on("2f022004", &["2f0621040000000000"])
        .on("2f03220401", &["2f03230400"]);
    let _shell = FakeShell::attach(&app.relay, ring.clone());

    let (status, read) = call(
        &app,
        As::Page,
        Method::POST,
        "/api/ring/features/read",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert!(read["read_unix"].is_i64());
    let daytime = read["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == 2)
        .unwrap();
    assert_eq!(daytime["on"], true);
    assert_eq!(daytime["mode"], 1);
    assert!(daytime["name"].is_string());

    let (status, _) = call(
        &app,
        As::Page,
        Method::PATCH,
        "/api/ring/features",
        Some(json!({ "changes": [{ "id": 1, "on": true }] })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "only capture features");
    let (status, _) = call(
        &app,
        As::Page,
        Method::PATCH,
        "/api/ring/features",
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, after) = call(
        &app,
        As::Page,
        Method::PATCH,
        "/api/ring/features",
        Some(json!({ "changes": [{ "id": 4, "on": true }] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert!(ring.writes().contains(&"2f03220401".to_string()));

    let cached = call(&app, As::Page, Method::GET, "/api/ring/features", None)
        .await
        .1;
    assert_eq!(cached, after, "the last read is kept");
}

#[tokio::test]
async fn a_factory_reset_needs_the_serial_typed_back() {
    let app = app();
    set_up_ring(&app).await;
    let ring = gen3_ring();
    let _shell = FakeShell::attach(&app.relay, ring.clone());
    let reset = |confirm: &str| {
        call(
            &app,
            As::Page,
            Method::POST,
            "/api/ring/factory-reset",
            Some(json!({ "confirm": confirm })),
        )
    };
    let (status, body) = reset("RNGTEST1").await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "no serial known before a sync: {body}"
    );

    sync_to_end(&app).await;
    let (status, body) = reset("yes").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("RNGTEST1"));
    assert!(!ring.writes().contains(&"1a00".to_string()));

    let (status, body) = reset("est1").await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert!(ring.writes().contains(&"1a00".to_string()));
}

#[tokio::test]
async fn stored_events_decode_again_on_request() {
    let app = app();
    let (status, _) = call(&app, As::Page, Method::POST, "/api/data/redecode", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "nothing stored yet");

    set_up_ring(&app).await;
    let _shell = FakeShell::attach(&app.relay, gen3_ring());
    sync_to_end(&app).await;
    let (status, body) = call(&app, As::Page, Method::POST, "/api/data/redecode", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"], 2);
    assert!(body["decoded"].is_u64());
}

/// An export, sent to another install: its records arrive, once.
#[tokio::test]
async fn an_export_restores_another_install() {
    let old = app();
    set_up_ring(&old).await;
    let _shell = FakeShell::attach(&old.relay, gen3_ring());
    sync_to_end(&old).await;
    let (_, export) = call(&old, As::Page, Method::POST, "/api/data/export", None).await;
    let file = old
        ._dir
        .path()
        .join("exports")
        .join(export["name"].as_str().unwrap());
    let bytes = std::fs::read(file).unwrap();
    let (_, was) = call(&old, As::Page, Method::GET, "/api/ring", None).await;

    let new = app();
    let import = |app: &App, body: Vec<u8>| {
        let req = Request::post("/api/data/import")
            .header(header::COOKIE, format!("{SESSION_COOKIE}={SECRET}"))
            .body(Body::from(body))
            .unwrap();
        let router = app.router.clone();
        async move {
            let res = router.oneshot(req).await.unwrap();
            let status = res.status();
            let bytes = res.into_body().collect().await.unwrap().to_bytes();
            (status, serde_json::from_slice::<Value>(&bytes).unwrap())
        }
    };
    let (status, body) = import(&new, b"not a database".to_vec()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .starts_with("that file isn't an Open Ring database export"),
        "{body}"
    );
    let (_, ring) = call(&new, As::Page, Method::GET, "/api/ring", None).await;
    assert_eq!(ring["events"]["total"], 0, "nothing came of it");

    let (status, body) = import(&new, bytes.clone()).await;
    assert_eq!(
        (status, body),
        (StatusCode::OK, json!({ "added": 2, "events": 2 }))
    );
    let (_, ring) = call(&new, As::Page, Method::GET, "/api/ring", None).await;
    assert_eq!(ring["events"], was["events"]);
    assert_eq!(ring["device"]["serial"], was["device"]["serial"]);
    assert_eq!(ring["battery"], was["battery"]);
    // The ring's setup and key are not the database's: still the shell's to give.
    assert_eq!(ring["configured"], false);
    assert_eq!(ring["has_key"], false);
    // The next sync asks the ring for everything, not from the old cursor.
    assert_eq!(ring["device"]["cursor"], 0);

    let (status, body) = import(&new, bytes).await;
    assert_eq!(
        (status, body),
        (StatusCode::OK, json!({ "added": 0, "events": 2 }))
    );
    // Nothing of an upload stays behind.
    let left = std::fs::read_dir(new._dir.path().join("imports"))
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(left, 0);

    // A stranger's upload is never read.
    let req = Request::post("/api/data/import")
        .body(Body::from("x"))
        .unwrap();
    let (status, _, _) = raw(&new, req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// Oura's account export, uploaded: its nights are served beside the ring's,
/// the same file twice adds nothing, and forgetting it takes them away.
#[tokio::test]
async fn ouras_export_adds_its_nights_and_is_forgotten_on_request() {
    use std::io::Write;
    let app = app();
    let upload = |body: Vec<u8>| {
        let req = Request::post("/api/data/oura")
            .header(header::COOKIE, format!("{SESSION_COOKIE}={SECRET}"))
            .body(Body::from(body))
            .unwrap();
        let router = app.router.clone();
        async move {
            let res = router.oneshot(req).await.unwrap();
            let status = res.status();
            let bytes = res.into_body().collect().await.unwrap().to_bytes();
            (status, serde_json::from_slice::<Value>(&bytes).unwrap())
        }
    };
    const T0: i64 = 1_764_630_000;
    let none = json!({ "sleeps": 0, "days": 0, "first": null, "last": null });
    let (status, body) = call(&app, As::Page, Method::GET, "/api/data/oura", None).await;
    assert_eq!((status, body), (StatusCode::OK, none.clone()));

    let (status, body) = upload(b"not an export".to_vec()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .starts_with("that file isn't an Oura data export"),
        "{body}"
    );

    // Oura's zip: a night from 23:00 UTC on 1 Dec 2025, and that day's scores.
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    let phases = format!("4{}{}{}4", "2".repeat(46), "1".repeat(24), "3".repeat(24));
    let files = [
        (
            "App Data/sleepmodel.csv",
            format!(
                "id;bedtime_start;bedtime_end;day;lowest_heart_rate;average_hrv;total_sleep_duration;efficiency;sleep_phase_5_min;heart_rate;type\n\
                 x;2025-12-02T00:00:00+01:00;2025-12-02T08:00:00+01:00;2025-12-02;47;61;28200;98;{phases};\
                 \"{{\"\"interval\"\": 300.0, \"\"items\"\": [null, 55.0, 48.0], \"\"timestamp\"\": \"\"2025-12-02T00:00:00+01:00\"\"}}\";long_sleep\n"
            ),
        ),
        (
            "App Data/dailysleep.csv",
            "id;contributors;day;score\na;\"{\"\"deep_sleep\"\": 90}\";2025-12-02;84\n".to_string(),
        ),
        (
            "App Data/dailyreadiness.csv",
            "id;contributors;day;score;temperature_deviation\na;{};2025-12-02;88;-0.12\n".to_string(),
        ),
    ];
    for (name, text) in &files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();

    let kept = json!({ "sleeps": 1, "days": 1, "first": "2025-12-02", "last": "2025-12-02" });
    let (status, body) = upload(bytes.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut added = kept.clone();
    added["added_sleeps"] = json!(1);
    added["added_days"] = json!(1);
    assert_eq!(body, added);
    let (status, body) = upload(bytes).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (&body["added_sleeps"], &body["added_days"]),
        (&json!(0), &json!(0))
    );
    let (_, body) = call(&app, As::Page, Method::GET, "/api/data/oura", None).await;
    assert_eq!(body, kept);
    let left = std::fs::read_dir(app._dir.path().join("imports"))
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(left, 0, "nothing of an upload stays behind");

    // The night is served, before any ring was ever synced.
    let (status, body) = call(&app, As::Page, Method::GET, "/api/nights", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let night = &body["nights"][0];
    assert_eq!(
        (&night["id"], &night["source"], &night["stages_source"]),
        (&json!(T0), &json!("oura"), &json!("oura"))
    );
    assert_eq!(night["total_sleep_s"], 28_200);
    assert_eq!(night["temperature_deviation"], -0.12);
    assert_eq!(body["available"]["stages"], "oura");
    let (status, body) = call(
        &app,
        As::Page,
        Method::GET,
        &format!("/api/nights/{T0}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["oura"],
        json!({
            "sleep_score": 84, "readiness_score": 88, "total_sleep_s": 28_200,
            "efficiency": 0.98, "deep_s": null, "light_s": null, "rem_s": null, "awake_s": null,
            "hr_lowest": 47.0, "hr_average": null, "hrv_average": 61.0,
            "temperature_deviation": -0.12, "spo2_average": null
        })
    );
    assert_eq!(body["stages"]["source"], "oura");
    assert_eq!(
        body["series"]["hr"]["points"],
        json!([[T0 + 300, 55.0], [T0 + 600, 48.0]])
    );
    assert!(
        body["sleep_score"].is_u64(),
        "Open Ring's own, from Oura's stages"
    );

    // Forgotten on request, and only by the owner.
    let req = Request::delete("/api/data/oura")
        .body(Body::empty())
        .unwrap();
    let (status, _, _) = raw(&app, req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&app, As::Page, Method::DELETE, "/api/data/oura", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = call(&app, As::Page, Method::GET, "/api/data/oura", None).await;
    assert_eq!(body, none);
    let (_, body) = call(&app, As::Page, Method::GET, "/api/nights", None).await;
    assert_eq!(body["nights"], json!([]));
}
