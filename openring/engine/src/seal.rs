//! Sealing the ring's key at rest, with a key the Android shell keeps wrapped
//! by the Android Keystore and hands the engine at launch
//! ([`crate::launcher::SEAL_ENV`]).
//!
//! AES-256-GCM. A sealed file is `nonce (12) || ciphertext || tag (16)`; the
//! file's own name is the associated data, so a sealed blob can't be passed
//! off as another file. Without a seal (the desktop) the key stays a 0600
//! hex file, as upstream's `oura pair` writes it.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};

/// A 256-bit sealing key.
#[derive(Clone)]
pub struct Seal([u8; 32]);

impl std::fmt::Debug for Seal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Seal(…)")
    }
}

const NONCE: usize = 12;

impl Seal {
    pub fn new(key: [u8; 32]) -> Seal {
        Seal(key)
    }

    /// From 64 hex digits.
    pub fn from_hex(text: &str) -> Result<Seal, String> {
        let bytes = hex::decode(text.trim()).map_err(|_| "the seal must be hex".to_string())?;
        let key: [u8; 32] = bytes
            .try_into()
            .map_err(|_| "the seal must be 32 bytes (64 hex digits)".to_string())?;
        Ok(Seal(key))
    }

    /// Seal `plain` as the file called `label`.
    pub fn seal(&self, label: &str, plain: &[u8]) -> Vec<u8> {
        let mut nonce = [0u8; NONCE];
        getrandom::fill(&mut nonce).expect("the system's random source");
        let cipher = Aes256Gcm::new((&self.0).into());
        let sealed = cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: plain,
                    aad: label.as_bytes(),
                },
            )
            .expect("AES-GCM sealing does not fail on short input");
        [nonce.as_slice(), &sealed].concat()
    }

    /// Open what [`Seal::seal`] made for `label`; `None` if it was sealed
    /// with another key, for another file, or has been altered.
    pub fn open(&self, label: &str, sealed: &[u8]) -> Option<Vec<u8>> {
        if sealed.len() < NONCE + 16 {
            return None;
        }
        let (nonce, body) = sealed.split_at(NONCE);
        Aes256Gcm::new((&self.0).into())
            .decrypt(
                Nonce::from_slice(nonce),
                Payload {
                    msg: body,
                    aad: label.as_bytes(),
                },
            )
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_what_it_sealed_for_that_file() {
        let seal = Seal::new([9; 32]);
        let sealed = seal.seal("ring.key.sealed", b"secret");
        assert_eq!(sealed.len(), 12 + 6 + 16);
        assert_eq!(
            seal.open("ring.key.sealed", &sealed).as_deref(),
            Some(&b"secret"[..])
        );
        assert_eq!(seal.open("other", &sealed), None, "another file's label");
        assert_eq!(
            Seal::new([8; 32]).open("ring.key.sealed", &sealed),
            None,
            "another key"
        );
        let mut altered = sealed.clone();
        altered[20] ^= 1;
        assert_eq!(seal.open("ring.key.sealed", &altered), None, "altered");
        assert_eq!(seal.open("ring.key.sealed", &sealed[..10]), None, "short");
        assert_ne!(
            seal.seal("x", b"secret"),
            seal.seal("x", b"secret"),
            "fresh nonces"
        );
    }

    #[test]
    fn reads_from_hex_and_never_prints_itself() {
        assert!(Seal::from_hex(&"ab".repeat(32)).is_ok());
        assert!(Seal::from_hex("abcd").unwrap_err().contains("32 bytes"));
        assert!(Seal::from_hex(&"zz".repeat(32))
            .unwrap_err()
            .contains("hex"));
        assert_eq!(format!("{:?}", Seal::new([1; 32])), "Seal(…)");
    }
}
