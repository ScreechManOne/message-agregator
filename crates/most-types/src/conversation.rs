//! Conversations and the filter used to list them.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{AccountId, ConversationId, FolderId, MediaId, ServiceKind, TimestampMs};

/// Kind of a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ConversationKind {
    /// One-to-one chat.
    Direct,
    /// Group chat.
    Group,
    /// Broadcast channel.
    Channel,
    /// Email thread.
    EmailThread,
}

/// A conversation in the unified inbox, always tied to one service and one account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct Conversation {
    /// Conversation identifier.
    pub id: ConversationId,
    /// Title: contact name, group name or email subject.
    pub title: String,
    /// Avatar media handle, if any.
    pub avatar: Option<MediaId>,
    /// Source service (drives the service badge in the UI).
    pub service: ServiceKind,
    /// Account through which the conversation exists.
    pub account: AccountId,
    /// Kind of conversation.
    pub kind: ConversationKind,
    /// Short plain-text preview of the last message.
    pub last_message_preview: Option<String>,
    /// Time of the last activity, used for sorting.
    pub last_activity: TimestampMs,
    /// Number of unread messages.
    pub unread_count: u32,
    /// Pinned to the top of the list.
    pub pinned: bool,
    /// Message request from an unknown sender (goes to the "Requests" folder).
    pub is_request: bool,
    /// Folders this conversation belongs to (smart folders and system folders).
    pub folders: Vec<FolderId>,
}

/// Filter for `list_conversations`. Empty fields mean "no restriction".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ConversationFilter {
    /// Only conversations in this folder.
    pub folder: Option<FolderId>,
    /// Only this service.
    pub service: Option<ServiceKind>,
    /// Only this account.
    pub account: Option<AccountId>,
    /// Only conversations with unread messages.
    pub unread_only: bool,
    /// `Some(true)` returns only message requests, `Some(false)` hides them, `None` shows all.
    pub requests: Option<bool>,
    /// Page size; `None` lets the core choose.
    pub limit: Option<u32>,
    /// Number of conversations to skip.
    pub offset: Option<u32>,
}
