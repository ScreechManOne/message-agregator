//! Search, folders and export descriptions.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{AccountId, ContactId, ConversationId, FolderId, MessageId, ServiceKind, TimestampMs};

/// Query for the unified search. Every filter is optional; they combine with AND.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
pub struct SearchQuery {
    /// Free text.
    pub text: String,
    /// Only messages from this contact.
    pub from: Option<ContactId>,
    /// Only this service.
    pub service: Option<ServiceKind>,
    /// Only this account.
    pub account: Option<AccountId>,
    /// Only this conversation.
    pub conversation: Option<ConversationId>,
    /// Only messages at or after this time.
    pub after: Option<TimestampMs>,
    /// Only messages before this time.
    pub before: Option<TimestampMs>,
    /// `Some(true)` keeps only messages with attachments.
    pub has_attachments: Option<bool>,
    /// Maximum number of hits.
    pub limit: Option<u32>,
    /// Number of hits to skip.
    pub offset: Option<u32>,
}

/// A search result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct SearchHit {
    /// Conversation containing the message.
    pub conversation: ConversationId,
    /// The matching message.
    pub message: MessageId,
    /// Service of the conversation.
    pub service: ServiceKind,
    /// Text fragment around the match.
    pub snippet: String,
    /// Time of the message.
    pub timestamp: TimestampMs,
    /// Relevance score, higher is better.
    pub score: f32,
}

/// Condition of a smart folder rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RuleCondition {
    /// Conversation belongs to the service.
    Service {
        /// Service.
        service: ServiceKind,
    },
    /// Conversation belongs to the account.
    Account {
        /// Account.
        account: AccountId,
    },
    /// Conversation includes the contact.
    Contact {
        /// Contact.
        contact: ContactId,
    },
    /// Title or last message contains the text.
    TextContains {
        /// Text, case-insensitive.
        text: String,
    },
    /// Conversation has unread messages.
    Unread,
    /// Conversation is pinned.
    Pinned,
}

/// Rule that fills a smart folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct FolderRule {
    /// Folder identifier. `None` when creating a new folder.
    pub id: Option<FolderId>,
    /// Folder name.
    pub name: String,
    /// `true` requires all conditions, `false` any of them.
    pub match_all: bool,
    /// Conditions.
    pub conditions: Vec<RuleCondition>,
}

/// A folder shown in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Folder {
    /// Folder identifier.
    pub id: FolderId,
    /// Folder name.
    pub name: String,
    /// Rule for smart folders; `None` for system folders (inbox, requests).
    pub rule: Option<FolderRule>,
    /// Unread conversations in the folder.
    pub unread_count: u32,
}

/// Format of a chat export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    /// Markdown.
    Markdown,
    /// Self-contained HTML.
    Html,
    /// JSON.
    Json,
}

/// Result of a chat export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ExportResult {
    /// Path of the written file.
    pub path: String,
    /// Number of exported messages.
    pub message_count: u32,
}
