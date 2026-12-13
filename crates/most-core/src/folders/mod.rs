//! Smart folders and the «Запросы» (requests) folder (package 6).
//!
//! A folder is either a system folder (Входящие, Запросы, Без ответа больше суток) or a smart
//! folder defined by a [`FolderRule`]. [`FolderEngine`] holds the user's rules plus the
//! built-in smart folders and decides which folders a conversation belongs to.

mod requests;

use std::collections::HashSet;

use most_types::{
    AccountId, Contact, ContactId, Conversation, ConversationKind, Folder, FolderId, FolderRule,
    RuleCondition, ServiceKind, TimestampMs,
};
use serde::{Deserialize, Serialize};

pub use requests::{RequestBook, RequestReason, RequestSignals, classify_request};

/// Id of the inbox: every conversation that is not a pending request.
pub const INBOX: &str = "inbox";
/// Id of the folder with messages from strangers and group invitations.
pub const REQUESTS: &str = "requests";
/// Id of the built-in folder of pinned conversations.
pub const IMPORTANT: &str = "important";
/// Id of the built-in folder of business channels.
pub const WORK: &str = "work";
/// Id of the built-in folder for family, empty until the user adds contacts to its rule.
pub const FAMILY: &str = "family";
/// Id of the system folder of chats waiting for the user's answer for over a day.
pub const UNANSWERED: &str = "unanswered";

/// How long an incoming message may wait before the chat counts as unanswered.
pub const UNANSWERED_AFTER_MS: i64 = 24 * 60 * 60 * 1000;

/// Everything the engine needs to know about one conversation.
#[derive(Debug, Clone, Copy)]
pub struct ConversationView<'a> {
    /// The conversation.
    pub conversation: &'a Conversation,
    /// Contacts taking part in it.
    pub contacts: &'a [ContactId],
    /// Whether the last message was written by the user. `None` for an empty chat.
    pub last_from_self: Option<bool>,
}

/// Errors of folder operations.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FolderError {
    /// No such folder.
    #[error("folder {0} not found")]
    NotFound(FolderId),
    /// System and built-in folders cannot be changed or deleted this way.
    #[error("folder {0} is built in and cannot be changed")]
    BuiltIn(FolderId),
    /// The folder name is empty.
    #[error("folder name must not be empty")]
    EmptyName,
}

/// Storable state of a [`FolderEngine`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FolderEngineState {
    rules: Vec<FolderRule>,
    /// Edits of the built-in smart folders (important, work, family), by id.
    overrides: Vec<FolderRule>,
    next_seq: u64,
}

/// Decides folder membership.
#[derive(Debug, Clone, Default)]
pub struct FolderEngine {
    state: FolderEngineState,
}

fn builtin_rule(id: &str) -> Option<FolderRule> {
    let (name, match_all, conditions) = match id {
        IMPORTANT => ("Важные", false, vec![RuleCondition::Pinned]),
        WORK => (
            "Работа",
            false,
            ServiceKind::ALL
                .into_iter()
                .filter(|s| s.is_business())
                .map(|service| RuleCondition::Service { service })
                .collect(),
        ),
        FAMILY => ("Семья", false, Vec::new()),
        _ => return None,
    };
    Some(FolderRule {
        id: Some(FolderId::new(id)),
        name: name.into(),
        match_all,
        conditions,
    })
}

const SMART_BUILTINS: [&str; 3] = [IMPORTANT, WORK, FAMILY];

fn is_system(id: &str) -> bool {
    matches!(id, INBOX | REQUESTS | UNANSWERED)
}

/// Checks one rule against a conversation. A rule without conditions matches nothing.
pub fn matches_rule(rule: &FolderRule, view: &ConversationView<'_>) -> bool {
    if rule.conditions.is_empty() {
        return false;
    }
    let check = |c: &RuleCondition| condition_holds(c, view);
    if rule.match_all {
        rule.conditions.iter().all(check)
    } else {
        rule.conditions.iter().any(check)
    }
}

fn condition_holds(condition: &RuleCondition, view: &ConversationView<'_>) -> bool {
    let conv = view.conversation;
    match condition {
        RuleCondition::Service { service } => conv.service == *service,
        RuleCondition::Account { account } => conv.account == *account,
        RuleCondition::Contact { contact } => view.contacts.contains(contact),
        RuleCondition::TextContains { text } => {
            let needle = text.to_lowercase();
            !needle.is_empty()
                && (conv.title.to_lowercase().contains(&needle)
                    || conv
                        .last_message_preview
                        .as_deref()
                        .is_some_and(|p| p.to_lowercase().contains(&needle)))
        }
        RuleCondition::Unread => conv.unread_count > 0,
        RuleCondition::Pinned => conv.pinned,
    }
}

/// Whether an incoming message has been waiting for an answer for more than a day.
pub fn is_unanswered(view: &ConversationView<'_>, now: TimestampMs) -> bool {
    let conv = view.conversation;
    view.last_from_self == Some(false)
        && !conv.is_request
        && conv.kind != ConversationKind::Channel
        && now.0 - conv.last_activity.0 > UNANSWERED_AFTER_MS
}

impl FolderEngine {
    /// Creates an engine with only the built-in folders.
    pub fn new() -> Self {
        Self::default()
    }

    /// Restores an engine saved with [`state`](Self::state).
    pub fn from_state(state: FolderEngineState) -> Self {
        Self { state }
    }

    /// State to persist.
    pub fn state(&self) -> &FolderEngineState {
        &self.state
    }

    fn builtin(&self, id: &str) -> Option<FolderRule> {
        self.state
            .overrides
            .iter()
            .find(|r| r.id.as_ref().is_some_and(|i| i.as_str() == id))
            .cloned()
            .or_else(|| builtin_rule(id))
    }

    /// Every smart-folder rule in effect: built-ins first, then the user's.
    pub fn rules(&self) -> Vec<FolderRule> {
        SMART_BUILTINS
            .iter()
            .filter_map(|id| self.builtin(id))
            .chain(self.state.rules.iter().cloned())
            .collect()
    }

    /// Creates a folder, or updates the one named by `rule.id`. Built-in smart folders
    /// (important, work, family) may be edited; system folders may not.
    pub fn save_rule(&mut self, mut rule: FolderRule) -> Result<Folder, FolderError> {
        let name = rule.name.trim().to_owned();
        if name.is_empty() {
            return Err(FolderError::EmptyName);
        }
        rule.name = name;
        match rule.id.clone() {
            None => {
                self.state.next_seq += 1;
                let id = FolderId::new(format!("folder-{}", self.state.next_seq));
                rule.id = Some(id);
                self.state.rules.push(rule.clone());
            }
            Some(id) if is_system(id.as_str()) => return Err(FolderError::BuiltIn(id)),
            Some(id) if SMART_BUILTINS.contains(&id.as_str()) => {
                self.state.overrides.retain(|r| r.id.as_ref() != Some(&id));
                self.state.overrides.push(rule.clone());
            }
            Some(id) => {
                let slot = self
                    .state
                    .rules
                    .iter_mut()
                    .find(|r| r.id.as_ref() == Some(&id))
                    .ok_or(FolderError::NotFound(id))?;
                *slot = rule.clone();
            }
        }
        Ok(Folder {
            id: rule.id.clone().unwrap_or_else(|| FolderId::new("")),
            name: rule.name.clone(),
            rule: Some(rule),
            unread_count: 0,
        })
    }

    /// Deletes a user folder.
    pub fn delete(&mut self, id: &FolderId) -> Result<(), FolderError> {
        if is_system(id.as_str()) || SMART_BUILTINS.contains(&id.as_str()) {
            return Err(FolderError::BuiltIn(id.clone()));
        }
        let before = self.state.rules.len();
        self.state.rules.retain(|r| r.id.as_ref() != Some(id));
        if self.state.rules.len() == before {
            return Err(FolderError::NotFound(id.clone()));
        }
        Ok(())
    }

    /// Folders a conversation belongs to. Pending requests live only in «Запросы»; every
    /// other conversation is in the inbox plus any smart folder whose rule matches.
    pub fn classify(&self, view: &ConversationView<'_>, now: TimestampMs) -> Vec<FolderId> {
        if view.conversation.is_request {
            return vec![FolderId::new(REQUESTS)];
        }
        let mut out = vec![FolderId::new(INBOX)];
        for rule in self.rules() {
            if let Some(id) = &rule.id
                && matches_rule(&rule, view)
            {
                out.push(id.clone());
            }
        }
        if is_unanswered(view, now) {
            out.push(FolderId::new(UNANSWERED));
        }
        out
    }

    /// Writes the result of [`classify`](Self::classify) into `conversation.folders`.
    pub fn apply(
        &self,
        conversation: &mut Conversation,
        contacts: &[ContactId],
        last_from_self: Option<bool>,
        now: TimestampMs,
    ) {
        let folders = self.classify(
            &ConversationView {
                conversation,
                contacts,
                last_from_self,
            },
            now,
        );
        conversation.folders = folders;
    }

    /// All folders for the sidebar with the number of conversations that have unread
    /// messages, in display order: inbox, requests, unanswered, built-ins, user folders.
    pub fn list(&self, views: &[ConversationView<'_>], now: TimestampMs) -> Vec<Folder> {
        let mut unread: std::collections::HashMap<FolderId, u32> = Default::default();
        for view in views {
            if view.conversation.unread_count == 0 {
                continue;
            }
            for id in self.classify(view, now) {
                *unread.entry(id).or_default() += 1;
            }
        }
        let count = |id: &str| unread.get(&FolderId::new(id)).copied().unwrap_or(0);
        let system = |id: &str, name: &str| Folder {
            id: FolderId::new(id),
            name: name.into(),
            rule: None,
            unread_count: count(id),
        };
        let mut out = vec![
            system(INBOX, "Входящие"),
            system(REQUESTS, "Запросы"),
            system(UNANSWERED, "Без ответа больше суток"),
        ];
        let mut seen = HashSet::new();
        for rule in self.rules() {
            let Some(id) = rule.id.clone() else { continue };
            if !seen.insert(id.clone()) {
                continue;
            }
            out.push(Folder {
                unread_count: count(id.as_str()),
                name: rule.name.clone(),
                rule: Some(rule),
                id,
            });
        }
        out
    }
}

/// Helper for callers that only have contacts and account ids at hand.
pub fn contacts_of(
    contacts: &[Contact],
    account: &AccountId,
    external_ids: &[&str],
) -> Vec<ContactId> {
    contacts
        .iter()
        .filter(|c| {
            c.identities
                .iter()
                .any(|i| &i.account == account && external_ids.contains(&i.external_id.as_str()))
        })
        .map(|c| c.id.clone())
        .collect()
}

#[cfg(test)]
mod tests;
