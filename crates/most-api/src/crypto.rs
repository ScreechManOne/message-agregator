//! Encryption of messenger tokens at rest.
//!
//! Tokens are encrypted with ChaCha20-Poly1305 under a key that comes from the environment
//! (`MOST_API_SECRET_KEY`), **not** from the database, so a leaked database dump alone does not
//! reveal them. Each value gets a fresh random nonce and is bound to its account id, so a
//! ciphertext copied to another row fails to decrypt.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};

use crate::error::ApiError;
use crate::util::random_bytes;

const NONCE_LEN: usize = 12;

/// Encrypts and decrypts stored secrets.
pub struct TokenCipher {
    cipher: ChaCha20Poly1305,
}

impl std::fmt::Debug for TokenCipher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TokenCipher(..)")
    }
}

impl TokenCipher {
    /// Creates a cipher from a 32-byte key.
    pub fn new(key: &[u8; 32]) -> Self {
        Self {
            cipher: ChaCha20Poly1305::new(key.into()),
        }
    }

    /// Creates a cipher from a base64 key, as stored in `MOST_API_SECRET_KEY`.
    pub fn from_base64(key: &str) -> Result<Self, ApiError> {
        let bytes = STANDARD
            .decode(key.trim())
            .map_err(|_| ApiError::internal("secret key is not valid base64"))?;
        let key: [u8; 32] = bytes
            .try_into()
            .map_err(|_| ApiError::internal("secret key must be 32 bytes"))?;
        Ok(Self::new(&key))
    }

    /// Generates a new random key in the format `from_base64` accepts.
    pub fn generate_key() -> Result<String, ApiError> {
        Ok(STANDARD.encode(random_bytes::<32>()?))
    }

    /// Encrypts `plaintext`; the result is `nonce || ciphertext`.
    pub fn encrypt(&self, account: &str, plaintext: &[u8]) -> Result<Vec<u8>, ApiError> {
        let nonce_bytes = random_bytes::<NONCE_LEN>()?;
        let sealed = self
            .cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: plaintext,
                    aad: account.as_bytes(),
                },
            )
            .map_err(|_| ApiError::internal("encryption failed"))?;
        let mut out = Vec::with_capacity(NONCE_LEN + sealed.len());
        out.extend_from_slice(&nonce_bytes);
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    /// Decrypts a value produced by [`TokenCipher::encrypt`] for the same `account`.
    pub fn decrypt(&self, account: &str, sealed: &[u8]) -> Result<Vec<u8>, ApiError> {
        if sealed.len() < NONCE_LEN {
            return Err(ApiError::internal("stored secret is truncated"));
        }
        let (nonce, body) = sealed.split_at(NONCE_LEN);
        self.cipher
            .decrypt(
                Nonce::from_slice(nonce),
                Payload {
                    msg: body,
                    aad: account.as_bytes(),
                },
            )
            .map_err(|_| ApiError::internal("stored secret cannot be decrypted"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cipher() -> TokenCipher {
        TokenCipher::new(&[7u8; 32])
    }

    #[test]
    fn roundtrip() {
        let sealed = cipher().encrypt("acc1", b"tg-token").unwrap();
        assert_ne!(&sealed[NONCE_LEN..], b"tg-token");
        assert_eq!(cipher().decrypt("acc1", &sealed).unwrap(), b"tg-token");
    }

    #[test]
    fn nonce_is_fresh() {
        let a = cipher().encrypt("acc1", b"x").unwrap();
        let b = cipher().encrypt("acc1", b"x").unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn bound_to_account_and_key() {
        let sealed = cipher().encrypt("acc1", b"x").unwrap();
        assert!(cipher().decrypt("acc2", &sealed).is_err());
        assert!(
            TokenCipher::new(&[8u8; 32])
                .decrypt("acc1", &sealed)
                .is_err()
        );
        assert!(cipher().decrypt("acc1", &sealed[..5]).is_err());
    }

    #[test]
    fn generated_key_is_accepted() {
        let key = TokenCipher::generate_key().unwrap();
        assert!(TokenCipher::from_base64(&key).is_ok());
        assert!(TokenCipher::from_base64("short").is_err());
    }
}
