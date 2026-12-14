//! Messages, their bodies, attachments and delivery status.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{AccountId, ContactId, ConversationId, MediaId, MessageId, TimestampMs};

/// Delivery status of a message. Incoming messages are `Delivered` or `Read`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStatus {
    /// Waiting in the offline queue.
    Queued,
    /// Being sent.
    Sending,
    /// Accepted by the service.
    Sent,
    /// Delivered to the recipient.
    Delivered,
    /// Read by the recipient.
    Read,
    /// Sending failed.
    Failed,
}

/// Author of a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Participant {
    /// Merged contact, when the sender is known.
    pub contact: Option<ContactId>,
    /// Name to display.
    pub display_name: String,
    /// Identifier of the sender inside the service (phone, user id, email address).
    pub external_id: String,
    /// True when the message was written by the user themselves.
    pub is_self: bool,
}

/// Kind of a system notice inside a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    /// Generic informational notice.
    Info,
    /// Incoming call; the UI offers to open the native app.
    IncomingCall,
    /// Missed call.
    MissedCall,
    /// Service event such as "user joined".
    System,
}

/// File attached to a message. The bytes are fetched by `MediaId` through the core.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Attachment {
    /// Media handle.
    pub id: MediaId,
    /// File name.
    pub name: String,
    /// MIME type.
    pub mime: String,
    /// Size in bytes.
    #[specta(type = u32)]
    pub size_bytes: u64,
    /// Width in pixels for images and video.
    pub width: Option<u32>,
    /// Height in pixels for images and video.
    pub height: Option<u32>,
    /// Duration in milliseconds for audio and video.
    pub duration_ms: Option<u32>,
}

/// How a video is shown and played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum VideoKind {
    /// Ordinary video with controls.
    Video,
    /// Round video message ("кружок"): plays in a circle, muted loop until tapped.
    Round,
    /// Short silent clip that autoplays in a loop.
    Gif,
}

/// Email address with an optional display name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct EmailAddress {
    /// Address, for example `anna@example.org`.
    pub address: String,
    /// Display name, if the message carried one.
    pub name: Option<String>,
}

/// Content of a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MessageBody {
    /// Plain text message.
    Text {
        /// Text.
        text: String,
    },
    /// Email message.
    Email {
        /// Subject line.
        subject: String,
        /// Plain-text alternative.
        text: String,
        /// HTML alternative; must be sanitized before rendering.
        html: Option<String>,
        /// Recipients.
        to: Vec<EmailAddress>,
        /// Carbon-copy recipients.
        cc: Vec<EmailAddress>,
        /// Attachments of the email.
        attachments: Vec<Attachment>,
    },
    /// Picture.
    Image {
        /// The image file.
        attachment: Attachment,
        /// Optional caption.
        caption: Option<String>,
    },
    /// Arbitrary file.
    File {
        /// The file.
        attachment: Attachment,
        /// Optional caption.
        caption: Option<String>,
    },
    /// Video, round video message or looping GIF.
    Video {
        /// The video file.
        attachment: Attachment,
        /// Optional caption.
        caption: Option<String>,
        /// How the interface plays it.
        kind: VideoKind,
        /// Preview frame delivered by the service, if any.
        thumbnail: Option<MediaId>,
    },
    /// Music or another audio file (not a voice message).
    Audio {
        /// The audio file.
        attachment: Attachment,
        /// Optional caption.
        caption: Option<String>,
    },
    /// Voice message.
    Voice {
        /// The audio file.
        attachment: Attachment,
        /// Loudness bars from 0 to 255 for the waveform; empty when the service sent none.
        waveform: Vec<u8>,
    },
    /// System notice, including "incoming call".
    Notice {
        /// Kind of the notice.
        kind: NoticeKind,
        /// Text to display.
        text: String,
    },
}

impl MessageBody {
    /// Short plain-text preview for the conversation list.
    pub fn preview(&self) -> String {
        match self {
            MessageBody::Text { text } => text.clone(),
            MessageBody::Email { subject, text, .. } => {
                if subject.is_empty() {
                    text.clone()
                } else {
                    subject.clone()
                }
            }
            MessageBody::Image { caption, .. } => caption.clone().unwrap_or_else(|| "Photo".into()),
            MessageBody::File {
                attachment,
                caption,
            } => caption.clone().unwrap_or_else(|| attachment.name.clone()),
            MessageBody::Video { caption, kind, .. } => caption.clone().unwrap_or_else(|| {
                match kind {
                    VideoKind::Video => "Video",
                    VideoKind::Round => "Video message",
                    VideoKind::Gif => "GIF",
                }
                .into()
            }),
            MessageBody::Audio {
                attachment,
                caption,
            } => caption.clone().unwrap_or_else(|| attachment.name.clone()),
            MessageBody::Voice { .. } => "Voice message".into(),
            MessageBody::Notice { text, .. } => text.clone(),
        }
    }
}

/// Reaction summary on a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Reaction {
    /// Emoji.
    pub emoji: String,
    /// Number of people who reacted.
    pub count: u32,
    /// Whether the user has reacted with this emoji.
    pub by_me: bool,
}

/// A message in the unified model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Message {
    /// Message identifier.
    pub id: MessageId,
    /// Conversation the message belongs to.
    pub conversation: ConversationId,
    /// Author.
    pub sender: Participant,
    /// Time of the message.
    pub timestamp: TimestampMs,
    /// Content.
    pub body: MessageBody,
    /// Message being replied to.
    pub reply_to: Option<MessageId>,
    /// Reactions.
    pub reactions: Vec<Reaction>,
    /// Whether the message was edited after sending.
    pub edited: bool,
    /// Delivery status.
    pub status: DeliveryStatus,
}

/// Content of a message the user is sending.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OutgoingBody {
    /// Plain text.
    Text {
        /// Text.
        text: String,
    },
    /// Email.
    Email {
        /// Subject line.
        subject: String,
        /// Plain-text body.
        text: String,
        /// Optional HTML body.
        html: Option<String>,
        /// Recipients.
        to: Vec<EmailAddress>,
        /// Carbon-copy recipients.
        cc: Vec<EmailAddress>,
    },
}

/// File selected by the user for sending.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct AttachmentUpload {
    /// Local path of the file.
    pub path: String,
    /// Override of the file name.
    pub name: Option<String>,
    /// MIME type, detected by the core when absent.
    pub mime: Option<String>,
}

/// Message to be sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct OutgoingMessage {
    /// Content.
    pub body: OutgoingBody,
    /// Files to attach.
    pub attachments: Vec<AttachmentUpload>,
    /// Message being replied to.
    pub reply_to: Option<MessageId>,
    /// Account to send through. `None` uses the account of the conversation; set it to switch
    /// channel (for example answer an email from another mailbox).
    pub via_account: Option<AccountId>,
    /// Client-generated idempotency key so retries from the offline queue do not duplicate.
    pub client_txn_id: Option<String>,
}

impl OutgoingMessage {
    /// Convenience constructor for a plain text reply-less message.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            body: OutgoingBody::Text { text: text.into() },
            attachments: Vec::new(),
            reply_to: None,
            via_account: None,
            client_txn_id: None,
        }
    }
}

/// Page of conversation history, newest messages last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct TimelinePage {
    /// Messages in chronological order.
    pub messages: Vec<Message>,
    /// Whether older messages exist before the first one in this page.
    pub has_more: bool,
}
