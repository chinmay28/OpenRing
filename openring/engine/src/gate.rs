//! The per-launch secret every request must carry.
//!
//! A loopback port is reachable by every app on a phone, so nothing is served
//! without the secret the shell generated for this launch (as in CountRoster's
//! engine). Two ways to carry it:
//!
//! - the `openring_session` cookie, which the shell plants in its WebView: the
//!   page, for `/api`;
//! - `Authorization: Bearer <secret>`: the shell itself, for everything.
//!
//! `/_engine` (the relay, the key, which ring) takes the bearer only. A page
//! in the WebView, or anything that tricks one, cannot replace the shell or
//! import a key.

use axum::http::{header, HeaderMap};

pub const SESSION_COOKIE: &str = "openring_session";

/// Shorter secrets are refused at startup.
pub const MIN_SECRET_LEN: usize = 32;

#[derive(Clone)]
pub struct Gate {
    secret: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    /// Not allowed in at all.
    Stranger,
    /// Carries the cookie: the page.
    Page,
    /// Carries the bearer: the shell.
    Shell,
}

impl Gate {
    pub fn new(secret: impl Into<String>) -> Result<Gate, String> {
        let secret = secret.into();
        if secret.len() < MIN_SECRET_LEN {
            return Err(format!(
                "the engine secret must be at least {MIN_SECRET_LEN} characters"
            ));
        }
        Ok(Gate { secret })
    }

    pub fn caller(&self, headers: &HeaderMap) -> Caller {
        let bearer = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "));
        if bearer.is_some_and(|t| self.matches(t)) {
            return Caller::Shell;
        }
        let cookie = headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .filter_map(|kv| kv.trim().split_once('='))
            .any(|(k, v)| k == SESSION_COOKIE && self.matches(v));
        if cookie {
            Caller::Page
        } else {
            Caller::Stranger
        }
    }

    /// Whether `given` is this launch's secret. Compared without an early
    /// exit, so timing says nothing about how much of a guess was right.
    pub fn matches(&self, given: &str) -> bool {
        let (a, b) = (self.secret.as_bytes(), given.as_bytes());
        a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    const SECRET: &str = "0123456789abcdef0123456789abcdef";

    fn headers(pairs: &[(header::HeaderName, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.append(k.clone(), HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn tells_the_shell_the_page_and_strangers_apart() {
        let gate = Gate::new(SECRET).unwrap();
        let bearer = format!("Bearer {SECRET}");
        let cookie = format!("theme=dark; {SESSION_COOKIE}={SECRET}");
        assert_eq!(
            gate.caller(&headers(&[(header::AUTHORIZATION, &bearer)])),
            Caller::Shell
        );
        assert_eq!(
            gate.caller(&headers(&[(header::COOKIE, &cookie)])),
            Caller::Page
        );
        assert_eq!(gate.caller(&headers(&[])), Caller::Stranger);
        assert_eq!(
            gate.caller(&headers(&[(header::AUTHORIZATION, "Bearer nope")])),
            Caller::Stranger
        );
        assert_eq!(
            gate.caller(&headers(&[(header::AUTHORIZATION, SECRET)])),
            Caller::Stranger
        );
        let prefix = format!("{SESSION_COOKIE}={}", &SECRET[..31]);
        assert_eq!(
            gate.caller(&headers(&[(header::COOKIE, &prefix)])),
            Caller::Stranger
        );
        let other_cookie = format!("x{SESSION_COOKIE}={SECRET}");
        assert_eq!(
            gate.caller(&headers(&[(header::COOKIE, &other_cookie)])),
            Caller::Stranger
        );
    }

    #[test]
    fn short_secrets_are_refused() {
        assert!(Gate::new("short").is_err());
    }
}
