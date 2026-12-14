//! Sync loop, live events and the offline queue (package 5).
//!
//! [`SyncDriver`] runs the SDK's `SyncService` (Sliding Sync, MSC4186), turns what arrives
//! into [`CoreEvent`]s, reports the send queue's progress and keeps the queue enabled: when
//! the network drops the SDK disables the queue, and the driver switches it on again when the
//! sync is back and, with backoff, after a failed attempt. Nothing queued is ever lost, it is
//! kept in the SQLite store.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::ruma::events::call::invite::OriginalSyncCallInviteEvent;
use matrix_sdk::ruma::events::room::message::{OriginalSyncRoomMessageEvent, Relation};
use matrix_sdk::send_queue::RoomSendQueueUpdate;
use matrix_sdk::{Client, Room, RoomState};
use matrix_sdk_ui::sync_service::{State, SyncService};
use most_types::{
    AccountId, ConnectionState, ConversationId, DeliveryStatus, MessageBody, MessageId, NoticeKind,
    ServiceKind, TimestampMs,
};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::api::{CoreError, CoreErrorCode, CoreEvent, CoreResult};
use crate::client::rooms::{conversation_of, room_bridge};
use crate::store::BridgeCache;
use crate::timeline::map::{ItemContent, MessageMeta, localpart, to_message};

/// Account id under which the connection to the Most server itself is reported.
pub const SERVER_ACCOUNT: &str = "most-server";

const MIN_BACKOFF: Duration = Duration::from_secs(2);
const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// Handle of the running sync. Dropping it stops everything.
pub struct SyncDriver {
    service: Arc<SyncService>,
    client: Client,
    handlers: Vec<EventHandlerHandle>,
    tasks: Vec<JoinHandle<()>>,
}

impl std::fmt::Debug for SyncDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncDriver").finish_non_exhaustive()
    }
}

impl SyncDriver {
    /// Starts syncing `client` and emitting events into `events`.
    pub async fn start(
        client: Client,
        events: broadcast::Sender<CoreEvent>,
        bridges: Arc<BridgeCache>,
    ) -> CoreResult<Self> {
        let service = Arc::new(
            SyncService::builder(client.clone())
                .with_offline_mode()
                .build()
                .await
                .map_err(|e| CoreError::new(CoreErrorCode::Network, e.to_string()))?,
        );
        let mut handlers = Vec::new();
        let mut tasks = Vec::new();

        // New messages and call notices.
        {
            let events = events.clone();
            let bridges = bridges.clone();
            handlers.push(client.add_event_handler(
                move |event: OriginalSyncRoomMessageEvent, room: Room, client: Client| {
                    let events = events.clone();
                    let bridges = bridges.clone();
                    async move { on_message(event, room, client, events, bridges).await }
                },
            ));
        }
        {
            let events = events.clone();
            let bridges = bridges.clone();
            handlers.push(client.add_event_handler(
                move |event: OriginalSyncCallInviteEvent, room: Room, client: Client| {
                    let events = events.clone();
                    let bridges = bridges.clone();
                    async move { on_call_invite(event, room, client, events, bridges).await }
                },
            ));
        }

        tasks.push(tokio::spawn(watch_state(
            service.clone(),
            client.clone(),
            events.clone(),
        )));
        tasks.push(tokio::spawn(watch_rooms(
            client.clone(),
            events.clone(),
            bridges,
        )));
        tasks.push(tokio::spawn(watch_send_queue(client.clone(), events)));

        client.send_queue().set_enabled(true).await;
        service.start().await;
        Ok(Self {
            service,
            client,
            handlers,
            tasks,
        })
    }

    /// Stops syncing and the background tasks.
    pub async fn stop(mut self) {
        self.service.stop().await;
        self.shutdown();
    }

    fn shutdown(&mut self) {
        for handle in self.handlers.drain(..) {
            self.client.remove_event_handler(handle);
        }
        for task in self.tasks.drain(..) {
            task.abort();
        }
    }
}

impl Drop for SyncDriver {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn connection_state(state: &State) -> ConnectionState {
    match state {
        State::Running => ConnectionState::Connected,
        State::Idle => ConnectionState::Connecting,
        State::Error(_) | State::Terminated => ConnectionState::TransientDisconnect,
        _ => ConnectionState::TransientDisconnect,
    }
}

async fn watch_state(
    service: Arc<SyncService>,
    client: Client,
    events: broadcast::Sender<CoreEvent>,
) {
    let mut states = service.state();
    let mut last = None;
    while let Some(state) = states.next().await {
        let mapped = connection_state(&state);
        if last != Some(mapped) {
            last = Some(mapped);
            let _ = events.send(CoreEvent::AccountStateChanged {
                account: AccountId::new(SERVER_ACCOUNT),
                state: mapped,
            });
        }
        if mapped == ConnectionState::Connected {
            // Back online: let the queued messages go out.
            client.send_queue().set_enabled(true).await;
        }
        if matches!(state, State::Error(_)) {
            // The service stays in the error state until it is started again.
            tokio::time::sleep(MIN_BACKOFF).await;
            service.start().await;
        }
    }
}

/// Emits `ConversationUpdated` for every room a sync touched, and the unread total when it
/// changed.
async fn watch_rooms(
    client: Client,
    events: broadcast::Sender<CoreEvent>,
    bridges: Arc<BridgeCache>,
) {
    let mut updates = client.subscribe_to_all_room_updates();
    let mut last_total = None;
    // Invitations that arrived while the app was closed.
    for room in client.rooms() {
        accept_email_invite(&room, &client).await;
    }
    loop {
        let update = match updates.recv().await {
            Ok(update) => update,
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => return,
        };
        for room_id in update.joined.keys().chain(update.invited.keys()) {
            if let Some(room) = client.get_room(room_id) {
                accept_email_invite(&room, &client).await;
                let conversation = conversation_of(&room, &bridges).await;
                let _ = events.send(CoreEvent::ConversationUpdated { conversation });
            }
        }
        let total = unread_total(&client);
        if last_total != Some(total) {
            last_total = Some(total);
            let _ = events.send(CoreEvent::UnreadTotalChanged { total });
        }
    }
}

/// Joins a room the email bridge invited the user to, so mail threads of the user's own
/// mailbox land in the inbox and not in «Запросы». Invitations from anyone else are left alone.
async fn accept_email_invite(room: &Room, client: &Client) {
    if room.state() != RoomState::Invited {
        return;
    }
    let Some(own) = client.user_id() else { return };
    let Ok(invite) = room.invite_details().await else {
        return;
    };
    let from_bridge = invite.inviter.is_some_and(|m| {
        crate::client::bridge::is_email_bridge_user(m.user_id().as_str(), own.as_str())
    });
    if from_bridge {
        // On failure the room stays an invitation and is tried again on the next update.
        let _ = room.join().await;
    }
}

/// Number of unread messages in all joined rooms.
pub fn unread_total(client: &Client) -> u32 {
    client
        .rooms()
        .iter()
        .filter(|room| room.state() == RoomState::Joined)
        .map(|room| {
            room.num_unread_messages()
                .max(room.num_unread_notifications()) as u32
        })
        .sum()
}

async fn on_message(
    event: OriginalSyncRoomMessageEvent,
    room: Room,
    client: Client,
    events: broadcast::Sender<CoreEvent>,
    bridges: Arc<BridgeCache>,
) {
    // Echo of a message this very app sent: the interface already has its local echo.
    if event.unsigned.transaction_id.is_some() {
        return;
    }
    // Edits and replacements change an existing message and are picked up by the next
    // history load; the conversation update comes from `watch_rooms`.
    if matches!(event.content.relates_to, Some(Relation::Replacement(_))) {
        return;
    }
    let Ok(content) = serde_json::to_value(&event.content.msgtype) else {
        return;
    };
    let own_user = client.user_id().map(ToString::to_string);
    let is_self = own_user.as_deref() == Some(event.sender.as_str());
    let sender_name = match room.get_member_no_sync(&event.sender).await {
        Ok(Some(member)) => member.display_name().map(str::to_owned),
        _ => None,
    };
    let reply_to = match &event.content.relates_to {
        Some(Relation::Reply(reply)) => Some(reply.in_reply_to.event_id.to_string()),
        _ => None,
    };
    let meta = MessageMeta {
        id: event.event_id.to_string(),
        conversation: room.room_id().to_string(),
        sender_id: event.sender.to_string(),
        sender_name,
        is_self,
        timestamp_ms: i64::from(event.origin_server_ts.0),
        reply_to,
        reactions: Vec::new(),
        edited: false,
        status: if is_self {
            DeliveryStatus::Sent
        } else {
            DeliveryStatus::Delivered
        },
        own_user,
    };
    let message = to_message(meta, ItemContent::Message(&content));

    if !is_self
        && matches!(
            &message.body,
            MessageBody::Notice {
                kind: NoticeKind::IncomingCall,
                ..
            }
        )
    {
        let service = room_bridge(&room, &bridges)
            .await
            .map_or(ServiceKind::Matrix, |b| b.service);
        let _ = events.send(CoreEvent::IncomingCallNotice {
            conversation: ConversationId::new(room.room_id().as_str()),
            service,
            caller: message.sender.clone(),
            timestamp: message.timestamp,
        });
    }
    let _ = events.send(CoreEvent::MessageReceived { message });
}

async fn on_call_invite(
    event: OriginalSyncCallInviteEvent,
    room: Room,
    client: Client,
    events: broadcast::Sender<CoreEvent>,
    bridges: Arc<BridgeCache>,
) {
    if client.user_id() == Some(&event.sender) {
        return;
    }
    // Ignore invites that are already past their lifetime (history after being offline).
    let age = TimestampMs::now().0 - i64::from(event.origin_server_ts.0);
    if age > i64::try_from(u64::from(event.content.lifetime)).unwrap_or(i64::MAX) {
        return;
    }
    let sender_name = match room.get_member_no_sync(&event.sender).await {
        Ok(Some(member)) => member.display_name().map(str::to_owned),
        _ => None,
    };
    let service = room_bridge(&room, &bridges)
        .await
        .map_or(ServiceKind::Matrix, |b| b.service);
    let _ = events.send(CoreEvent::IncomingCallNotice {
        conversation: ConversationId::new(room.room_id().as_str()),
        service,
        caller: most_types::Participant {
            contact: None,
            display_name: sender_name
                .unwrap_or_else(|| localpart(event.sender.as_str()).to_owned()),
            external_id: event.sender.to_string(),
            is_self: false,
        },
        timestamp: TimestampMs(i64::from(event.origin_server_ts.0)),
    });
}

/// Reports the progress of queued messages and re-enables the queue after failures.
async fn watch_send_queue(client: Client, events: broadcast::Sender<CoreEvent>) {
    let mut updates = client.send_queue().subscribe();
    let attempts = Arc::new(AtomicU32::new(0));
    let retry_pending = Arc::new(AtomicBool::new(false));
    // Last status reported per transaction, to avoid repeating itself.
    let mut reported: HashMap<String, DeliveryStatus> = HashMap::new();
    loop {
        let update = match updates.recv().await {
            Ok(update) => update,
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => return,
        };
        let conversation = ConversationId::new(update.room_id.as_str());
        let (txn, status) = match update.update {
            RoomSendQueueUpdate::SentEvent { transaction_id, .. } => {
                attempts.store(0, Ordering::Relaxed);
                (transaction_id.to_string(), DeliveryStatus::Sent)
            }
            RoomSendQueueUpdate::RetryEvent { transaction_id } => {
                (transaction_id.to_string(), DeliveryStatus::Sending)
            }
            RoomSendQueueUpdate::MediaUpload { related_to, .. } => {
                (related_to.to_string(), DeliveryStatus::Sending)
            }
            RoomSendQueueUpdate::SendError {
                transaction_id,
                is_recoverable,
                ..
            } => {
                if is_recoverable {
                    // Network or server trouble: the message stays queued, the queue is
                    // switched on again after a pause.
                    schedule_retry(&client, &attempts, &retry_pending);
                    (transaction_id.to_string(), DeliveryStatus::Queued)
                } else {
                    (transaction_id.to_string(), DeliveryStatus::Failed)
                }
            }
            RoomSendQueueUpdate::CancelledLocalEvent { transaction_id } => {
                reported.remove(transaction_id.as_str());
                continue;
            }
            _ => continue,
        };
        if reported.get(&txn) == Some(&status) {
            continue;
        }
        if status == DeliveryStatus::Sent {
            reported.remove(&txn);
        } else {
            reported.insert(txn.clone(), status);
        }
        let _ = events.send(CoreEvent::MessageStatusChanged {
            conversation,
            message: MessageId::new(txn),
            status,
        });
    }
}

fn schedule_retry(client: &Client, attempts: &Arc<AtomicU32>, pending: &Arc<AtomicBool>) {
    if pending.swap(true, Ordering::AcqRel) {
        return;
    }
    let attempt = attempts.fetch_add(1, Ordering::Relaxed);
    let delay = MIN_BACKOFF
        .saturating_mul(1u32 << attempt.min(5))
        .min(MAX_BACKOFF);
    let client = client.clone();
    let pending = pending.clone();
    tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        pending.store(false, Ordering::Release);
        client.send_queue().set_enabled(true).await;
    });
}
