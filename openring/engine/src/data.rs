//! The engine's data directory: the database, which ring to talk to, and its key.
//!
//! ```text
//! <data>/openring.sqlite   oura-store's database (upstream schema, owner-only)
//! <data>/ring.json        which ring: {"address": …, "name": …}
//! <data>/ring.key         the 16-byte app-auth key, hex, owner-only (no seal)
//! <data>/ring.key.sealed  the same key sealed ([`crate::seal`]), on the phone
//! ```
//!
//! On the phone the shell passes a [`Seal`] kept in the Android Keystore,
//! and the key is stored sealed. An install from before sealing has a plain
//! `ring.key`: [`DataDir::with_seal`] seals it in place, so the update needs
//! nothing from the owner. On the desktop there is no seal and the key is a
//! plain 0600 file, like the key files `oura pair` writes.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::seal::Seal;

const SEALED_KEY: &str = "ring.key.sealed";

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
    seal: Option<Seal>,
}

impl DataDir {
    /// Use `root`, creating it (owner-only) if needed.
    pub fn open(root: impl Into<PathBuf>) -> io::Result<DataDir> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        set_owner_only(&root, 0o700)?;
        Ok(DataDir { root, seal: None })
    }

    /// Keep the key sealed with `seal` from now on, sealing a plain key left
    /// by an earlier version (and removing the plain copy) right away.
    pub fn with_seal(mut self, seal: Seal) -> io::Result<DataDir> {
        self.seal = Some(seal);
        if let Some(text) = read_opt(&self.key_path())? {
            let key = parse_key(&String::from_utf8_lossy(&text)).map_err(io::Error::other)?;
            self.save_key(&key)?;
        }
        Ok(self)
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

    fn sealed_key_path(&self) -> PathBuf {
        self.root.join(SEALED_KEY)
    }

    /// The ring's key. A sealed key this engine can't open (no seal, or
    /// another one: the Keystore entry was lost) counts as none, so the owner
    /// is asked to pair or import again rather than stuck with an error.
    pub fn key(&self) -> io::Result<Option<[u8; 16]>> {
        if let Some(text) = read_opt(&self.key_path())? {
            return parse_key(&String::from_utf8_lossy(&text))
                .map(Some)
                .map_err(io::Error::other);
        }
        let Some(sealed) = read_opt(&self.sealed_key_path())? else {
            return Ok(None);
        };
        let opened = self
            .seal
            .as_ref()
            .and_then(|s| s.open(SEALED_KEY, &sealed))
            .and_then(|k| <[u8; 16]>::try_from(k).ok());
        if opened.is_none() {
            tracing::warn!("the ring's key is sealed with a key this engine doesn't have");
        }
        Ok(opened)
    }

    /// Store the key: sealed when there is a seal, else plain. Either way the
    /// other form is removed, so there is only ever one.
    pub fn save_key(&self, key: &[u8; 16]) -> io::Result<()> {
        match &self.seal {
            Some(seal) => {
                write_atomic(&self.sealed_key_path(), &seal.seal(SEALED_KEY, key), 0o600)?;
                remove(&self.key_path())
            }
            None => {
                write_atomic(
                    &self.key_path(),
                    format!("{}\n", hex::encode(key)).as_bytes(),
                    0o600,
                )?;
                remove(&self.sealed_key_path())
            }
        }
    }

    pub fn delete_key(&self) -> io::Result<()> {
        remove(&self.key_path())?;
        remove(&self.sealed_key_path())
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

fn read_opt(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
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

    #[test]
    fn a_plain_key_from_an_earlier_version_is_sealed_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let key = [7u8; 16];
        DataDir::open(dir.path()).unwrap().save_key(&key).unwrap();

        let data = DataDir::open(dir.path())
            .unwrap()
            .with_seal(Seal::new([3; 32]))
            .unwrap();
        assert!(!data.key_path().exists(), "the plain copy is gone");
        let sealed = fs::read(data.sealed_key_path()).unwrap();
        assert!(!sealed.windows(16).any(|w| w == key), "not in the clear");
        assert_eq!(data.key().unwrap(), Some(key));

        // The next launch, with the same seal: nothing to migrate, same key.
        let again = DataDir::open(dir.path())
            .unwrap()
            .with_seal(Seal::new([3; 32]))
            .unwrap();
        assert_eq!(again.key().unwrap(), Some(key));
        again.save_key(&[8; 16]).unwrap();
        assert_eq!(again.key().unwrap(), Some([8; 16]));
        again.delete_key().unwrap();
        assert_eq!(again.key().unwrap(), None);
    }

    #[test]
    fn a_key_sealed_with_a_lost_seal_reads_as_none() {
        let dir = tempfile::tempdir().unwrap();
        let sealed = DataDir::open(dir.path())
            .unwrap()
            .with_seal(Seal::new([3; 32]))
            .unwrap();
        sealed.save_key(&[7; 16]).unwrap();
        let other = DataDir::open(dir.path())
            .unwrap()
            .with_seal(Seal::new([4; 32]))
            .unwrap();
        assert_eq!(other.key().unwrap(), None, "pair again, not an error");
        assert_eq!(DataDir::open(dir.path()).unwrap().key().unwrap(), None);
        // Saving anew replaces it.
        other.save_key(&[9; 16]).unwrap();
        assert_eq!(other.key().unwrap(), Some([9; 16]));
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
        let data = data.with_seal(Seal::new([2; 32])).unwrap();
        assert_eq!(mode(&data.sealed_key_path()), 0o600);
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
