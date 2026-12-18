//! The desktop server's token (`openring serve`): the same secret across
//! restarts, so a phone connected to the server and a browser logged in to it
//! stay so. Kept in a 0600 file beside the data; made on first use.
//!
//! It is the server's [`crate::gate::Gate`] secret: whoever has it has the
//! server. Serve beyond loopback only on a network you trust (a LAN, a VPN,
//! Tailscale): over plain HTTP the token crosses the network in the clear.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

/// The token in `path`, or a new one written there.
pub fn load_or_create(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Ok(text) if !text.trim().is_empty() => return Ok(text.trim().to_string()),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    let token = hex::encode(bytes);
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    writeln!(f, "{token}")?;
    f.sync_all()?;
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn made_once_then_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.token");
        let first = load_or_create(&path).unwrap();
        assert_eq!(first.len(), 48);
        assert_eq!(load_or_create(&path).unwrap(), first);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn an_owner_chosen_token_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.token");
        fs::write(&path, "  my-own-token-of-enough-length-1234\n").unwrap();
        assert_eq!(
            load_or_create(&path).unwrap(),
            "my-own-token-of-enough-length-1234"
        );
    }
}
