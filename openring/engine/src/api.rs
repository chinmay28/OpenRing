//! The engine's HTTP API. Handlers only: every decision is in [`Engine`].
//!
//! `/api/*` is for the web client (and the shell); `/_engine/*` for the shell
//! alone (see [`crate::gate`]). Errors are `{"error": "…"}`. The shapes are
//! pinned by `tests/api.rs`; the web client will be compiled against them.
//!
//! | route | |
//! |---|---|
//! | `GET /api/health` | version, upstream commit, API level |
//! | `GET /api/ring` | what is known about the ring; never touches it |
//! | `POST /api/ring/sync` | start a sync: 202, or 409 while one runs |
//! | `GET /api/ring/sync` | the sync job's status |
//! | `GET /_engine/status` | health plus the relay's state |
//! | `GET`/`PUT /_engine/ring` | which ring to connect to |
//! | `PUT`/`DELETE /_engine/key` | the ring's auth key; never read back |
//! | `POST /_engine/pair` | install a key on a factory-reset ring: 200, 400 without a ring, 409 while busy, 502 if the ring refuses |
//! | `GET /_engine/link` | WebSocket: the BLE relay (relay engines only) |

use axum::body::Bytes;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::data::{parse_key, RingConfig};
use crate::engine::Engine;
use crate::gate::{Caller, Gate};
use crate::pair::PairError;
use crate::relay::Relay;
use crate::version;

#[derive(Clone)]
struct AppState {
    engine: Engine,
    gate: Gate,
}

pub fn router(engine: Engine, gate: Gate) -> Router {
    let state = AppState { engine, gate };
    Router::new()
        .route("/api/health", get(health))
        .route("/api/ring", get(ring))
        .route("/api/ring/sync", get(sync_status).post(start_sync))
        .route("/_engine/status", get(engine_status))
        .route("/_engine/ring", get(get_ring).put(put_ring))
        .route("/_engine/key", put(put_key).delete(delete_key))
        .route("/_engine/pair", post(pair))
        .route("/_engine/link", get(link))
        .fallback(|| async { error(StatusCode::NOT_FOUND, "not found") })
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

async fn guard(State(s): State<AppState>, req: Request, next: Next) -> Response {
    let caller = s.gate.caller(req.headers());
    let allowed = match caller {
        Caller::Shell => true,
        Caller::Page => !req.uri().path().starts_with("/_engine"),
        Caller::Stranger => false,
    };
    if allowed {
        next.run(req).await
    } else {
        error(StatusCode::UNAUTHORIZED, "not allowed")
    }
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

fn internal(e: impl std::fmt::Display) -> Response {
    tracing::error!("{e}");
    error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

#[derive(Serialize)]
struct Health {
    version: &'static str,
    upstream_rev: &'static str,
    api_level: u32,
}

const HEALTH: Health = Health {
    version: version::VERSION,
    upstream_rev: version::UPSTREAM_REV,
    api_level: version::API_LEVEL,
};

async fn health() -> Json<Health> {
    Json(HEALTH)
}

async fn ring(State(s): State<AppState>) -> Response {
    match s.engine.ring_summary() {
        Ok(summary) => Json(summary).into_response(),
        Err(e) => internal(e),
    }
}

async fn sync_status(State(s): State<AppState>) -> Response {
    Json(s.engine.sync_status()).into_response()
}

async fn start_sync(State(s): State<AppState>) -> Response {
    match s.engine.start_sync() {
        Ok(_) => (StatusCode::ACCEPTED, Json(s.engine.sync_status())).into_response(),
        Err(_) => error(StatusCode::CONFLICT, "a sync is already running"),
    }
}

async fn engine_status(State(s): State<AppState>) -> Response {
    Json(json!({ "health": HEALTH, "link": s.engine.link_status() })).into_response()
}

async fn get_ring(State(s): State<AppState>) -> Response {
    match s.engine.data().ring() {
        Ok(ring) => Json(ring).into_response(),
        Err(e) => internal(e),
    }
}

async fn put_ring(State(s): State<AppState>, body: Bytes) -> Response {
    let Some(ring) = parse_body::<RingConfig>(&body) else {
        return error(
            StatusCode::BAD_REQUEST,
            "expected {\"address\": …, \"name\": …}",
        );
    };
    if let Err(msg) = ring.validate() {
        return error(StatusCode::BAD_REQUEST, msg);
    }
    match s.engine.data().save_ring(&ring) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => internal(e),
    }
}

/// Bodies are parsed here rather than by axum's `Json`, so a bad one gets the
/// API's `{"error": …}` like every other failure.
fn parse_body<T: serde::de::DeserializeOwned>(body: &[u8]) -> Option<T> {
    serde_json::from_slice(body).ok()
}

#[derive(Deserialize)]
struct KeyBody {
    key: String,
}

async fn put_key(State(s): State<AppState>, body: Bytes) -> Response {
    let Some(KeyBody { key }) = parse_body(&body) else {
        return error(
            StatusCode::BAD_REQUEST,
            "expected {\"key\": \"<32 hex digits>\"}",
        );
    };
    let key = match parse_key(&key) {
        Ok(k) => k,
        Err(msg) => return error(StatusCode::BAD_REQUEST, msg),
    };
    match s.engine.data().save_key(&key) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => internal(e),
    }
}

async fn pair(State(s): State<AppState>) -> Response {
    match s.engine.pair().await {
        Ok(report) => Json(report).into_response(),
        Err(e @ PairError::NoRing) => error(StatusCode::BAD_REQUEST, e.to_string()),
        Err(e @ PairError::Busy) => error(StatusCode::CONFLICT, e.to_string()),
        Err(e @ PairError::Link(_)) => error(StatusCode::BAD_GATEWAY, e.to_string()),
        Err(e @ PairError::Save(_)) => internal(e),
    }
}

async fn delete_key(State(s): State<AppState>) -> Response {
    match s.engine.data().delete_key() {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => internal(e),
    }
}

async fn link(
    State(s): State<AppState>,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let Some(relay) = s.engine.relay().cloned() else {
        return error(
            StatusCode::NOT_FOUND,
            "this engine reaches the ring itself; there is no relay",
        );
    };
    let Ok(ws) = ws else {
        return error(StatusCode::BAD_REQUEST, "the relay is a WebSocket");
    };
    ws.on_upgrade(move |socket| relay_socket(socket, relay))
}

/// Close codes the shell can act on.
const CLOSE_REPLACED: u16 = 4000;
const CLOSE_PROTOCOL: u16 = 4001;

async fn relay_socket(mut socket: WebSocket, relay: Relay) {
    let mut session = relay.attach();
    let closing = loop {
        tokio::select! {
            out = session.next() => match out {
                Some(msg) => {
                    if socket.send(Message::Binary(msg.encode().into())).await.is_err() {
                        break None;
                    }
                }
                None => break Some((CLOSE_REPLACED, "replaced by a newer shell".to_string())),
            },
            inc = socket.recv() => match inc {
                Some(Ok(Message::Binary(frame))) => {
                    if let Err(e) = session.deliver_bytes(&frame) {
                        break Some((CLOSE_PROTOCOL, e.to_string()));
                    }
                }
                Some(Ok(Message::Text(_))) => break Some((CLOSE_PROTOCOL, "the relay speaks binary".into())),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break None,
            },
        }
    };
    if let Some((code, reason)) = closing {
        tracing::info!("relay: closing the shell's socket: {reason}");
        let _ = socket
            .send(Message::Close(Some(CloseFrame {
                code,
                reason: reason.into(),
            })))
            .await;
    }
    // Dropping the session detaches the shell (if it is still the current one).
}

/// Serve the API on `listener` until the process ends.
pub async fn serve(
    listener: tokio::net::TcpListener,
    engine: Engine,
    gate: Gate,
) -> std::io::Result<()> {
    axum::serve(listener, router(engine, gate)).await
}
