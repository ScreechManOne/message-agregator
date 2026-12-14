//! Connected accounts and their connection state.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{AccountId, ServiceKind, TimestampMs};

/// Standard connection states shared by every connector (concept section 4.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConnectionState {
    /// Logged in and syncing.
    Connected,
    /// Logging in or reconnecting.
    Connecting,
    /// Logged in; the service is importing existing chats and their history.
    Backfilling,
    /// Temporary loss of connection; the connector retries on its own.
    TransientDisconnect,
    /// Credentials were rejected; the user must log in again.
    BadCredentials,
    /// Any other failure.
    UnknownError,
}

/// One login of the user in one service (a mailbox, a Telegram account, a Discord account...).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ConnectedAccount {
    /// Account identifier.
    pub id: AccountId,
    /// Service this account belongs to.
    pub service: ServiceKind,
    /// Human-readable label, for example an email address or a phone number.
    pub label: String,
    /// Current connection state.
    pub state: ConnectionState,
    /// When the account was connected.
    pub connected_at: TimestampMs,
}
