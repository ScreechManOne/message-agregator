//! Conversion of parsed emails into the unified [`Message`] model.

use most_types::{
    AccountId, Attachment, ConversationId, DeliveryStatus, MediaId, Message, MessageBody,
    MessageId, Participant, TimestampMs,
};

use crate::parse::ParsedEmail;

/// Conversation id of an email thread of an account.
pub fn conversation_id(account: &AccountId, root: &str) -> ConversationId {
    // Hashed: conversation ids travel in analytics events, which must not carry addresses,
    // and a Message-ID contains the sender's domain.
    ConversationId::new(format!(
        "email:{account}:{}",
        crate::thread::stable_hash(root)
    ))
}

/// Message id of an email of an account.
pub fn message_id(account: &AccountId, own_id: &str) -> MessageId {
    MessageId::new(format!("email:{account}:{own_id}"))
}

/// Builds the unified message.
///
/// `own_id` is the id from [`ThreadIndex::own_id`](crate::thread::ThreadIndex::own_id) and
/// `root` the thread root. `is_self` marks mail sent from the mailbox itself.
pub fn to_message(
    account: &AccountId,
    mail: &ParsedEmail,
    own_id: &str,
    root: &str,
    is_self: bool,
    status: DeliveryStatus,
) -> Message {
    let id = message_id(account, own_id);
    let (name, address) = match &mail.from {
        Some(f) => (
            f.name.clone().unwrap_or_else(|| f.address.clone()),
            f.address.clone(),
        ),
        None => ("Unknown sender".to_owned(), String::new()),
    };
    let attachments = mail
        .attachments
        .iter()
        .enumerate()
        .map(|(i, a)| Attachment {
            id: MediaId::new(format!("{id}#{i}")),
            name: a.name.clone(),
            mime: a.mime.clone(),
            size_bytes: a.data.len() as u64,
            width: None,
            height: None,
            duration_ms: None,
        })
        .collect();

    Message {
        id,
        conversation: conversation_id(account, root),
        sender: Participant {
            contact: None,
            display_name: name,
            external_id: address,
            is_self,
        },
        timestamp: mail
            .date_ms
            .map(TimestampMs)
            .unwrap_or_else(TimestampMs::now),
        body: MessageBody::Email {
            subject: mail.subject.clone(),
            text: mail.text.clone(),
            html: mail.html.clone(),
            to: mail.to.clone(),
            cc: mail.cc.clone(),
            attachments,
        },
        reply_to: mail.in_reply_to.first().map(|id| message_id(account, id)),
        reactions: Vec::new(),
        edited: false,
        status,
    }
}
