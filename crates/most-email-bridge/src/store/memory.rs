//! In-memory [`Store`] for tests.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use async_trait::async_trait;

use super::{LoginRecord, MessageRecord, RoomRecord, Store};
use crate::error::Result;

#[derive(Debug, Default)]
struct Data {
    logins: HashMap<String, LoginRecord>,
    rooms: Vec<RoomRecord>,
    messages: Vec<MessageRecord>,
    events: HashSet<String>,
}

/// A [`Store`] that keeps everything in memory.
#[derive(Debug, Default)]
pub struct MemoryStore {
    data: Mutex<Data>,
}

impl MemoryStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[async_trait]
impl Store for MemoryStore {
    async fn put_login(&self, login: &LoginRecord) -> Result<()> {
        self.lock()
            .logins
            .insert(login.login_id.clone(), login.clone());
        Ok(())
    }

    async fn login(&self, login_id: &str) -> Result<Option<LoginRecord>> {
        Ok(self.lock().logins.get(login_id).cloned())
    }

    async fn logins(&self) -> Result<Vec<LoginRecord>> {
        let mut all: Vec<_> = self.lock().logins.values().cloned().collect();
        all.sort_by(|a, b| a.login_id.cmp(&b.login_id));
        Ok(all)
    }

    async fn delete_login(&self, login_id: &str) -> Result<()> {
        self.lock().logins.remove(login_id);
        Ok(())
    }

    async fn room(&self, login_id: &str, conv_key: &str) -> Result<Option<RoomRecord>> {
        Ok(self
            .lock()
            .rooms
            .iter()
            .find(|r| r.login_id == login_id && r.conv_key == conv_key)
            .cloned())
    }

    async fn room_by_id(&self, room_id: &str) -> Result<Option<RoomRecord>> {
        Ok(self
            .lock()
            .rooms
            .iter()
            .find(|r| r.room_id == room_id)
            .cloned())
    }

    async fn put_room(&self, room: &RoomRecord) -> Result<()> {
        let mut d = self.lock();
        d.rooms
            .retain(|r| !(r.login_id == room.login_id && r.conv_key == room.conv_key));
        d.rooms.push(room.clone());
        Ok(())
    }

    async fn room_of_messages(
        &self,
        login_id: &str,
        message_ids: &[String],
    ) -> Result<Option<String>> {
        let d = self.lock();
        for id in message_ids {
            if let Some(m) = d
                .messages
                .iter()
                .find(|m| m.login_id == login_id && &m.message_id == id)
            {
                return Ok(Some(m.room_id.clone()));
            }
        }
        Ok(None)
    }

    async fn put_message(&self, msg: &MessageRecord) -> Result<bool> {
        let mut d = self.lock();
        if d.messages
            .iter()
            .any(|m| m.login_id == msg.login_id && m.message_id == msg.message_id)
        {
            return Ok(false);
        }
        d.messages.push(msg.clone());
        Ok(true)
    }

    async fn message(&self, login_id: &str, message_id: &str) -> Result<Option<MessageRecord>> {
        Ok(self
            .lock()
            .messages
            .iter()
            .find(|m| m.login_id == login_id && m.message_id == message_id)
            .cloned())
    }

    async fn message_by_event(
        &self,
        room_id: &str,
        event_id: &str,
    ) -> Result<Option<MessageRecord>> {
        Ok(self
            .lock()
            .messages
            .iter()
            .find(|m| m.room_id == room_id && m.event_id == event_id)
            .cloned())
    }

    async fn last_incoming(&self, room_id: &str) -> Result<Option<MessageRecord>> {
        Ok(self
            .lock()
            .messages
            .iter()
            .rfind(|m| m.room_id == room_id && m.meta.incoming)
            .cloned())
    }

    async fn claim_event(&self, event_id: &str) -> Result<bool> {
        Ok(self.lock().events.insert(event_id.to_owned()))
    }
}
