//! Conversation timeline, history paging and sending (package 5).

pub mod map;
pub mod send;

use std::collections::HashMap;
use std::sync::Arc;

use matrix_sdk::Room;
use matrix_sdk::ruma::{OwnedRoomId, UserId};
use matrix_sdk_ui::timeline::RoomExt;
use matrix_sdk_ui::timeline::{
    EventSendState, EventTimelineItem, MsgLikeKind, Timeline, TimelineDetails, TimelineEventItemId,
    TimelineItemContent,
};
use most_types::{DeliveryStatus, Message, MessageId, TimelinePage};
use tokio::sync::Mutex;

use crate::api::{CoreError, CoreErrorCode, CoreResult};
use map::{ItemContent, MessageMeta, to_message};

/// Upper bound of history requests for one page, so a quiet room cannot loop forever.
const MAX_PAGINATIONS: usize = 20;
/// Events requested from the server per pagination step.
const PAGINATION_STEP: u16 = 30;

/// Live timelines of the rooms the interface has opened.
#[derive(Default)]
pub struct Timelines {
    rooms: Mutex<HashMap<OwnedRoomId, Arc<Timeline>>>,
    send_lock: Mutex<()>,
}

impl std::fmt::Debug for Timelines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Timelines").finish_non_exhaustive()
    }
}

impl Timelines {
    /// Timeline of `room`, created on first use.
    pub async fn get(&self, room: &Room) -> CoreResult<Arc<Timeline>> {
        let mut rooms = self.rooms.lock().await;
        if let Some(timeline) = rooms.get(room.room_id()) {
            return Ok(timeline.clone());
        }
        let timeline = Arc::new(room.timeline().await.map_err(internal)?);
        rooms.insert(room.room_id().to_owned(), timeline.clone());
        Ok(timeline)
    }

    /// Queues a message and returns its local echo, see [`send::send`].
    pub async fn send(
        &self,
        room: &Room,
        own_user: &UserId,
        own_name: Option<String>,
        message: most_types::OutgoingMessage,
    ) -> CoreResult<Message> {
        send::send(&self.send_lock, room, own_user, own_name, message).await
    }

    /// Forgets all timelines (logout).
    pub async fn clear(&self) {
        self.rooms.lock().await.clear();
    }

    /// Loads a page of history: up to `limit` messages older than `before`.
    pub async fn page(
        &self,
        room: &Room,
        own_user: &UserId,
        before: Option<&MessageId>,
        limit: u32,
    ) -> CoreResult<TimelinePage> {
        let limit = limit.clamp(1, 200) as usize;
        let timeline = self.get(room).await?;
        let mut reached_start = false;
        let mut rounds = 0;
        loop {
            let messages = messages_of(&timeline, own_user).await;
            let end = match before {
                Some(id) => messages
                    .iter()
                    .position(|m| &m.id == id)
                    .ok_or_else(|| CoreError::not_found(format!("message {id}")))?,
                None => messages.len(),
            };
            if end >= limit || reached_start || rounds >= MAX_PAGINATIONS {
                let start = end.saturating_sub(limit);
                return Ok(TimelinePage {
                    messages: messages[start..end].to_vec(),
                    has_more: start > 0 || !reached_start,
                });
            }
            rounds += 1;
            reached_start = timeline
                .paginate_backwards(PAGINATION_STEP)
                .await
                .map_err(|e| CoreError::new(CoreErrorCode::Network, e.to_string()))?;
        }
    }

    /// Adds or removes the user's reaction `emoji` on `message`.
    pub async fn react(
        &self,
        room: &Room,
        own_user: &UserId,
        message: &MessageId,
        emoji: &str,
        present: bool,
    ) -> CoreResult<()> {
        let timeline = self.get(room).await?;
        let messages = messages_of(&timeline, own_user).await;
        let current = messages
            .iter()
            .find(|m| &m.id == message)
            .ok_or_else(|| CoreError::not_found(format!("message {message}")))?;
        let has = current
            .reactions
            .iter()
            .any(|r| r.emoji == emoji && r.by_me);
        if has == present {
            return Ok(());
        }
        let item_id = match matrix_sdk::ruma::EventId::parse(message.as_str()) {
            Ok(event_id) => TimelineEventItemId::EventId(event_id),
            Err(_) => TimelineEventItemId::TransactionId(message.as_str().into()),
        };
        timeline
            .toggle_reaction(&item_id, emoji)
            .await
            .map_err(internal)?;
        Ok(())
    }
}

/// All messages currently in the timeline, oldest first.
pub async fn messages_of(timeline: &Timeline, own_user: &UserId) -> Vec<Message> {
    timeline
        .items()
        .await
        .iter()
        .filter_map(|item| item.as_event())
        .filter_map(|event| item_to_message(timeline.room().room_id().as_str(), event, own_user))
        .collect()
}

/// Converts a timeline item; `None` for items that are not messages (membership changes,
/// polls and other state).
pub fn item_to_message(
    room_id: &str,
    item: &EventTimelineItem,
    own_user: &UserId,
) -> Option<Message> {
    let TimelineItemContent::MsgLike(msg) = item.content() else {
        return None;
    };
    let json;
    let content = match &msg.kind {
        MsgLikeKind::Message(message) => {
            json = serde_json::to_value(message.msgtype()).ok()?;
            ItemContent::Message(&json)
        }
        MsgLikeKind::Sticker(sticker) => {
            let mut value = serde_json::to_value(sticker.content()).ok()?;
            value["msgtype"] = "m.sticker".into();
            json = value;
            ItemContent::Message(&json)
        }
        MsgLikeKind::Redacted => ItemContent::Redacted,
        MsgLikeKind::UnableToDecrypt(_) => ItemContent::Undecryptable,
        _ => return None,
    };
    let id = match (item.event_id(), item.transaction_id()) {
        (Some(event_id), _) => event_id.to_string(),
        (None, Some(txn)) => txn.to_string(),
        (None, None) => return None,
    };
    let sender_name = match item.sender_profile() {
        TimelineDetails::Ready(profile) => profile.display_name.clone(),
        _ => None,
    };
    let is_self = item.sender() == own_user;
    let meta = MessageMeta {
        id,
        conversation: room_id.to_owned(),
        sender_id: item.sender().to_string(),
        sender_name,
        is_self,
        timestamp_ms: i64::from(item.timestamp().0),
        reply_to: msg.in_reply_to.as_ref().map(|r| r.event_id.to_string()),
        reactions: msg
            .reactions
            .iter()
            .map(|(key, senders)| {
                (
                    key.clone(),
                    senders.keys().map(ToString::to_string).collect(),
                )
            })
            .collect(),
        edited: matches!(&msg.kind, MsgLikeKind::Message(m) if m.is_edited()),
        status: status_of(item, is_self),
        own_user: Some(own_user.to_string()),
    };
    Some(to_message(meta, content))
}

fn status_of(item: &EventTimelineItem, is_self: bool) -> DeliveryStatus {
    match item.send_state() {
        Some(EventSendState::NotSentYet { progress: None }) => DeliveryStatus::Queued,
        Some(EventSendState::NotSentYet { progress: Some(_) }) => DeliveryStatus::Sending,
        Some(EventSendState::SendingFailed { .. }) => DeliveryStatus::Failed,
        Some(EventSendState::Sent { .. }) => DeliveryStatus::Sent,
        None if !is_self => DeliveryStatus::Delivered,
        None => {
            let read = item
                .read_receipts()
                .keys()
                .any(|user| user.as_str() != item.sender().as_str());
            if read {
                DeliveryStatus::Read
            } else {
                DeliveryStatus::Sent
            }
        }
    }
}

pub(crate) fn internal(err: impl std::fmt::Display) -> CoreError {
    CoreError::new(CoreErrorCode::Internal, err.to_string())
}
