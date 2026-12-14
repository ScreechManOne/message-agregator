//! Local services of the core: full-text search, the contact book, folders and export.
//!
//! The pieces live in [`crate::search`], [`crate::contacts`], [`crate::folders`] and
//! [`crate::export`]; this module owns one instance of each, keeps them in step with what the
//! sync delivers and saves what must survive a restart (contacts and folder rules) as JSON.
//! The search index is kept on disk by tantivy and falls back to RAM if it cannot be opened.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use most_types::{
    Contact, ContactId, Conversation, ConversationId, Folder, FolderRule, Identity,
    MergeSuggestion, Message, SearchHit, SearchQuery, TimestampMs,
};
use serde::{Serialize, de::DeserializeOwned};

use crate::api::{CoreError, CoreErrorCode, CoreResult};
use crate::contacts::{ContactBook, ContactBookState};
use crate::folders::{ConversationView, FolderEngine, FolderEngineState};
use crate::search::{MessageContext, SearchIndex};

/// What the folder rules need to know about one conversation besides its own fields.
#[derive(Debug, Clone, Default)]
struct ChatFacts {
    contacts: Vec<ContactId>,
    last_from_self: Option<(TimestampMs, bool)>,
}

/// Search, contacts and folders of one running core.
pub struct LocalServices {
    dir: PathBuf,
    search: SearchIndex,
    contacts: Mutex<ContactBook>,
    folders: Mutex<FolderEngine>,
    chats: Mutex<HashMap<ConversationId, ChatFacts>>,
    snoozed: Mutex<HashMap<ConversationId, i64>>,
}

impl std::fmt::Debug for LocalServices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalServices").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> CoreResult<MutexGuard<'_, T>> {
    mutex
        .lock()
        .map_err(|_| CoreError::new(CoreErrorCode::Internal, "internal lock poisoned"))
}

fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save<T: Serialize>(path: &Path, value: &T) {
    let write = || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(value)?)?;
        std::fs::rename(tmp, path)
    };
    if let Err(error) = write() {
        tracing::warn!(%error, path = %path.display(), "cannot save local data");
    }
}

impl LocalServices {
    /// Opens the services inside `dir`, creating it when needed.
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        let search = SearchIndex::open_in_dir(&dir.join("search")).unwrap_or_else(|error| {
            tracing::warn!(%error, "search index unavailable on disk, using memory");
            SearchIndex::in_ram().expect("a RAM search index always opens")
        });
        let contacts: ContactBookState = load(&dir.join("contacts.json"));
        let folders: FolderEngineState = load(&dir.join("folders.json"));
        Self {
            search,
            contacts: Mutex::new(ContactBook::from_state(contacts)),
            folders: Mutex::new(FolderEngine::from_state(folders)),
            chats: Mutex::default(),
            snoozed: Mutex::new(load(&dir.join("snoozed.json"))),
            dir,
        }
    }

    /// Forgets everything (logout): the index is emptied and the files are deleted.
    pub fn clear(&self) {
        let _ = std::fs::remove_file(self.dir.join("contacts.json"));
        let _ = std::fs::remove_file(self.dir.join("folders.json"));
        let _ = std::fs::remove_file(self.dir.join("snoozed.json"));
        if let Ok(mut snoozed) = self.snoozed.lock() {
            snoozed.clear();
        }
        if let Ok(mut book) = self.contacts.lock() {
            *book = ContactBook::default();
        }
        if let Ok(mut engine) = self.folders.lock() {
            *engine = FolderEngine::default();
        }
        if let Ok(mut chats) = self.chats.lock() {
            chats.clear();
        }
    }

    /// Indexes messages of one conversation and learns their senders.
    pub fn observe(&self, conversation: &Conversation, messages: &[Message]) {
        if messages.is_empty() {
            return;
        }
        let ctx = MessageContext {
            service: conversation.service,
            account: conversation.account.clone(),
        };
        let mut new_contacts = false;
        if let (Ok(mut book), Ok(mut chats)) = (self.contacts.lock(), self.chats.lock()) {
            let mut facts = chats.remove(&conversation.id).unwrap_or_default();
            for message in messages {
                if !message.sender.is_self && !message.sender.external_id.is_empty() {
                    let before = book.list().len();
                    let id = book.observe(
                        &message.sender.display_name,
                        Identity {
                            service: conversation.service,
                            account: conversation.account.clone(),
                            external_id: message.sender.external_id.clone(),
                            handle: None,
                        },
                    );
                    new_contacts |= book.list().len() != before;
                    if !facts.contacts.contains(&id) {
                        facts.contacts.push(id);
                    }
                }
                if facts
                    .last_from_self
                    .is_none_or(|(at, _)| message.timestamp >= at)
                {
                    facts.last_from_self = Some((message.timestamp, message.sender.is_self));
                }
            }
            chats.insert(conversation.id.clone(), facts);
            if new_contacts {
                save(&self.dir.join("contacts.json"), book.state());
            }
        }
        let pairs: Vec<_> = messages.iter().map(|m| (m, &ctx)).collect();
        if let Err(error) = self.search.index_messages(pairs) {
            tracing::warn!(%error, "cannot index messages");
        }
    }

    /// Hides a conversation until `until`; `None` brings it back.
    pub fn snooze(&self, conversation: &ConversationId, until: Option<TimestampMs>) {
        if let Ok(mut snoozed) = self.snoozed.lock() {
            match until {
                Some(until) => snoozed.insert(conversation.clone(), until.0),
                None => snoozed.remove(conversation),
            };
            save(&self.dir.join("snoozed.json"), &*snoozed);
        }
    }

    /// Whether the conversation is snoozed right now. Expired snoozes are dropped.
    pub fn is_snoozed(&self, conversation: &ConversationId) -> bool {
        let Ok(mut snoozed) = self.snoozed.lock() else {
            return false;
        };
        let now = TimestampMs::now().0;
        match snoozed.get(conversation) {
            Some(&until) if until > now => true,
            Some(_) => {
                snoozed.remove(conversation);
                save(&self.dir.join("snoozed.json"), &*snoozed);
                false
            }
            None => false,
        }
    }

    /// Full-text search.
    pub fn search(&self, query: &SearchQuery) -> CoreResult<Vec<SearchHit>> {
        self.search
            .search(query)
            .map_err(|e| CoreError::new(CoreErrorCode::Internal, e.to_string()))
    }

    /// All contacts.
    pub fn contacts(&self) -> CoreResult<Vec<Contact>> {
        Ok(lock(&self.contacts)?.list())
    }

    /// Suggested merges of contacts.
    pub fn suggest_merges(&self) -> CoreResult<Vec<MergeSuggestion>> {
        Ok(lock(&self.contacts)?.suggest_merges())
    }

    /// Merges two contacts.
    pub fn merge_contacts(&self, first: &ContactId, second: &ContactId) -> CoreResult<Contact> {
        let mut book = lock(&self.contacts)?;
        let merged = book
            .merge(first, second)
            .map_err(|e| CoreError::new(CoreErrorCode::InvalidInput, e.to_string()))?;
        save(&self.dir.join("contacts.json"), book.state());
        Ok(merged)
    }

    /// Fills `folders` of every conversation.
    pub fn classify(&self, conversations: &mut [Conversation]) {
        let (Ok(engine), Ok(chats)) = (self.folders.lock(), self.chats.lock()) else {
            return;
        };
        let now = TimestampMs::now();
        let none = ChatFacts::default();
        for conversation in conversations {
            let facts = chats.get(&conversation.id).unwrap_or(&none);
            engine.apply(
                conversation,
                &facts.contacts,
                facts.last_from_self.map(|(_, own)| own),
                now,
            );
        }
    }

    /// Folders for the sidebar with unread counters, computed from `conversations`.
    pub fn folders(&self, conversations: &[Conversation]) -> CoreResult<Vec<Folder>> {
        let engine = lock(&self.folders)?;
        let chats = lock(&self.chats)?;
        let none = ChatFacts::default();
        let views: Vec<_> = conversations
            .iter()
            .map(|conversation| {
                let facts = chats.get(&conversation.id).unwrap_or(&none);
                ConversationView {
                    conversation,
                    contacts: &facts.contacts,
                    last_from_self: facts.last_from_self.map(|(_, own)| own),
                }
            })
            .collect();
        Ok(engine.list(&views, TimestampMs::now()))
    }

    /// Creates or changes a user folder.
    pub fn save_folder_rule(&self, rule: FolderRule) -> CoreResult<Folder> {
        let mut engine = lock(&self.folders)?;
        let folder = engine
            .save_rule(rule)
            .map_err(|e| CoreError::new(CoreErrorCode::InvalidInput, e.to_string()))?;
        save(&self.dir.join("folders.json"), engine.state());
        Ok(folder)
    }
}

#[cfg(test)]
mod tests {
    use most_types::{
        AccountId, ConversationKind, DeliveryStatus, MessageBody, MessageId, Participant,
        ServiceKind,
    };

    use super::*;

    fn conversation(id: &str) -> Conversation {
        Conversation {
            id: ConversationId::new(id),
            title: id.into(),
            avatar: None,
            service: ServiceKind::Telegram,
            account: AccountId::new("tg"),
            kind: ConversationKind::Direct,
            last_message_preview: None,
            last_activity: TimestampMs(1),
            unread_count: 1,
            pinned: false,
            is_request: false,
            folders: vec![],
        }
    }

    fn message(id: &str, chat: &str, from: &str, own: bool, at: i64, text: &str) -> Message {
        Message {
            id: MessageId::new(id),
            conversation: ConversationId::new(chat),
            sender: Participant {
                contact: None,
                display_name: from.into(),
                external_id: from.into(),
                is_self: own,
            },
            timestamp: TimestampMs(at),
            body: MessageBody::Text { text: text.into() },
            reply_to: None,
            reactions: vec![],
            edited: false,
            status: DeliveryStatus::Delivered,
        }
    }

    #[test]
    fn messages_become_searchable_and_senders_contacts() {
        let dir = tempfile::tempdir().unwrap();
        let services = LocalServices::open(dir.path());
        let chat = conversation("!a:x");
        services.observe(
            &chat,
            &[
                message("$1", "!a:x", "@ann:x", false, 10, "invoice for March"),
                message("$2", "!a:x", "@me:x", true, 20, "thanks"),
            ],
        );
        let query = SearchQuery {
            text: "invoice".into(),
            ..Default::default()
        };
        assert_eq!(services.search(&query).unwrap().len(), 1);
        assert_eq!(services.contacts().unwrap().len(), 1);
        // Contacts survive a restart.
        drop(services);
        let again = LocalServices::open(dir.path());
        assert_eq!(again.contacts().unwrap().len(), 1);
    }

    #[test]
    fn unanswered_folder_follows_the_last_message() {
        let dir = tempfile::tempdir().unwrap();
        let services = LocalServices::open(dir.path());
        let chat = conversation("!a:x");
        let old = TimestampMs::now().0 - 3 * 24 * 60 * 60 * 1000;
        services.observe(
            &chat,
            &[message("$1", "!a:x", "@ann:x", false, old, "hello?")],
        );
        let mut list = vec![chat];
        services.classify(&mut list);
        assert!(list[0].folders.iter().any(|f| f.as_str() == "unanswered"));
        let folders = services.folders(&list).unwrap();
        assert!(
            folders
                .iter()
                .any(|f| f.id.as_str() == "unanswered" && f.unread_count == 1)
        );
    }

    #[test]
    fn snooze_expires() {
        let dir = tempfile::tempdir().unwrap();
        let services = LocalServices::open(dir.path());
        let id = ConversationId::new("!a:x");
        services.snooze(&id, Some(TimestampMs(TimestampMs::now().0 + 60_000)));
        assert!(services.is_snoozed(&id));
        services.snooze(&id, Some(TimestampMs(1)));
        assert!(!services.is_snoozed(&id));
        services.snooze(&id, Some(TimestampMs(TimestampMs::now().0 + 60_000)));
        services.snooze(&id, None);
        assert!(!services.is_snoozed(&id));
    }
}
