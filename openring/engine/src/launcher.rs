//! The contract with whatever starts the engine (the Android shell, or a test):
//!
//! - flags: `--data <dir>`, `--host` (default 127.0.0.1), `--port` (0 = any
//!   free port), `--tz <IANA zone>`;
//! - the secret in `OPENRING_ENGINE_SECRET` (never a flag: flags show in `ps`);
//! - once listening, exactly one stdout line: `OPENRING_ENGINE_READY {json}`
//!   with the port, the API level and the version;
//! - the engine exits when its stdin reaches EOF, so it can never outlive the
//!   process that started it.
//!
//! Mirrored by the shell's `EngineCommand`/`ReadyLine` (phase 2); change both
//! together.

use std::io::Read;

use serde::Serialize;

pub const SECRET_ENV: &str = "OPENRING_ENGINE_SECRET";
/// 64 hex digits: the [`crate::seal::Seal`] for the ring's key. Optional;
/// the Android shell always passes one when the Keystore works.
pub const SEAL_ENV: &str = "OPENRING_ENGINE_SEAL";
pub const READY_PREFIX: &str = "OPENRING_ENGINE_READY ";

#[derive(Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Ready {
    pub port: u16,
    pub api: u32,
    pub version: String,
}

impl Ready {
    pub fn line(&self) -> String {
        format!(
            "{READY_PREFIX}{}",
            serde_json::to_string(self).expect("ready line")
        )
    }

    /// Parse a stdout line; `None` for any other line.
    pub fn parse(line: &str) -> Option<Ready> {
        serde_json::from_str(line.strip_prefix(READY_PREFIX)?).ok()
    }
}

/// Take the secret out of the environment, so child processes (none today)
/// would not inherit it.
pub fn take_secret() -> Option<String> {
    let secret = std::env::var(SECRET_ENV).ok();
    std::env::remove_var(SECRET_ENV);
    secret
}

/// The seal from the environment, removed from it like the secret.
pub fn take_seal() -> Result<Option<crate::seal::Seal>, String> {
    let seal = std::env::var(SEAL_ENV).ok();
    std::env::remove_var(SEAL_ENV);
    seal.map(|s| crate::seal::Seal::from_hex(&s)).transpose()
}

/// Use `zone` as local time. Android has no timezone a static binary can
/// find by itself; bionic's `localtime_r` (which oura-link calls to give the
/// ring its UTC offset) does honour `TZ`. Call before any thread starts.
pub fn set_timezone(zone: &str) {
    std::env::set_var("TZ", zone);
}

/// Exit the process when stdin closes: the launcher is gone. A sync in
/// flight loses at most its uncommitted batch, which the next one re-reads.
pub fn exit_on_stdin_eof() {
    std::thread::spawn(|| {
        let mut stdin = std::io::stdin();
        let mut buf = [0u8; 256];
        loop {
            match stdin.read(&mut buf) {
                Ok(0) | Err(_) => {
                    tracing::info!("stdin closed; exiting");
                    std::process::exit(0);
                }
                Ok(_) => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_line_round_trips() {
        let r = Ready {
            port: 41234,
            api: 1,
            version: "v2026.12.160".into(),
        };
        assert_eq!(
            r.line(),
            r#"OPENRING_ENGINE_READY {"port":41234,"api":1,"version":"v2026.12.160"}"#
        );
        assert_eq!(Ready::parse(&r.line()), Some(r));
        assert_eq!(Ready::parse("listening on 41234"), None);
    }
}
