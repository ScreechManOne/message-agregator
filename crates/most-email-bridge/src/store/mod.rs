//! Persistent state of the bridge: logins, rooms and the mail that went into them.

mod memory;
mod pg;

use async_trait::async_trait;
use connector_email::config::{Security, ServerConfig};
use most_types::EmailAddress;
use serde::{Deserialize, Serialize};

pub use memory::MemoryStore;
pub use pg::PgStore;

use crate::error::Result;

/// How a login authenticates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    /// Address and (app) password.
    Password,
    /// OAuth 2.0 access and refresh tokens of Google.
    OauthGoogle,
    /// OAuth 2.0 access and refresh tokens of Microsoft.
    OauthMicrosoft,
}

impl AuthKind {
    /// Name stored in the database.
    pub fn as_str(self) -> &'static str {
        match self {
            AuthKind::Password => "password",
            AuthKind::OauthGoogle => "oauth_google",
            AuthKind::OauthMicrosoft => "oauth_microsoft",
        }
    }

    /// Reads the stored name.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "password" => AuthKind::Password,
            "oauth_google" => AuthKind::OauthGoogle,
            "oauth_microsoft" => AuthKind::OauthMicrosoft,
            _ => return None,
        })
    }
}

/// Host, port and security of one server, as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerSpec {
    /// Host name.
    pub host: String,
    /// TCP port.
    pub port: u16,
    /// `tls`, `starttls` or `plain`.
    pub security: String,
}

impl From<&ServerConfig> for ServerSpec {
    fn from(s: &ServerConfig) -> Self {
        Self {
            host: s.host.clone(),
            port: s.port,
            security: match s.security {
                Security::Tls => "tls",
                Security::StartTls => "starttls",
                Security::Plain => "plain",
            }
            .into(),
        }
    }
}

impl ServerSpec {
    /// Back to the connector's type.
    pub fn to_config(&self) -> ServerConfig {
        let security = match self.security.as_str() {
            "starttls" => Security::StartTls,
            "plain" => Security::Plain,
            _ => Security::Tls,
        };
        ServerConfig::new(self.host.clone(), self.port, security)
    }
}

/// A connected mailbox of a Matrix user.
#[derive(Clone, PartialEq, Eq)]
pub struct LoginRecord {
    /// Login id: the address in lower case.
    pub login_id: String,
    /// Matrix user the mailbox belongs to.
    pub owner: String,
    /// The address as the user wrote it.
    pub address: String,
    /// Name for `From`.
    pub display_name: Option<String>,
    /// IMAP server.
    pub imap: ServerSpec,
    /// SMTP server.
    pub smtp: ServerSpec,
    /// Kind of credentials in `secret`.
    pub auth: AuthKind,
    /// Encrypted credentials, see [`crate::secrets`].
    pub secret: Vec<u8>,
}

impl std::fmt::Debug for LoginRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginRecord")
            .field("login_id", &self.login_id)
            .field("owner", &self.owner)
            .field("auth", &self.auth)
            .finish_non_exhaustive()
    }
}

/// The Matrix room of one mail thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomRecord {
    /// Login the thread belongs to.
    pub login_id: String,
    /// Stable id of the thread (hash of the thread root).
    pub conv_key: String,
    /// Matrix room id.
    pub room_id: String,
    /// Subject of the first message, the room name.
    pub subject: String,
}

/// What the bridge remembers about a mail, to reply to it later.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailMeta {
    /// Own id of the mail (`Message-ID` without brackets, or a synthetic one).
    pub message_id: String,
    /// `References` of the mail, oldest first.
    pub references: Vec<String>,
    /// Subject.
    pub subject: String,
    /// Sender.
    pub from: Option<EmailAddress>,
    /// Recipients.
    pub to: Vec<EmailAddress>,
    /// Copy recipients.
    pub cc: Vec<EmailAddress>,
    /// True for mail received, false for mail sent through the bridge.
    pub incoming: bool,
    /// Date in Unix milliseconds.
    pub date_ms: i64,
}

/// A mail that was put into a room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageRecord {
    /// Login id.
    pub login_id: String,
    /// Unified message id (`email:<account>:<message-id>`).
    pub message_id: String,
    /// Room the mail went to.
    pub room_id: String,
    /// Matrix event of the text part.
    pub event_id: String,
    /// Mail data.
    pub meta: MailMeta,
}

/// Storage of the bridge. Implemented for PostgreSQL and in memory (tests).
#[async_trait]
pub trait Store: Send + Sync {
    /// Creates or replaces a login.
    async fn put_login(&self, login: &LoginRecord) -> Result<()>;
    /// A login by id.
    async fn login(&self, login_id: &str) -> Result<Option<LoginRecord>>;
    /// All logins.
    async fn logins(&self) -> Result<Vec<LoginRecord>>;
    /// Deletes a login. Rooms and mail records stay, so history is not lost.
    async fn delete_login(&self, login_id: &str) -> Result<()>;

    /// The room of a thread.
    async fn room(&self, login_id: &str, conv_key: &str) -> Result<Option<RoomRecord>>;
    /// The thread of a room.
    async fn room_by_id(&self, room_id: &str) -> Result<Option<RoomRecord>>;
    /// Remembers a thread's room (or an additional key that leads to the same room).
    async fn put_room(&self, room: &RoomRecord) -> Result<()>;
    /// The room of the first of `message_ids` that is known.
    async fn room_of_messages(
        &self,
        login_id: &str,
        message_ids: &[String],
    ) -> Result<Option<String>>;

    /// Records a mail. `false` when it was already recorded (nothing changes then).
    async fn put_message(&self, msg: &MessageRecord) -> Result<bool>;
    /// A recorded mail.
    async fn message(&self, login_id: &str, message_id: &str) -> Result<Option<MessageRecord>>;
    /// The mail whose text part is the Matrix event.
    async fn message_by_event(
        &self,
        room_id: &str,
        event_id: &str,
    ) -> Result<Option<MessageRecord>>;
    /// The newest mail received in a room.
    async fn last_incoming(&self, room_id: &str) -> Result<Option<MessageRecord>>;

    /// Marks a Matrix event as handled. `false` when it was handled before, which makes a
    /// redelivered transaction harmless (no second email is sent).
    async fn claim_event(&self, event_id: &str) -> Result<bool>;
}
