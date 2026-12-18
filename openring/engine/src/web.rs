//! The web client, served from the engine's own origin.
//!
//! `../web/dist` (a `vite build`) is embedded at build time; a debug build
//! reads it from disk instead, so a rebuilt client needs no engine rebuild.
//! Paths that name a file get it; any other path gets `index.html`, for the
//! client's own routes. Without a built client the page says how to build it.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use rust_embed::RustEmbed;

/// Where the client's files come from: the embedded build, or a test's.
pub trait Assets {
    /// The file's bytes and its MIME type.
    fn get(&self, path: &str) -> Option<(Vec<u8>, String)>;
}

#[derive(RustEmbed)]
#[folder = "../web/dist"]
#[allow_missing = true]
struct Dist;

/// The client built into this engine.
pub struct Embedded;

impl Assets for Embedded {
    fn get(&self, path: &str) -> Option<(Vec<u8>, String)> {
        Dist::get(path).map(|f| (f.data.into_owned(), f.metadata.mimetype().to_string()))
    }
}

const NOT_BUILT: &str = "<!doctype html><meta charset=utf-8><title>Open Ring</title>\
<body style=\"font:16px system-ui;background:#011F23;color:#E6F2F0;padding:2rem\">\
<h1>Open Ring</h1><p>This engine was built without its web client. \
Build it with <code>npm ci &amp;&amp; npm run build</code> in <code>openring/web</code>, \
then rebuild the engine. The API is up: <a style=color:#209D7A href=/api/health>/api/health</a>.</p>";

/// The response for a GET of `path` (`/`-rooted).
pub fn respond(assets: &impl Assets, path: &str) -> Response {
    let file = path.trim_start_matches('/');
    if !file.is_empty() {
        if let Some((bytes, mime)) = assets.get(file) {
            // Vite names its bundles by content hash: they never change.
            let cache = if file.starts_with("assets/") {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            };
            return with_headers(bytes, &mime, cache);
        }
    }
    match assets.get("index.html") {
        Some((bytes, mime)) => with_headers(bytes, &mime, "no-cache"),
        None => (StatusCode::OK, Html(NOT_BUILT)).into_response(),
    }
}

fn with_headers(bytes: Vec<u8>, mime: &str, cache: &'static str) -> Response {
    let mut res = bytes.into_response();
    let h = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(mime) {
        h.insert(header::CONTENT_TYPE, v);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Files(HashMap<&'static str, &'static str>);

    impl Assets for Files {
        fn get(&self, path: &str) -> Option<(Vec<u8>, String)> {
            self.0
                .get(path)
                .map(|b| (b.as_bytes().to_vec(), "text/x-test".to_string()))
        }
    }

    async fn body(r: Response) -> String {
        let b = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        String::from_utf8(b.to_vec()).unwrap()
    }

    fn cache(r: &Response) -> &str {
        r.headers()[header::CACHE_CONTROL].to_str().unwrap()
    }

    #[tokio::test]
    async fn files_by_path_and_the_index_for_everything_else() {
        let files = Files(HashMap::from([
            ("index.html", "INDEX"),
            ("assets/app-1a2b.js", "JS"),
            ("favicon.png", "ICON"),
        ]));
        let r = respond(&files, "/assets/app-1a2b.js");
        assert_eq!(cache(&r), "public, max-age=31536000, immutable");
        assert_eq!(r.headers()[header::CONTENT_TYPE], "text/x-test");
        assert_eq!(body(r).await, "JS");
        let r = respond(&files, "/favicon.png");
        assert_eq!(cache(&r), "no-cache");
        assert_eq!(body(r).await, "ICON");
        for route in ["/", "/night/1764630000", "/trends"] {
            let r = respond(&files, route);
            assert_eq!(cache(&r), "no-cache");
            assert_eq!(body(r).await, "INDEX", "{route}");
        }
    }

    #[tokio::test]
    async fn without_a_client_it_says_how_to_build_one() {
        let r = respond(&Files(HashMap::new()), "/");
        assert_eq!(r.status(), StatusCode::OK);
        assert!(body(r).await.contains("npm run build"));
    }
}
