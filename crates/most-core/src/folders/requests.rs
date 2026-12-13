//! The «Запросы» folder: messages from strangers and invitations to new groups.

use std::collections::BTreeSet;

use most_types::{Conversation, ConversationId, ConversationKind, FolderId};
use serde::{Deserialize, Serialize};

use super::REQUESTS;

/// Why a conversation is a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RequestReason {
    /// Someone the user has never met writes first.
    UnknownSender,
    /// An invitation to a group or channel the user has not joined yet.
    GroupInvite,
}

/// What the core knows about a conversation when it decides whether it is a request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RequestSignals {
    /// The other person is a known contact (in the address book of the service, or already
    /// merged into a contact the user talked to).
    pub sender_known: bool,
    /// The user has written in this conversation at least once.
    pub has_outgoing: bool,
    /// The service reports this as an invitation, not a joined chat.
    pub is_invite: bool,
}

/// Classifies a conversation. Email is never a request: strangers writing by mail is normal
/// and spam handling is the mail server's job.
pub fn classify_request(kind: ConversationKind, signals: RequestSignals) -> Option<RequestReason> {
    match kind {
        ConversationKind::EmailThread => None,
        _ if signals.is_invite => Some(RequestReason::GroupInvite),
        ConversationKind::Direct if !signals.sender_known && !signals.has_outgoing => {
            Some(RequestReason::UnknownSender)
        }
        _ => None,
    }
}

/// Remembers which requests the user has accepted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestBook {
    accepted: BTreeSet<ConversationId>,
}

impl RequestBook {
    /// Creates an empty book.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the conversation is waiting in «Запросы». Accepted ones are not.
    pub fn is_pending(
        &self,
        id: &ConversationId,
        kind: ConversationKind,
        signals: RequestSignals,
    ) -> Option<RequestReason> {
        if self.accepted.contains(id) {
            return None;
        }
        classify_request(kind, signals)
    }

    /// Accepts a request: the conversation moves to the inbox and never comes back.
    /// Returns `false` if it was already accepted.
    pub fn accept(&mut self, id: &ConversationId) -> bool {
        self.accepted.insert(id.clone())
    }

    /// Whether the user accepted the conversation.
    pub fn is_accepted(&self, id: &ConversationId) -> bool {
        self.accepted.contains(id)
    }

    /// Sets `is_request` and the requests folder on a conversation from fresh signals.
    /// Returns the reason when the conversation is a pending request.
    pub fn apply(
        &self,
        conversation: &mut Conversation,
        signals: RequestSignals,
    ) -> Option<RequestReason> {
        let reason = self.is_pending(&conversation.id, conversation.kind, signals);
        conversation.is_request = reason.is_some();
        let requests = FolderId::new(REQUESTS);
        conversation.folders.retain(|f| *f != requests);
        if reason.is_some() {
            conversation.folders = vec![requests];
        }
        reason
    }
}
