//! The engine's data directory: the database, which ring to talk to, and its key.
//!
//! ```text
//! <data>/openring.sqlite   oura-store's database (upstream schema, owner-only)
//! <data>/ring.json        which ring: {"address": …, "name": …}
//! <data>/ring.key         the 16-byte app-auth key, hex, owner-only
//! ```
//!
//! Phase 2 wraps the key with an Android Keystore key the shell holds; until
//! then it is protected by the app's private storage and file mode, like the
//! key files `oura pair` writes.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Which ring to connect to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingConfig {
    /// The ring's BLE address. Required over the relay (the shell connects
    /// by address); btleplug can scan by name instead.
    #[serde(default)]
    pub address: Option<String>,
    /// A name filter for scanning, e.g. "Oura".
    #[serde(default)]
    pub name: Option<String>,
}

impl RingConfig {
    /// Refuse values that are surely mistakes, before they are saved.
    pub fn validate(&self) -> Result<(), String> {
        let address = self.address.as_deref().map(str::trim);
        let name = self.name.as_deref().map(str::trim);
        if address.is_none_or(str::is_empty) && name.is_none_or(str::is_empty) {
            return Err("give the ring's address or a name to scan for".into());
        }
        for (field, v) in [("address", address), ("name", name)] {
            if v.is_some_and(|v| v.len() > 64 || v.chars().any(char::is_control)) {
                return Err(format!("{field} must be at most 64 printable characters"));
            }
        }
        Ok(())
    }
}

/// Parse a key as hex (whitespace around it ignored).
pub fn parse_key(text: &str) -> Result<[u8; 16], String> {
    let bytes = hex::decode(text.trim()).map_err(|_| "the key must be hex".to_string())?;
    bytes
        .try_into()
        .map_err(|_| "the key must be 16 bytes (32 hex digits)".to_string())
}

#[derive(Clone, Debug)]
pub struct DataDir {
    root: PathBuf,
}

impl DataDir {
    /// Use `root`, creating it (owner-only) if needed.
    pub fn open(root: impl Into<PathBuf>) -> io::Result<DataDir> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        set_owner_only(&root, 0o700)?;
        Ok(DataDir { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn db_path(&self) -> PathBuf {
        self.root.join("openring.sqlite")
    }

    fn ring_path(&self) -> PathBuf {
        self.root.join("ring.json")
    }

    fn key_path(&self) -> PathBuf {
        self.root.join("ring.key")
    }

    pub fn ring(&self) -> io::Result<Option<RingConfig>> {
        match fs::read(self.ring_path()) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(io::Error::other),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn save_ring(&self, ring: &RingConfig) -> io::Result<()> {
        write_atomic(
            &self.ring_path(),
            &serde_json::to_vec_pretty(ring).map_err(io::Error::other)?,
            0o600,
        )
    }

    pub fn key(&self) -> io::Result<Option<[u8; 16]>> {
        match fs::read_to_string(self.key_path()) {
            Ok(text) => parse_key(&text).map(Some).map_err(io::Error::other),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn save_key(&self, key: &[u8; 16]) -> io::Result<()> {
        write_atomic(
            &self.key_path(),
            format!("{}\n", hex::encode(key)).as_bytes(),
            0o600,
        )
    }

    pub fn delete_key(&self) -> io::Result<()> {
        remove(&self.key_path())
    }

    /// A JSON file of the data directory (`name` is a plain file name), or
    /// `None` when there is none.
    pub fn read_json<T: serde::de::DeserializeOwned>(&self, name: &str) -> io::Result<Option<T>> {
        match fs::read(self.root.join(name)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(io::Error::other),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Write a JSON file of the data directory, owner-only, atomically.
    pub fn write_json<T: serde::Serialize>(&self, name: &str, value: &T) -> io::Result<()> {
        write_atomic(
            &self.root.join(name),
            &serde_json::to_vec_pretty(value).map_err(io::Error::other)?,
            0o600,
        )
    }

    pub fn remove_json(&self, name: &str) -> io::Result<()> {
        remove(&self.root.join(name))
    }
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// Write via a temporary file and rename, so a crash never leaves half a file.
/// The mode is set before any content is written.
fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(mode);
    }
    let mut f = opts.open(&tmp)?;
    set_owner_only(&tmp, mode)?; // an existing tmp keeps its old mode otherwise
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(&tmp, path)
}

fn set_owner_only(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_and_key_round_trip_and_start_absent() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::open(dir.path().join("engine")).unwrap();
        assert_eq!(data.ring().unwrap(), None);
        assert_eq!(data.key().unwrap(), None);

        let ring = RingConfig {
            address: Some("A0:38:F8:00:11:22".into()),
            name: None,
        };
        data.save_ring(&ring).unwrap();
        assert_eq!(data.ring().unwrap(), Some(ring));

        let key = [7u8; 16];
        data.save_key(&key).unwrap();
        assert_eq!(data.key().unwrap(), Some(key));
        data.delete_key().unwrap();
        data.delete_key().unwrap(); // already gone is fine
        assert_eq!(data.key().unwrap(), None);
    }

    #[cfg(unix)]
    #[test]
    fn secrets_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::open(dir.path()).unwrap();
        data.save_key(&[1; 16]).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&data.key_path()), 0o600);
        assert_eq!(mode(data.root()), 0o700);
    }

    #[test]
    fn keys_and_rings_are_validated() {
        assert_eq!(
            parse_key(" 4431967d8bacc2659743142b68391d9a\n").unwrap()[0],
            0x44
        );
        assert!(parse_key("4431").unwrap_err().contains("16 bytes"));
        assert!(parse_key("zz").unwrap_err().contains("hex"));

        assert!(RingConfig::default().validate().is_err());
        assert!(RingConfig {
            address: Some(" ".into()),
            name: None
        }
        .validate()
        .is_err());
        assert!(RingConfig {
            address: None,
            name: Some("Oura".into())
        }
        .validate()
        .is_ok());
        assert!(RingConfig {
            address: Some("x".repeat(65)),
            name: None
        }
        .validate()
        .is_err());
        assert!(RingConfig {
            address: Some("a\nb".into()),
            name: None
        }
        .validate()
        .is_err());
    }
}
