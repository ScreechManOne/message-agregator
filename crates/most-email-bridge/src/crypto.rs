//! Encryption of mailbox secrets at rest (ChaCha20-Poly1305, key from the environment).

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};

use crate::error::{BridgeError, Result};

const NONCE_LEN: usize = 12;

/// Encrypts and decrypts small blobs. Cloning is cheap.
#[derive(Clone)]
pub struct SecretBox {
    cipher: ChaCha20Poly1305,
}

impl std::fmt::Debug for SecretBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretBox(***)")
    }
}

impl SecretBox {
    /// Creates a box from 32 raw bytes.
    pub fn new(key: &[u8; 32]) -> Self {
        Self {
            cipher: ChaCha20Poly1305::new(Key::from_slice(key)),
        }
    }

    /// Creates a box from 64 hex digits (the `EMAIL_SECRET_KEY` setting).
    pub fn from_hex(hex: &str) -> Result<Self> {
        let hex = hex.trim();
        if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(BridgeError::Invalid(
                "the secret key must be 64 hex digits (32 bytes)".into(),
            ));
        }
        let mut key = [0u8; 32];
        for (i, byte) in key.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16)
                .map_err(|_| BridgeError::Invalid("bad hex in the secret key".into()))?;
        }
        Ok(Self::new(&key))
    }

    /// Encrypts `plain`; the result is `nonce || ciphertext`.
    pub fn seal(&self, plain: &[u8]) -> Result<Vec<u8>> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|e| BridgeError::Internal(e.to_string()))?;
        let mut out = nonce.to_vec();
        let sealed = self
            .cipher
            .encrypt(Nonce::from_slice(&nonce), plain)
            .map_err(|_| BridgeError::Internal("encryption failed".into()))?;
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    /// Decrypts the output of [`SecretBox::seal`].
    pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        if sealed.len() <= NONCE_LEN {
            return Err(BridgeError::Internal("stored secret is too short".into()));
        }
        let (nonce, body) = sealed.split_at(NONCE_LEN);
        self.cipher
            .decrypt(Nonce::from_slice(nonce), body)
            .map_err(|_| BridgeError::Internal("cannot decrypt the stored secret".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn roundtrip_and_tamper() {
        let b = SecretBox::from_hex(KEY).unwrap();
        let sealed = b.seal(b"app password").unwrap();
        assert!(!sealed.windows(12).any(|w| w == b"app password"));
        assert_eq!(b.open(&sealed).unwrap(), b"app password");
        let mut bad = sealed.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(b.open(&bad).is_err());
        // Two encryptions of the same value differ (random nonce).
        assert_ne!(sealed, b.seal(b"app password").unwrap());
    }

    #[test]
    fn rejects_bad_keys() {
        assert!(SecretBox::from_hex("abc").is_err());
        assert!(SecretBox::from_hex(&"zz".repeat(32)).is_err());
    }
}
