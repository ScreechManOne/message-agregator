//! Sending messages through the SDK send queue.
//!
//! The queue stores every outgoing event in the SQLite store before it goes to the network, so
//! a message written offline (or while the app is closed) leaves as soon as the connection is
//! back. See [`crate::sync`] for how the queue is kept enabled.

use matrix_sdk::Room;
use matrix_sdk::attachment::{
    AttachmentConfig, AttachmentInfo, BaseAudioInfo, BaseFileInfo, BaseImageInfo, BaseVideoInfo,
};
use matrix_sdk::room::reply::{EnforceThread, Reply};
use matrix_sdk::ruma::events::AnyMessageLikeEventContent;
use matrix_sdk::ruma::events::relation::{InReplyTo, Reply as ReplyRelation};
use matrix_sdk::ruma::events::room::message::AddMentions;
use matrix_sdk::ruma::events::room::message::{
    Relation, RoomMessageEventContent, TextMessageEventContent,
};
use matrix_sdk::ruma::{EventId, TransactionId, UserId};
use matrix_sdk::send_queue::RoomSendQueueUpdate;
use most_types::{DeliveryStatus, Message, OutgoingBody, OutgoingMessage, TimestampMs};
use serde_json::json;

use super::internal;
use super::map::{ItemContent, MessageMeta, to_message};
use crate::api::{CoreError, CoreErrorCode, CoreResult};

/// Queues `message` for `room` and returns its local echo (status `Queued`).
///
/// The id of the echo is the transaction id of the queued event; once the server accepts it,
/// `CoreEvent::MessageStatusChanged` reports `Sent` for that id and later history loads carry
/// the final event id. `client_txn_id` of the request is not used: the SDK assigns its own.
pub async fn send(
    send_lock: &tokio::sync::Mutex<()>,
    room: &Room,
    own_user: &UserId,
    own_name: Option<String>,
    message: OutgoingMessage,
) -> CoreResult<Message> {
    let text = match &message.body {
        OutgoingBody::Text { text } => text.clone(),
        OutgoingBody::Email { .. } => {
            return Err(CoreError::new(
                CoreErrorCode::Unsupported,
                "Email is sent through the email connector, not through a Matrix room",
            ));
        }
    };
    if text.trim().is_empty() && message.attachments.is_empty() {
        return Err(CoreError::new(
            CoreErrorCode::InvalidInput,
            "Nothing to send",
        ));
    }
    let reply_to = match &message.reply_to {
        Some(id) => Some(
            EventId::parse(id.as_str())
                .map_err(|_| CoreError::new(CoreErrorCode::InvalidInput, "Bad reply target"))?,
        ),
        None => None,
    };
    let queue = room.send_queue();

    // Echo content in the shape of the Matrix event, shown before the server confirms it.
    let (txn, echo_content) = if message.attachments.is_empty() {
        let mut content = RoomMessageEventContent::text_plain(&text);
        if let Some(event_id) = &reply_to {
            content.relates_to = Some(Relation::Reply(ReplyRelation::new(InReplyTo::new(
                event_id.clone(),
            ))));
        }
        // The SDK does not hand out the transaction id of a queued event, so it is read from
        // the queue's own update of the new local echo. The lock keeps concurrent sends apart.
        let _guard = send_lock.lock().await;
        let (_, mut updates) = queue.subscribe().await.map_err(internal)?;
        queue
            .send(AnyMessageLikeEventContent::RoomMessage(content))
            .await
            .map_err(internal)?;
        let txn = loop {
            match tokio::time::timeout(std::time::Duration::from_secs(5), updates.recv()).await {
                Ok(Ok(RoomSendQueueUpdate::NewLocalEvent(echo))) => {
                    break echo.transaction_id.to_string();
                }
                Ok(Ok(_)) => continue,
                _ => return Err(internal("the send queue did not confirm the message")),
            }
        };
        (txn, json!({"msgtype": "m.text", "body": text}))
    } else {
        // The text becomes the caption of the first attachment, the others go without one.
        let mut first_txn = None;
        let mut first_echo = None;
        for (index, upload) in message.attachments.iter().enumerate() {
            let data = tokio::fs::read(&upload.path).await.map_err(|e| {
                CoreError::new(CoreErrorCode::InvalidInput, format!("{}: {e}", upload.path))
            })?;
            let name = upload.name.clone().unwrap_or_else(|| {
                std::path::Path::new(&upload.path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "file".into())
            });
            let mime = match &upload.mime {
                Some(mime) => mime.parse().map_err(|_| {
                    CoreError::new(CoreErrorCode::InvalidInput, format!("bad mime {mime}"))
                })?,
                None => mime_guess::from_path(&name).first_or_octet_stream(),
            };
            let txn_id = TransactionId::new();
            let mut config = AttachmentConfig::new().txn_id(txn_id.clone());
            if index == 0 {
                if !text.trim().is_empty() {
                    config = config.caption(Some(TextMessageEventContent::plain(&text)));
                }
                if let Some(event_id) = &reply_to {
                    config = config.reply(Some(Reply {
                        event_id: event_id.clone(),
                        enforce_thread: EnforceThread::MaybeThreaded,
                        add_mentions: AddMentions::No,
                    }));
                }
            }
            let size = data.len();
            let uint = Some(matrix_sdk::ruma::UInt::new_saturating(size as u64));
            config = config.info(match mime.type_().as_str() {
                "image" => AttachmentInfo::Image(BaseImageInfo {
                    size: uint,
                    ..Default::default()
                }),
                "audio" => AttachmentInfo::Audio(BaseAudioInfo {
                    size: uint,
                    ..Default::default()
                }),
                "video" => AttachmentInfo::Video(BaseVideoInfo {
                    size: uint,
                    ..Default::default()
                }),
                _ => AttachmentInfo::File(BaseFileInfo { size: uint }),
            });
            let msgtype = match mime.type_().as_str() {
                "image" => "m.image",
                "audio" => "m.audio",
                "video" => "m.video",
                _ => "m.file",
            };
            queue
                .send_attachment(name.clone(), mime.clone(), data, config)
                .await
                .map_err(internal)?;
            if index == 0 {
                first_txn = Some(txn_id.to_string());
                let body = if text.trim().is_empty() {
                    name.clone()
                } else {
                    text.clone()
                };
                let mut echo = json!({
                    "msgtype": msgtype,
                    "body": body,
                    "url": format!("local://{}", first_txn.as_deref().unwrap_or_default()),
                    "info": {"mimetype": mime.to_string(), "size": size},
                });
                if !text.trim().is_empty() {
                    echo["filename"] = name.into();
                }
                first_echo = Some(echo);
            }
        }
        (
            first_txn.unwrap_or_default(),
            first_echo.unwrap_or_default(),
        )
    };

    let meta = MessageMeta {
        id: txn,
        conversation: room.room_id().to_string(),
        sender_id: own_user.to_string(),
        sender_name: own_name,
        is_self: true,
        timestamp_ms: TimestampMs::now().0,
        reply_to: reply_to.map(|id| id.to_string()),
        reactions: Vec::new(),
        edited: false,
        status: DeliveryStatus::Queued,
        own_user: Some(own_user.to_string()),
    };
    Ok(to_message(meta, ItemContent::Message(&echo_content)))
}
