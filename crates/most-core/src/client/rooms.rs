//! Rooms as [`Conversation`]s.

use matrix_sdk::Room;
use matrix_sdk::RoomState;
use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::events::tag::TagName;
use matrix_sdk_base::latest_event::LatestEventValue;
use most_types::{
    AccountId, Conversation, ConversationId, ConversationKind, MediaId, ServiceKind, TimestampMs,
};
use serde_json::Value;

use super::bridge::{BRIDGE_EVENT_TYPES, BridgeInfo, bridge_info};
use crate::store::{BridgeCache, Cached};
use crate::timeline::map::preview_of_event;

/// Account id used for rooms that no bridge owns (plain Matrix rooms).
pub const MATRIX_ACCOUNT: &str = "matrix";

/// Reads the bridge announcement from the state the SDK already has.
pub async fn local_bridge(room: &Room) -> Option<BridgeInfo> {
    for event_type in BRIDGE_EVENT_TYPES {
        let Ok(events) = room
            .get_state_events(StateEventType::from(event_type))
            .await
        else {
            continue;
        };
        for event in events {
            let raw = match &event {
                RawAnySyncOrStrippedState::Sync(raw) => raw.json().get(),
                RawAnySyncOrStrippedState::Stripped(raw) => raw.json().get(),
            };
            if let Some(info) = content_of(raw).as_ref().and_then(bridge_info) {
                return Some(info);
            }
        }
    }
    None
}

fn content_of(raw: &str) -> Option<Value> {
    serde_json::from_str::<Value>(raw)
        .ok()?
        .get("content")
        .cloned()
}

/// Asks the server for the room's state and reads the bridge announcement from it.
/// `Err` means the server could not be asked (nothing is learned from that).
async fn fetch_bridge(room: &Room) -> Result<Option<BridgeInfo>, matrix_sdk::Error> {
    use matrix_sdk::ruma::api::client::state::get_state_events::v3::Request;
    let response = room
        .client()
        .send(Request::new(room.room_id().to_owned()))
        .await?;
    for event in response.room_state {
        let Ok(value) = serde_json::from_str::<Value>(event.json().get()) else {
            continue;
        };
        let kind = value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if BRIDGE_EVENT_TYPES.contains(&kind)
            && let Some(info) = value.get("content").and_then(bridge_info)
        {
            return Ok(Some(info));
        }
    }
    Ok(None)
}

/// The bridge of a room: from the cache, from local state, or from the server (once).
pub async fn room_bridge(room: &Room, cache: &BridgeCache) -> Option<BridgeInfo> {
    let now = TimestampMs::now().0;
    let id = room.room_id().as_str();
    if let Cached::Known(info) = cache.get(id, now) {
        return info;
    }
    if let Some(info) = local_bridge(room).await {
        cache.put(id, Some(&info), now);
        return Some(info);
    }
    // Invitations cannot be read from the server; they are looked at again once joined.
    if room.state() != RoomState::Joined {
        return None;
    }
    match fetch_bridge(room).await {
        Ok(info) => {
            cache.put(id, info.as_ref(), now);
            info
        }
        Err(_) => None,
    }
}

/// Builds the [`Conversation`] of a room.
pub async fn conversation_of(room: &Room, cache: &BridgeCache) -> Conversation {
    let bridge = room_bridge(room, cache).await;
    let service = bridge.as_ref().map_or(ServiceKind::Matrix, |b| b.service);
    let account = bridge
        .as_ref()
        .map_or_else(|| MATRIX_ACCOUNT.to_owned(), |b| b.protocol.clone());

    let title = match room.display_name().await {
        Ok(name) => name.to_string(),
        Err(_) => room.room_id().to_string(),
    };
    let kind = if service == ServiceKind::Email {
        ConversationKind::EmailThread
    } else if room.is_direct().await.unwrap_or(false) {
        ConversationKind::Direct
    } else {
        ConversationKind::Group
    };

    let (preview, activity) = latest_preview(room);
    let unread = room
        .num_unread_messages()
        .max(room.num_unread_notifications()) as u32;
    let tags = room.tags().await.ok().flatten();
    let has_tag = |name: &TagName| tags.as_ref().is_some_and(|t| t.contains_key(name));
    let pinned = has_tag(&TagName::Favorite);
    // Archive is the low-priority tag; the app shows it as the `archived` folder.
    let folders = if has_tag(&TagName::LowPriority) {
        vec![most_types::FolderId::new(crate::api::ARCHIVED_FOLDER)]
    } else {
        Vec::new()
    };

    Conversation {
        id: ConversationId::new(room.room_id().as_str()),
        title,
        avatar: room.avatar_url().map(|url| MediaId::new(url.as_str())),
        service,
        account: AccountId::new(account),
        kind,
        last_message_preview: preview,
        last_activity: TimestampMs(activity),
        unread_count: unread,
        pinned,
        is_request: room.state() == RoomState::Invited,
        folders,
    }
}

/// Preview text and timestamp (ms) of the newest event of a room.
fn latest_preview(room: &Room) -> (Option<String>, i64) {
    let value = room.latest_event();
    let timestamp = value.timestamp().map(|ts| i64::from(ts.0)).unwrap_or(0);
    let preview = match &value {
        LatestEventValue::Remote(event) => serde_json::from_str::<Value>(event.raw().json().get())
            .ok()
            .and_then(|json| preview_of_event(&json)),
        LatestEventValue::LocalIsSending(local)
        | LatestEventValue::LocalCannotBeSent(local)
        | LatestEventValue::LocalHasBeenSent { value: local, .. } => {
            serde_json::to_value(&local.content)
                .ok()
                .and_then(|json| json.get("body").and_then(Value::as_str).map(str::to_owned))
        }
        LatestEventValue::RemoteInvite { .. } | LatestEventValue::None => None,
    };
    (preview, timestamp)
}
