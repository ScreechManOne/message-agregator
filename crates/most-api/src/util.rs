//! Small helpers shared by the modules.

use most_connector::{ConnectionState, ServiceKind};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use crate::error::ApiError;

/// Current time in milliseconds since the Unix epoch.
pub(crate) fn now_ms() -> i64 {
    most_types::TimestampMs::now().0
}

/// `n` random bytes from the operating system.
pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N], ApiError> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|e| ApiError::internal(format!("random: {e}")))?;
    Ok(bytes)
}

/// Random identifier with a readable prefix, for example `usr_9f2c...`.
pub(crate) fn new_id(prefix: &str) -> Result<String, ApiError> {
    let bytes = random_bytes::<16>()?;
    let mut id = String::with_capacity(prefix.len() + 33);
    id.push_str(prefix);
    id.push('_');
    for b in bytes {
        id.push_str(&format!("{b:02x}"));
    }
    Ok(id)
}

/// SHA-256 of a bearer token. Tokens carry 256 bits of randomness, so a fast hash is enough.
pub(crate) fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// Wire name of a unit-variant enum (`ServiceKind`, `ConnectionState`, `Plan`).
pub(crate) fn enum_to_str<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => s,
        _ => String::new(),
    }
}

/// Inverse of [`enum_to_str`].
pub(crate) fn enum_from_str<T: DeserializeOwned>(value: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(value.to_owned())).ok()
}

pub(crate) fn service_from_db(value: &str) -> Result<ServiceKind, ApiError> {
    enum_from_str(value).ok_or_else(|| ApiError::internal(format!("bad service in db: {value}")))
}

pub(crate) fn state_from_db(value: &str) -> ConnectionState {
    enum_from_str(value).unwrap_or(ConnectionState::UnknownError)
}
