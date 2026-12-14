//! The API of the core, called by the Tauri shell (and later by web and mobile shells).
//!
//! [`CoreApi`] is the only surface the interface may use. Commands are async and return
//! [`CoreError`]; things that happen on their own (a new message, a connection drop) arrive
//! as [`CoreEvent`]s from [`CoreApi::subscribe`].
//!
//! No business logic lives in this module. Implementations: [`StubCore`] (fake data) now,
//! the real core from package 5 and 6 later.

mod stub;

use async_trait::async_trait;
use most_connector::{ConnectorError, FlowId, LoginId, LoginInput, LoginSession, LoginStep};
use most_types::{
    AccountId, ConnectedAccount, ConnectionState, Contact, ContactId, Conversation,
    ConversationFilter, ConversationId, DeliveryStatus, ExportFormat, ExportResult, Folder,
    FolderRule, MediaId, MergeSuggestion, Message, MessageId, OutgoingMessage, Participant,
    SearchHit, SearchQuery, ServiceKind, TimelinePage, TimestampMs, UserId,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio::sync::broadcast;

pub use stub::StubCore;

/// Machine-readable category of a [`CoreError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CoreErrorCode {
    /// The user is not logged in to the Most server.
    NotLoggedIn,
    /// The conversation, message, account or folder does not exist.
    NotFound,
    /// The arguments are invalid.
    InvalidInput,
    /// The service or the action is not supported.
    Unsupported,
    /// The login at a connector failed or needs the user's attention.
    Connector,
    /// The network or the server is unreachable.
    Network,
    /// Any other failure.
    Internal,
}

/// Error of a core command, serialized to the interface.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, Type)]
#[error("{code:?}: {message}")]
pub struct CoreError {
    /// Category.
    pub code: CoreErrorCode,
    /// Explanation, safe to show to the user.
    pub message: String,
}

impl CoreError {
    /// Creates an error.
    pub fn new(code: CoreErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Shortcut for [`CoreErrorCode::NotFound`].
    pub fn not_found(what: impl Into<String>) -> Self {
        Self::new(CoreErrorCode::NotFound, what)
    }
}

impl From<ConnectorError> for CoreError {
    fn from(err: ConnectorError) -> Self {
        let code = match err {
            ConnectorError::UnknownFlow { .. } | ConnectorError::InvalidInput { .. } => {
                CoreErrorCode::InvalidInput
            }
            ConnectorError::UnknownLogin { .. } | ConnectorError::UnknownAccount { .. } => {
                CoreErrorCode::NotFound
            }
            ConnectorError::Network { .. } => CoreErrorCode::Network,
            ConnectorError::BadCredentials | ConnectorError::Internal { .. } => {
                CoreErrorCode::Connector
            }
        };
        Self::new(code, err.to_string())
    }
}

/// Result of every core command.
pub type CoreResult<T> = Result<T, CoreError>;

/// Login of the user to the Most server (the app account, independent of messengers).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ServerLogin {
    /// Address of the Most server, for example `https://most.example.org`.
    pub server_url: String,
    /// Account email.
    pub email: String,
    /// Account password.
    pub password: String,
}

/// The logged-in Most user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SessionInfo {
    /// The user.
    pub user: UserId,
    /// Name to show in the interface.
    pub display_name: String,
    /// Server the session belongs to.
    pub server_url: String,
}

/// Something that happened in the core without a command. Delivered to the interface through
/// [`CoreApi::subscribe`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CoreEvent {
    /// A conversation changed (new preview, unread count, pin...).
    ConversationUpdated {
        /// The new state of the conversation.
        conversation: Conversation,
    },
    /// A new message arrived or was added.
    MessageReceived {
        /// The message.
        message: Message,
    },
    /// The delivery status of a message changed.
    MessageStatusChanged {
        /// Conversation of the message.
        conversation: ConversationId,
        /// The message.
        message: MessageId,
        /// The new status.
        status: DeliveryStatus,
    },
    /// The connection state of an account changed.
    AccountStateChanged {
        /// The account.
        account: AccountId,
        /// The new state.
        state: ConnectionState,
    },
    /// The total number of unread messages changed (tray counter).
    UnreadTotalChanged {
        /// New total.
        total: u32,
    },
    /// Someone is calling. The interface offers to open the native app; calls are not
    /// answered inside Most.
    IncomingCallNotice {
        /// Conversation of the caller.
        conversation: ConversationId,
        /// Service where the call comes from.
        service: ServiceKind,
        /// Who is calling.
        caller: Participant,
        /// When the call started.
        timestamp: TimestampMs,
    },
}

/// Receiver of [`CoreEvent`]s. Slow receivers lose the oldest events and must then reload.
pub type EventReceiver = broadcast::Receiver<CoreEvent>;

/// Which version of a media file to fetch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MediaVariant {
    /// The file as it was sent.
    Original,
    /// A still picture that fits into the box (made by the server or by the core). The
    /// core clamps the sides to 16..=1280.
    Thumbnail {
        /// Box width in pixels.
        width: u32,
        /// Box height in pixels.
        height: u32,
    },
}

/// A media file on the local disk, ready for the webview to show or play.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MediaFile {
    /// Absolute path inside the media cache.
    pub path: String,
    /// MIME type of the file.
    pub mime: String,
    /// Size in bytes.
    #[specta(type = u32)]
    pub size_bytes: u64,
}

/// Everything the interface can ask the core to do.
#[async_trait]
pub trait CoreApi: Send + Sync {
    /// Logs in to the Most server and starts syncing.
    async fn login_server(&self, login: ServerLogin) -> CoreResult<SessionInfo>;

    /// Lists conversations, newest activity first (pinned first).
    async fn list_conversations(&self, filter: ConversationFilter)
    -> CoreResult<Vec<Conversation>>;

    /// Loads a page of history. `before` is the oldest message the caller already has;
    /// `None` loads the newest page. Messages in the page are in chronological order.
    async fn get_timeline(
        &self,
        conversation: ConversationId,
        before: Option<MessageId>,
        limit: u32,
    ) -> CoreResult<TimelinePage>;

    /// Sends a message. Returns it immediately with status `Queued` or `Sending`; the final
    /// status arrives as [`CoreEvent::MessageStatusChanged`].
    async fn send_message(
        &self,
        conversation: ConversationId,
        message: OutgoingMessage,
    ) -> CoreResult<Message>;

    /// Adds (`present = true`) or removes (`present = false`) the user's reaction.
    async fn react(
        &self,
        conversation: ConversationId,
        message: MessageId,
        emoji: String,
        present: bool,
    ) -> CoreResult<()>;

    /// Marks the conversation as read up to and including `up_to`.
    async fn mark_read(&self, conversation: ConversationId, up_to: MessageId) -> CoreResult<()>;

    /// Searches all messages.
    async fn search(&self, query: SearchQuery) -> CoreResult<Vec<SearchHit>>;

    /// Lists connected accounts.
    async fn list_accounts(&self) -> CoreResult<Vec<ConnectedAccount>>;

    /// Starts connecting an account of `service` with the given login flow.
    async fn start_connect(&self, service: ServiceKind, flow: FlowId) -> CoreResult<LoginSession>;

    /// Submits the answer to a login step and returns the next step.
    async fn submit_login_step(&self, login: LoginId, input: LoginInput) -> CoreResult<LoginStep>;

    /// Disconnects an account.
    async fn disconnect_account(&self, account: AccountId) -> CoreResult<()>;

    /// Returns a media file from the disk cache, downloading and decrypting it on the first
    /// request. `mime` is the type announced by the message (a hint for the file name).
    async fn get_media(
        &self,
        media: MediaId,
        variant: MediaVariant,
        mime: String,
    ) -> CoreResult<MediaFile>;

    /// Lists merged contacts.
    async fn list_contacts(&self) -> CoreResult<Vec<Contact>>;

    /// Proposes contacts that look like the same person.
    async fn suggest_merges(&self) -> CoreResult<Vec<MergeSuggestion>>;

    /// Merges two contacts and returns the result.
    async fn merge_contacts(&self, first: ContactId, second: ContactId) -> CoreResult<Contact>;

    /// Lists folders.
    async fn list_folders(&self) -> CoreResult<Vec<Folder>>;

    /// Creates or updates a smart folder.
    async fn save_folder_rule(&self, rule: FolderRule) -> CoreResult<Folder>;

    /// Exports a conversation to a file.
    async fn export_chat(
        &self,
        conversation: ConversationId,
        format: ExportFormat,
        path: String,
    ) -> CoreResult<ExportResult>;

    /// Subscribes to events of the core.
    fn subscribe(&self) -> EventReceiver;
}

/// Registers every public type of this module in a specta collection.
pub fn register_types(types: specta::Types) -> specta::Types {
    types
        .register::<CoreErrorCode>()
        .register::<CoreError>()
        .register::<ServerLogin>()
        .register::<SessionInfo>()
        .register::<MediaVariant>()
        .register::<MediaFile>()
        .register::<CoreEvent>()
}
