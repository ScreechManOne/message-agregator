//! Opaque identifier wrappers and the timestamp type.
//!
//! All identifiers are strings on the wire so that every backend (Matrix room ids, IMAP
//! message ids, bridge ids) can be mapped without loss. Clients must treat them as opaque.

use serde::{Deserialize, Serialize};
use specta::Type;

macro_rules! string_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Type)]
        pub struct $name(pub String);

        impl $name {
            /// Wraps any string-like value into the identifier.
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            /// Returns the raw identifier string.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_owned())
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

string_id! {
    /// Identifier of a conversation (chat, group, channel or email thread).
    ConversationId
}
string_id! {
    /// Identifier of a single message inside the unified model.
    MessageId
}
string_id! {
    /// Identifier of a connected messenger or mailbox account (one login in one service).
    AccountId
}
string_id! {
    /// Identifier of a merged contact (a person who may have several identities).
    ContactId
}
string_id! {
    /// Identifier of a Most user (the app account, independent of connected messengers).
    UserId
}
string_id! {
    /// Opaque handle of a media file (attachment, avatar) resolved by the core.
    MediaId
}
string_id! {
    /// Identifier of a folder (system or smart).
    FolderId
}

/// Point in time as milliseconds since the Unix epoch (UTC).
///
/// Serialized as a plain number. TypeScript sees `number` (exact for every realistic date).
/// The `u32` in the specta attribute is only a trick to get a plain `number` type, because
/// specta refuses 64-bit integers; the Rust field stays `i64`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Type,
)]
pub struct TimestampMs(#[specta(type = u32)] pub i64);

impl TimestampMs {
    /// Current time according to the system clock.
    pub fn now() -> Self {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        Self(ms)
    }
}
