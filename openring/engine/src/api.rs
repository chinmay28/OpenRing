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
//! | `GET /api/nights` | every dated night's summary, oldest first; the daytime naps' apart (`naps`), sleep by the day (`days`), and what data exists |
//! | `GET /api/nights/{id}` | one night, or nap, with its stages and series: 404 if unknown |
//! | `GET /api/events` | the ring's events: the total, counts by kind, the newest 100 (newest first), each dated when the clock can |
//! | `GET /api/activity` | activity by the quarter hour, workouts (newest first), and steps by the hour: each estimate (ring motion, ring MET, the phone) and their mean |
//! | `GET /api/ring/features` | the measurements as last read from the ring (`read_unix` null before the first read); never touches it |
//! | `POST /api/ring/features/read` | read them from the ring: 200, 400 without a ring or key, 409 while busy, 502 if the ring fails |
//! | `PATCH /api/ring/features` | switch measurements (`{"changes": [{"id", "on"}]}`) and read them back; statuses as the read, 400 for anything but a capture feature |
//! | `POST /api/ring/factory-reset` | wipe the ring (`{"confirm": serial or its last four}`): 204, 400 unless confirmed, 409, 502 |
//! | `POST /api/data/redecode` | decode stored events again: 200 `{decoded, total}`, 400 before the first sync, 409 while the ring is busy |
//! | `POST /api/data/export` | copy the database for the owner: 200 `{name, bytes}`, 404 before the first sync |
//! | `GET /api/data/export/{name}` | that copy, as a download: 404 unless it is the current export |
//! | `POST /api/data/import` | an export, as the body: its records added to the database. 200 `{added, events}`, 400 if it isn't one, 409 while the ring is busy, 413 over `import::MAX_BYTES` |
//! | `POST /api/data/oura` | Oura's account data export, as the body (its zip, or one CSV file of it): its nights and daily scores kept beside the ring's records. 200 `{added_sleeps, added_days, sleeps, days, first, last}`, 400 if it isn't one, 413 over `import::MAX_BYTES` |
//! | `GET /api/data/oura` | what is kept of them: `{sleeps, days, first, last}` |
//! | `DELETE /api/data/oura` | forget them: 204 |
//! | `GET /api/live/hr` | Server-Sent Events: `status`, then `beat`s; the stream stops when the last listener leaves |
//! | `GET /api/homeapi` | the HomeAPI copy: settings (password redacted) and the last push |
//! | `PUT /api/homeapi` | copy to a HomeAPI (`url`, `category`, `every_minutes`, `backup_key`): 200 with its version, 400 if invalid, 502 if it doesn't answer as a HomeAPI |
//! | `DELETE /api/homeapi` | stop copying: 204 |
//! | `POST /api/homeapi/push` | copy what changed now: 200, 400 when not set up, 409 while one runs, 502 if HomeAPI fails |
//! | `POST /_engine/restore` | set the ring up from a HomeAPI's copy (same body as the PUT): 200 `{"key_restored"}`, 404 if it holds none |
//! | `GET /_login?token=` | a desktop browser's way in: sets the page's cookie, 303 to `/`; the only path open without the secret |
//! | `GET` anything else | the web client ([`crate::web`]) |
//! | `GET /_engine/status` | health plus the relay's state |
//! | `POST /_engine/factory-reset` | tell the configured ring to reset to factory settings (the first screen; the shell confirms): 200 `{"authenticated"}`, 400 without a ring, 409 while busy, 502 if it can't be reached |
//! | `GET`/`PUT /_engine/ring` | which ring to connect to |
//! | `PUT`/`DELETE /_engine/key` | the ring's auth key; never read back |
//! | `POST /_engine/pair` | install a key on a factory-reset ring: 200, 400 without a ring, 409 while busy, 502 if the ring refuses |
//! | `GET /api/body` | weights: Health Connect's measurements, and the ring profile's |
//! | `GET /api/stress` | daytime stress and recovery by day (15-minute slots), resilience over 14 days |
//! | `GET /api/vo2max` | VO2 max: the current value (measured or estimated), the estimate night by night, measurements |
//! | `PUT`/`DELETE /_engine/health` | Health Connect's workouts, weights, distance and active calories for a span (`{"from","to",…}`; a kind left out is kept): 204, 400 if one is wrong |
//! | `PUT`/`DELETE /_engine/phone-steps` | the phone's step count by the hour (Health Connect), `{"hours":[{"start","steps"}]}`: 204, 400 for an hour that isn't one; DELETE forgets it |
//! | `GET /_engine/link` | WebSocket: the BLE relay (relay engines only) |

use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::data::{parse_key, RingConfig};
use crate::engine::{Engine, HomeApiError, PhoneStepsError, RingOpError};
use crate::gate::{Caller, Gate, SESSION_COOKIE};
use crate::homeapi::{self, RestoreError};
use crate::live::LiveEvent;
use crate::nights::{Available, Summary};
use crate::pair::PairError;
use crate::relay::Relay;
use crate::ringops::Change;
use crate::version;
use crate::web;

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
        .route("/api/nights", get(nights))
        .route("/api/nights/{id}", get(night))
        .route("/api/events", get(events))
        .route("/api/activity", get(activity))
        .route("/api/body", get(body))
        .route("/api/vo2max", get(vo2max))
        .route("/api/stress", get(stress))
        .route("/api/ring/features", get(features).patch(set_features))
        .route("/api/ring/features/read", post(read_features))
        .route("/api/ring/factory-reset", post(factory_reset))
        .route("/api/data/redecode", post(redecode))
        .route("/api/data/export", post(export))
        .route("/api/data/export/{name}", get(export_file))
        .route("/api/data/import", post(import))
        .route(
            "/api/data/oura",
            get(oura_status).post(import_oura).delete(clear_oura),
        )
        .route("/api/live/hr", get(live_hr))
        .route(
            "/api/homeapi",
            get(homeapi_status).put(set_homeapi).delete(clear_homeapi),
        )
        .route("/api/homeapi/push", post(push_homeapi))
        .route("/_engine/restore", post(restore))
        .route("/_login", get(login))
        .route("/_engine/status", get(engine_status))
        .route("/_engine/ring", get(get_ring).put(put_ring))
        .route("/_engine/key", put(put_key).delete(delete_key))
        .route("/_engine/pair", post(pair))
        .route("/_engine/factory-reset", post(reset_ring))
        .route("/_engine/health", put(put_health).delete(delete_health))
        .route(
            "/_engine/phone-steps",
            put(put_phone_steps).delete(delete_phone_steps),
        )
        .route("/_engine/link", get(link))
        .fallback(fallback)
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

async fn guard(State(s): State<AppState>, req: Request, next: Next) -> Response {
    let caller = s.gate.caller(req.headers());
    let allowed = match caller {
        _ if req.uri().path() == "/_login" => true,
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

#[derive(Serialize)]
struct NightList<'a> {
    nights: Vec<&'a Summary>,
    naps: Vec<&'a Summary>,
    days: &'a [crate::naps::Day],
    undated_nights: usize,
    available: &'a Available,
}

async fn nights(State(s): State<AppState>) -> Response {
    match s.engine.nights().await {
        Ok(t) => Json(NightList {
            nights: t.nights.iter().map(|n| &n.summary).collect(),
            naps: t.naps.iter().map(|n| &n.summary).collect(),
            days: &t.days,
            undated_nights: t.undated_nights,
            available: &t.available,
        })
        .into_response(),
        Err(e) => internal(e),
    }
}

async fn events(State(s): State<AppState>) -> Response {
    match s.engine.events().await {
        Ok(log) => Json(&*log).into_response(),
        Err(e) => internal(e),
    }
}

async fn activity(State(s): State<AppState>) -> Response {
    match s.engine.activity().await {
        Ok(a) => Json(a).into_response(),
        Err(e) => internal(e),
    }
}

async fn vo2max(State(s): State<AppState>) -> Response {
    match s.engine.vo2max().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn stress(State(s): State<AppState>) -> Response {
    match s.engine.stress().await {
        Ok(v) => Json(&*v).into_response(),
        Err(e) => internal(e),
    }
}

async fn body(State(s): State<AppState>) -> Response {
    match s.engine.body().await {
        Ok(b) => Json(b).into_response(),
        Err(e) => internal(e),
    }
}

fn ring_op_error(e: RingOpError) -> Response {
    match e {
        RingOpError::NoRing | RingOpError::NoKey | RingOpError::Invalid(_) => {
            error(StatusCode::BAD_REQUEST, e.to_string())
        }
        RingOpError::Busy => error(StatusCode::CONFLICT, e.to_string()),
        RingOpError::Link(_) => error(StatusCode::BAD_GATEWAY, e.to_string()),
        RingOpError::Io(_) | RingOpError::Engine(_) => internal(e),
    }
}

async fn features(State(s): State<AppState>) -> Response {
    match s.engine.cached_features() {
        Ok(f) => Json(f).into_response(),
        Err(e) => internal(e),
    }
}

async fn read_features(State(s): State<AppState>) -> Response {
    match s.engine.read_features().await {
        Ok(f) => Json(f).into_response(),
        Err(e) => ring_op_error(e),
    }
}

#[derive(Deserialize)]
struct FeatureChanges {
    changes: Vec<Change>,
}

async fn set_features(State(s): State<AppState>, body: Bytes) -> Response {
    let Ok(req) = serde_json::from_slice::<FeatureChanges>(&body) else {
        return error(
            StatusCode::BAD_REQUEST,
            "expected {\"changes\": [{\"id\": …, \"on\": …}]}",
        );
    };
    match s.engine.set_features(&req.changes).await {
        Ok(f) => Json(f).into_response(),
        Err(e) => ring_op_error(e),
    }
}

#[derive(Deserialize)]
struct ResetRequest {
    confirm: String,
}

async fn factory_reset(State(s): State<AppState>, body: Bytes) -> Response {
    let Ok(req) = serde_json::from_slice::<ResetRequest>(&body) else {
        return error(
            StatusCode::BAD_REQUEST,
            "expected {\"confirm\": \"<the ring's serial>\"}",
        );
    };
    match s.engine.factory_reset(&req.confirm).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => ring_op_error(e),
    }
}

async fn redecode(State(s): State<AppState>) -> Response {
    match s.engine.redecode().await {
        Ok((decoded, total)) => Json(json!({ "decoded": decoded, "total": total })).into_response(),
        Err(e) => ring_op_error(e),
    }
}

async fn export(State(s): State<AppState>) -> Response {
    match s.engine.export_database().await {
        Ok(Some(e)) => Json(e).into_response(),
        Ok(None) => error(
            StatusCode::NOT_FOUND,
            "nothing to export yet: sync the ring first",
        ),
        Err(e) => internal(e),
    }
}

async fn export_file(State(s): State<AppState>, Path(name): Path<String>) -> Response {
    let Some(path) = s.engine.export_file(&name) else {
        return error(StatusCode::NOT_FOUND, "no such export");
    };
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "application/vnd.sqlite3".to_string()),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{name}\""),
                ),
                (header::CACHE_CONTROL, "no-store".to_string()),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => error(StatusCode::NOT_FOUND, "no such export"),
    }
}

/// An export, sent back: straight to a file (it may be far larger than
/// memory should hold), then merged.
async fn import(State(s): State<AppState>, req: Request) -> Response {
    let upload = match s.engine.import_upload() {
        Ok(p) => p,
        Err(e) => return internal(e),
    };
    if let Err(refused) = receive(req, &upload).await {
        crate::import::discard(&upload);
        return refused;
    }
    match s.engine.import_database(upload).await {
        Ok(report) => Json(report).into_response(),
        Err(e) => ring_op_error(e),
    }
}

/// Oura's data export, sent as it is: to a file, then read and kept.
async fn import_oura(State(s): State<AppState>, req: Request) -> Response {
    let upload = match s.engine.import_upload() {
        Ok(p) => p,
        Err(e) => return internal(e),
    };
    if let Err(refused) = receive(req, &upload).await {
        crate::import::discard(&upload);
        return refused;
    }
    match s.engine.import_oura(upload).await {
        Ok(report) => Json(report).into_response(),
        Err(e) => ring_op_error(e),
    }
}

async fn oura_status(State(s): State<AppState>) -> Response {
    Json(s.engine.oura_status()).into_response()
}

async fn clear_oura(State(s): State<AppState>) -> Response {
    match s.engine.clear_oura() {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => internal(e),
    }
}

/// Write a request's body to `path` (owner-only), up to `import::MAX_BYTES`.
async fn receive(req: Request, path: &std::path::Path) -> Result<(), Response> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path).await.map_err(internal)?;
    let mut body = req.into_body().into_data_stream();
    let mut bytes = 0u64;
    while let Some(chunk) = body.next().await {
        let chunk =
            chunk.map_err(|_| error(StatusCode::BAD_REQUEST, "the upload was cut short"))?;
        bytes += chunk.len() as u64;
        if bytes > crate::import::MAX_BYTES {
            return Err(error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "that file is too large to be an export",
            ));
        }
        file.write_all(&chunk).await.map_err(internal)?;
    }
    file.flush().await.map_err(internal)?;
    Ok(())
}

async fn night(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let Ok(id) = id.parse::<i64>() else {
        return error(StatusCode::NOT_FOUND, "no such night");
    };
    match s.engine.nights().await {
        Ok(t) => match t.night(id) {
            Some(n) => Json(n).into_response(),
            None => error(StatusCode::NOT_FOUND, "no such night"),
        },
        Err(e) => internal(e),
    }
}

fn sse_event(e: &LiveEvent) -> Event {
    let (name, data) = match e {
        LiveEvent::Status(s) => ("status", serde_json::to_string(s)),
        LiveEvent::Beat(b) => ("beat", serde_json::to_string(b)),
    };
    Event::default()
        .event(name)
        .data(data.unwrap_or_else(|_| "{}".into()))
}

/// The page's live heart rate. Dropping the response (the page closed the
/// `EventSource`) drops the subscription, which is what ends the stream.
async fn live_hr(State(s): State<AppState>) -> Response {
    use futures_util::StreamExt;
    use tokio::sync::broadcast::error::RecvError;
    let sub = s.engine.live_hr();
    let first = sse_event(&LiveEvent::Status(sub.status));
    let rest = futures_util::stream::unfold(sub.events, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(e) => return Some((sse_event(&e), rx)),
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return None,
            }
        }
    });
    let events = futures_util::stream::once(async { first })
        .chain(rest)
        .map(Ok::<_, std::convert::Infallible>);
    Sse::new(events)
        .keep_alive(KeepAlive::default())
        .into_response()
}

fn homeapi_error(e: HomeApiError) -> Response {
    let status = match &e {
        HomeApiError::NotConfigured | HomeApiError::Invalid(_) => StatusCode::BAD_REQUEST,
        HomeApiError::Busy => StatusCode::CONFLICT,
        HomeApiError::Restore(RestoreError::Missing(_)) => StatusCode::NOT_FOUND,
        HomeApiError::Remote(_)
        | HomeApiError::Restore(RestoreError::Remote(_) | RestoreError::Invalid(_)) => {
            StatusCode::BAD_GATEWAY
        }
        HomeApiError::Engine(_) => return internal(e),
    };
    error(status, e.to_string())
}

const HOMEAPI_BODY: &str = "expected {\"url\": \"http://host:9999\", \"category\": …, \"every_minutes\": …, \"backup_key\": …}";

async fn homeapi_status(State(s): State<AppState>) -> Response {
    match s.engine.homeapi_status() {
        Ok(status) => Json(status).into_response(),
        Err(e) => internal(e),
    }
}

async fn set_homeapi(State(s): State<AppState>, body: Bytes) -> Response {
    let Some(config) = parse_body::<homeapi::Config>(&body) else {
        return error(StatusCode::BAD_REQUEST, HOMEAPI_BODY);
    };
    match s.engine.set_homeapi(config).await {
        Ok(version) => Json(json!({ "version": version })).into_response(),
        Err(e) => homeapi_error(e),
    }
}

async fn clear_homeapi(State(s): State<AppState>) -> Response {
    match s.engine.clear_homeapi() {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => internal(e),
    }
}

async fn push_homeapi(State(s): State<AppState>) -> Response {
    match s.engine.push_homeapi().await {
        Ok(report) => Json(report).into_response(),
        Err(e) => homeapi_error(e),
    }
}

/// Bearer only (it is under `/_engine`): it writes the ring's key.
async fn restore(State(s): State<AppState>, body: Bytes) -> Response {
    let Some(config) = parse_body::<homeapi::Config>(&body) else {
        return error(StatusCode::BAD_REQUEST, HOMEAPI_BODY);
    };
    match s.engine.restore_from_homeapi(config).await {
        Ok(key_restored) => Json(json!({ "key_restored": key_restored })).into_response(),
        Err(e) => homeapi_error(e),
    }
}

#[derive(Deserialize)]
struct LoginQuery {
    token: String,
}

/// `openring serve` prints a link to this: it trades the secret in the URL
/// for the page's cookie, so a desktop browser gets in as the WebView does.
async fn login(
    State(s): State<AppState>,
    query: Result<Query<LoginQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(LoginQuery { token })) = query else {
        return error(StatusCode::UNAUTHORIZED, "not allowed");
    };
    if !s.gate.matches(&token) {
        return error(StatusCode::UNAUTHORIZED, "not allowed");
    }
    let cookie = format!("{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict");
    (
        [(axum::http::header::SET_COOKIE, cookie)],
        Redirect::to("/"),
    )
        .into_response()
}

/// Unknown API paths are API errors; any other GET is the web client.
async fn fallback(req: Request) -> Response {
    let path = req.uri().path();
    let is_api = path == "/api" || path.starts_with("/api/") || path.starts_with("/_");
    let read = matches!(
        *req.method(),
        axum::http::Method::GET | axum::http::Method::HEAD
    );
    if is_api || !read {
        return error(StatusCode::NOT_FOUND, "not found");
    }
    web::respond(&web::Embedded, path)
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

/// Bearer only: the first screen's reset of a ring that won't pair.
async fn reset_ring(State(s): State<AppState>) -> Response {
    match s.engine.reset_ring().await {
        Ok(report) => Json(report).into_response(),
        Err(e) => ring_op_error(e),
    }
}

async fn delete_key(State(s): State<AppState>) -> Response {
    match s.engine.data().delete_key() {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => internal(e),
    }
}

#[derive(Deserialize)]
struct PhoneStepsBody {
    hours: Vec<crate::steps::PhoneHour>,
}

/// Bearer only: the shell's hours of the phone's own count (Health Connect).
async fn put_phone_steps(State(s): State<AppState>, body: Bytes) -> Response {
    let Some(PhoneStepsBody { hours }) = parse_body::<PhoneStepsBody>(&body) else {
        return error(
            StatusCode::BAD_REQUEST,
            "expected {\"hours\":[{\"start\":<unix hour>,\"steps\":<count>}]}",
        );
    };
    match s.engine.merge_phone_steps(&hours) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(PhoneStepsError::Invalid(e)) => error(StatusCode::BAD_REQUEST, e),
        Err(PhoneStepsError::Io(e)) => internal(e),
    }
}

/// Bearer only: what Health Connect holds beyond steps (workouts, weights,
/// distance, active calories), for a span.
async fn put_health(State(s): State<AppState>, body: Bytes) -> Response {
    let Some(update) = parse_body::<crate::health::HealthUpdate>(&body) else {
        return error(
            StatusCode::BAD_REQUEST,
            "expected {\"from\",\"to\",\"workouts\"?,\"weights\"?,\"distance\"?,\"active_kcal\"?}",
        );
    };
    match s.engine.merge_health(&update) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(PhoneStepsError::Invalid(e)) => error(StatusCode::BAD_REQUEST, e),
        Err(PhoneStepsError::Io(e)) => internal(e),
    }
}

async fn delete_health(State(s): State<AppState>) -> Response {
    match s.engine.clear_health() {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => internal(e),
    }
}

async fn delete_phone_steps(State(s): State<AppState>) -> Response {
    match s.engine.clear_phone_steps() {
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
