//! Pure conversion of Matrix message content into [`Message`]s.
//!
//! Everything here works on plain JSON (the `content` of an `m.room.message` event, as the SDK
//! serializes it) and on primitives, so it is covered by unit tests without a server.

use most_types::{
    Attachment, ConversationId, DeliveryStatus, Message, MessageBody, MessageId, NoticeKind,
    Participant, Reaction, TimestampMs, VideoKind,
};
use serde_json::Value;

/// Everything needed to build a [`Message`] that does not come from the content itself.
#[derive(Debug, Clone)]
pub struct MessageMeta {
    /// Event id for remote events, transaction id for local echoes.
    pub id: String,
    /// Room the message belongs to.
    pub conversation: String,
    /// Matrix user id of the sender.
    pub sender_id: String,
    /// Display name of the sender, when known.
    pub sender_name: Option<String>,
    /// Whether the sender is the logged-in user.
    pub is_self: bool,
    /// `origin_server_ts` or the local creation time.
    pub timestamp_ms: i64,
    /// Event id of the message this one replies to.
    pub reply_to: Option<String>,
    /// Reactions as `(emoji, senders)`.
    pub reactions: Vec<(String, Vec<String>)>,
    /// Whether the message was edited.
    pub edited: bool,
    /// Delivery status.
    pub status: DeliveryStatus,
    /// Matrix user id of the logged-in user, used for `by_me` of reactions.
    pub own_user: Option<String>,
}

/// What a timeline item holds, as far as Most cares.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemContent<'a> {
    /// An `m.room.message` content (edits already applied).
    Message(&'a Value),
    /// A redacted message.
    Redacted,
    /// An encrypted message the client could not decrypt.
    Undecryptable,
}

/// Builds a [`Message`] from content and metadata.
pub fn to_message(meta: MessageMeta, content: ItemContent<'_>) -> Message {
    let body = match content {
        ItemContent::Message(value) => body_from_content(value),
        ItemContent::Redacted => MessageBody::Notice {
            kind: NoticeKind::System,
            text: "Message deleted".into(),
        },
        ItemContent::Undecryptable => MessageBody::Notice {
            kind: NoticeKind::System,
            text: "Message could not be decrypted".into(),
        },
    };
    let display_name = meta
        .sender_name
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| localpart(&meta.sender_id).to_owned());
    let own = meta.own_user;
    let mut reactions: Vec<Reaction> = meta
        .reactions
        .into_iter()
        .map(|(emoji, senders)| Reaction {
            emoji,
            count: senders.len() as u32,
            by_me: own.as_ref().is_some_and(|o| senders.iter().any(|s| s == o)),
        })
        .collect();
    reactions.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.emoji.cmp(&b.emoji)));
    Message {
        id: MessageId::new(meta.id),
        conversation: ConversationId::new(meta.conversation),
        sender: Participant {
            contact: None,
            display_name,
            external_id: meta.sender_id,
            is_self: meta.is_self,
        },
        timestamp: TimestampMs(meta.timestamp_ms),
        body,
        reply_to: meta.reply_to.map(MessageId::new),
        reactions,
        edited: meta.edited,
        status: meta.status,
    }
}

/// Localpart of a Matrix id: `@alice:example.org` gives `alice`.
pub fn localpart(user_id: &str) -> &str {
    let id = user_id.strip_prefix('@').unwrap_or(user_id);
    id.split(':').next().unwrap_or(id)
}

/// Converts the `content` of an `m.room.message` into a [`MessageBody`].
pub fn body_from_content(content: &Value) -> MessageBody {
    let msgtype = content
        .get("msgtype")
        .and_then(Value::as_str)
        .unwrap_or("m.text");
    let body = content
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match msgtype {
        "m.image" | "m.sticker" => match attachment(content, "image") {
            Some(attachment) => MessageBody::Image {
                caption: caption(content),
                attachment,
            },
            None => text_body(body),
        },
        "m.audio" => match attachment(content, "audio") {
            Some(attachment) if is_voice(content) => MessageBody::Voice {
                waveform: waveform(content),
                attachment,
            },
            Some(attachment) => MessageBody::Audio {
                caption: caption(content),
                attachment,
            },
            None => text_body(body),
        },
        "m.video" => match attachment(content, "video") {
            Some(attachment) => MessageBody::Video {
                caption: caption(content),
                kind: video_kind(content, &attachment),
                thumbnail: thumbnail(content),
                attachment,
            },
            None => text_body(body),
        },
        "m.file" => match attachment(content, "file") {
            Some(attachment) => MessageBody::File {
                caption: caption(content),
                attachment,
            },
            None => text_body(body),
        },
        "m.notice" => MessageBody::Notice {
            kind: notice_kind(body),
            text: body.to_owned(),
        },
        "m.emote" => text_body(&format!("* {body}")),
        _ => text_body(body),
    }
}

fn text_body(text: &str) -> MessageBody {
    MessageBody::Text {
        text: text.to_owned(),
    }
}

/// `m.audio` with the `org.matrix.msc3245.voice` marker is a voice message.
fn is_voice(content: &Value) -> bool {
    content.get("org.matrix.msc3245.voice").is_some() || content.get("m.voice").is_some()
}

/// Longest side of a round video message on Telegram, in pixels.
const ROUND_MAX_SIDE: u32 = 640;
/// Round video messages last at most a minute.
const ROUND_MAX_MS: u32 = 60_000;

/// Decides how a video is played: bridges mark round messages and GIFs with vendor flags in
/// `info` (mautrix-telegram v0.2611.0 writes `fi.mau.telegram.round_message` for round
/// messages and `fi.mau.telegram.gif` plus the generic `fi.mau.gif`, `fi.mau.loop`,
/// `fi.mau.autoplay` and `fi.mau.no_audio` for animations; mautrix-whatsapp and
/// mautrix-discord only write `fi.mau.gif`). Without flags a square clip up to a minute long is
/// taken for a round message, because that is what Telegram produces.
pub fn video_kind(content: &Value, attachment: &Attachment) -> VideoKind {
    let flag = |key: &str| {
        [content.get(key), content.pointer(&format!("/info/{key}"))]
            .into_iter()
            .flatten()
            .any(|v| v.as_bool().unwrap_or(!v.is_null()))
    };
    if flag("fi.mau.telegram.round_message") || flag("fi.mau.round_message") {
        return VideoKind::Round;
    }
    if flag("fi.mau.gif")
        || flag("fi.mau.telegram.gif")
        || (flag("fi.mau.loop") && flag("fi.mau.no_audio"))
    {
        return VideoKind::Gif;
    }
    if let (Some(w), Some(h)) = (attachment.width, attachment.height) {
        let short = attachment.duration_ms.is_none_or(|d| d <= ROUND_MAX_MS);
        if w == h && w <= ROUND_MAX_SIDE && short {
            return VideoKind::Round;
        }
    }
    VideoKind::Video
}

/// Preview frame of a video (`info.thumbnail_url`, or the encrypted `thumbnail_file`).
fn thumbnail(content: &Value) -> Option<most_types::MediaId> {
    let info = content.get("info")?;
    source_id(info.get("thumbnail_url"), info.get("thumbnail_file"))
}

/// Loudness bars of a voice message: MSC1767 gives up to 120 values from 0 to 1024; they are
/// reduced to at most [`WAVEFORM_BARS`] bars of 0 to 255.
fn waveform(content: &Value) -> Vec<u8> {
    let raw: Vec<f64> = content
        .pointer("/org.matrix.msc1767.audio/waveform")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    resample_waveform(&raw, 1024.0)
}

/// Number of bars the interface draws.
pub const WAVEFORM_BARS: usize = 48;

/// Reduces `values` (0..=`max`) to at most [`WAVEFORM_BARS`] bars of 0..=255 (average per bar).
pub fn resample_waveform(values: &[f64], max: f64) -> Vec<u8> {
    if values.is_empty() || max <= 0.0 {
        return Vec::new();
    }
    let bars = values.len().min(WAVEFORM_BARS);
    (0..bars)
        .map(|i| {
            let from = i * values.len() / bars;
            let to = ((i + 1) * values.len() / bars).max(from + 1);
            let slice = &values[from..to];
            let avg = slice.iter().sum::<f64>() / slice.len() as f64;
            (avg / max * 255.0).clamp(0.0, 255.0).round() as u8
        })
        .collect()
}

/// Media id of a plain (`url`) or encrypted (`file`) source. Encrypted sources keep their
/// whole JSON after the `enc:` prefix, because decryption needs the key.
fn source_id(url: Option<&Value>, file: Option<&Value>) -> Option<most_types::MediaId> {
    if let Some(file) = file.filter(|f| f.get("url").is_some() && f.get("key").is_some()) {
        return Some(most_types::MediaId::new(format!("enc:{file}")));
    }
    url.and_then(Value::as_str).map(most_types::MediaId::new)
}

/// Bridges announce calls as plain notices; recognize the common wordings so the interface can
/// offer to open the native app.
pub fn notice_kind(text: &str) -> NoticeKind {
    let lower = text.to_lowercase();
    if lower.contains("missed call") || lower.contains("пропущенный звонок") {
        NoticeKind::MissedCall
    } else if lower.contains("incoming call")
        || lower.contains("incoming video call")
        || lower.contains("входящий звонок")
        || lower.contains("входящий видеозвонок")
    {
        NoticeKind::IncomingCall
    } else {
        NoticeKind::Info
    }
}

/// With a filename, `body` is the caption only when it differs from the filename (MSC2530).
fn caption(content: &Value) -> Option<String> {
    let body = content.get("body").and_then(Value::as_str)?;
    match content.get("filename").and_then(Value::as_str) {
        Some(filename) if filename != body && !body.is_empty() => Some(body.to_owned()),
        // Without a filename `body` is the file name and not a caption.
        _ => None,
    }
}

fn attachment(content: &Value, default_name: &str) -> Option<Attachment> {
    let id = source_id(content.get("url"), content.get("file"))?;
    let info = content.get("info");
    let int = |key: &str| info.and_then(|i| i.get(key)).and_then(Value::as_u64);
    let name = content
        .get("filename")
        .and_then(Value::as_str)
        .or_else(|| content.get("body").and_then(Value::as_str))
        .filter(|n| !n.is_empty())
        .unwrap_or(default_name)
        .to_owned();
    Some(Attachment {
        id,
        name,
        mime: info
            .and_then(|i| i.get("mimetype"))
            .and_then(Value::as_str)
            .unwrap_or("application/octet-stream")
            .to_owned(),
        size_bytes: int("size").unwrap_or(0),
        width: int("w").map(|v| v as u32),
        height: int("h").map(|v| v as u32),
        duration_ms: int("duration").map(|v| v as u32),
    })
}

/// One-line preview of a raw sync event (the room's latest event).
///
/// Edits use the new content. Returns `None` for events that are not messages.
pub fn preview_of_event(event: &Value) -> Option<String> {
    if event.get("type").and_then(Value::as_str) != Some("m.room.message") {
        return None;
    }
    let content = event.get("content")?;
    let content = content.get("m.new_content").unwrap_or(content);
    if content.as_object().is_none_or(|o| o.is_empty()) {
        return Some("Message deleted".into());
    }
    Some(body_from_content(content).preview())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn meta(is_self: bool) -> MessageMeta {
        MessageMeta {
            id: "$ev1".into(),
            conversation: "!room:example.org".into(),
            sender_id: "@alice:example.org".into(),
            sender_name: Some("Alice".into()),
            is_self,
            timestamp_ms: 1_700_000_000_000,
            reply_to: None,
            reactions: vec![],
            edited: false,
            status: DeliveryStatus::Delivered,
            own_user: Some("@me:example.org".into()),
        }
    }

    #[test]
    fn text_message() {
        let content = json!({"msgtype": "m.text", "body": "привет"});
        let message = to_message(meta(false), ItemContent::Message(&content));
        assert_eq!(
            message.body,
            MessageBody::Text {
                text: "привет".into()
            }
        );
        assert_eq!(message.id.as_str(), "$ev1");
        assert_eq!(message.sender.display_name, "Alice");
        assert!(!message.sender.is_self);
        assert_eq!(message.timestamp, TimestampMs(1_700_000_000_000));
        assert_eq!(message.status, DeliveryStatus::Delivered);
    }

    #[test]
    fn sender_name_falls_back_to_localpart() {
        let mut m = meta(false);
        m.sender_name = None;
        let content = json!({"msgtype": "m.text", "body": "x"});
        assert_eq!(
            to_message(m, ItemContent::Message(&content))
                .sender
                .display_name,
            "alice"
        );
    }

    #[test]
    fn emote_gets_a_marker() {
        let content = json!({"msgtype": "m.emote", "body": "waves"});
        assert_eq!(
            body_from_content(&content),
            MessageBody::Text {
                text: "* waves".into()
            }
        );
    }

    #[test]
    fn image_with_caption() {
        let content = json!({
            "msgtype": "m.image",
            "body": "Look at this",
            "filename": "cat.png",
            "url": "mxc://example.org/abc",
            "info": {"mimetype": "image/png", "size": 2048, "w": 640, "h": 480}
        });
        let MessageBody::Image {
            attachment,
            caption,
        } = body_from_content(&content)
        else {
            panic!("not an image");
        };
        assert_eq!(attachment.id.as_str(), "mxc://example.org/abc");
        assert_eq!(attachment.name, "cat.png");
        assert_eq!(attachment.mime, "image/png");
        assert_eq!(attachment.size_bytes, 2048);
        assert_eq!(
            (attachment.width, attachment.height),
            (Some(640), Some(480))
        );
        assert_eq!(caption.as_deref(), Some("Look at this"));
    }

    #[test]
    fn image_without_caption_when_body_is_filename() {
        let content = json!({
            "msgtype": "m.image",
            "body": "cat.png",
            "url": "mxc://example.org/abc",
            "info": {"mimetype": "image/png"}
        });
        let MessageBody::Image {
            attachment,
            caption,
        } = body_from_content(&content)
        else {
            panic!("not an image");
        };
        assert_eq!(attachment.name, "cat.png");
        assert_eq!(caption, None);
    }

    #[test]
    fn encrypted_file_uses_the_file_url() {
        let content = json!({
            "msgtype": "m.file",
            "body": "report.pdf",
            "file": {"url": "mxc://example.org/enc", "key": {}},
            "info": {"mimetype": "application/pdf", "size": 10}
        });
        let MessageBody::File { attachment, .. } = body_from_content(&content) else {
            panic!("not a file");
        };
        assert!(attachment.id.as_str().starts_with("enc:{"));
        assert!(attachment.id.as_str().contains("mxc://example.org/enc"));
        assert_eq!(attachment.mime, "application/pdf");
    }

    #[test]
    fn voice_message_and_plain_audio() {
        let voice = json!({
            "msgtype": "m.audio", "body": "voice.ogg", "url": "mxc://e/v",
            "info": {"mimetype": "audio/ogg", "duration": 4200},
            "org.matrix.msc3245.voice": {}
        });
        let MessageBody::Voice { attachment, .. } = body_from_content(&voice) else {
            panic!("not a voice message");
        };
        assert_eq!(attachment.duration_ms, Some(4200));

        let song = json!({"msgtype": "m.audio", "body": "song.mp3", "url": "mxc://e/s"});
        assert!(matches!(
            body_from_content(&song),
            MessageBody::Audio { .. }
        ));
    }

    #[test]
    fn voice_waveform_is_reduced_to_bars() {
        let voice = json!({
            "msgtype": "m.audio", "body": "v.ogg", "url": "mxc://e/v",
            "org.matrix.msc3245.voice": {},
            "org.matrix.msc1767.audio": {"duration": 1000, "waveform": [0, 1024, 512, 512]}
        });
        let MessageBody::Voice { waveform, .. } = body_from_content(&voice) else {
            panic!("not a voice message");
        };
        assert_eq!(waveform, vec![0, 255, 128, 128]);
        let long: Vec<f64> = (0..120).map(|i| f64::from(i) * 8.0).collect();
        assert_eq!(resample_waveform(&long, 1024.0).len(), WAVEFORM_BARS);
        assert!(resample_waveform(&[], 1024.0).is_empty());
    }

    fn video(extra: Value, w: u32, h: u32, ms: u32) -> MessageBody {
        let mut content = json!({
            "msgtype": "m.video", "body": "clip.mp4", "url": "mxc://e/v",
            "info": {"mimetype": "video/mp4", "w": w, "h": h, "duration": ms,
                     "thumbnail_url": "mxc://e/t"}
        });
        content["info"]
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body_from_content(&content)
    }

    #[test]
    fn video_kinds() {
        let kind = |b: MessageBody| match b {
            MessageBody::Video { kind, .. } => kind,
            other => panic!("not a video: {other:?}"),
        };
        assert_eq!(kind(video(json!({}), 1280, 720, 9000)), VideoKind::Video);
        assert_eq!(kind(video(json!({}), 384, 384, 12_000)), VideoKind::Round);
        // A long square video is not a round message.
        assert_eq!(kind(video(json!({}), 384, 384, 300_000)), VideoKind::Video);
        assert_eq!(
            kind(video(
                json!({"fi.mau.telegram.round_message": true}),
                480,
                270,
                5000
            )),
            VideoKind::Round
        );
        assert_eq!(
            kind(video(json!({"fi.mau.gif": true}), 480, 270, 3000)),
            VideoKind::Gif
        );
        // The exact flags mautrix-telegram writes for an animation (tomatrix.go).
        assert_eq!(
            kind(video(
                json!({
                    "fi.mau.gif": true,
                    "fi.mau.telegram.gif": true,
                    "fi.mau.loop": true,
                    "fi.mau.autoplay": true,
                    "fi.mau.hide_controls": true,
                    "fi.mau.no_audio": true
                }),
                480,
                480,
                3000
            )),
            VideoKind::Gif
        );
        assert_eq!(
            kind(video(json!({"fi.mau.telegram.gif": true}), 480, 480, 3000)),
            VideoKind::Gif
        );
        assert_eq!(
            kind(video(
                json!({"fi.mau.loop": true, "fi.mau.no_audio": true}),
                480,
                270,
                3000
            )),
            VideoKind::Gif
        );
        let MessageBody::Video { thumbnail, .. } = video(json!({}), 1, 2, 3) else {
            panic!()
        };
        assert_eq!(thumbnail.unwrap().as_str(), "mxc://e/t");
    }

    #[test]
    fn media_without_url_degrades_to_text() {
        let content = json!({"msgtype": "m.image", "body": "broken"});
        assert_eq!(
            body_from_content(&content),
            MessageBody::Text {
                text: "broken".into()
            }
        );
    }

    #[test]
    fn call_notices_are_recognized() {
        assert_eq!(notice_kind("Incoming call"), NoticeKind::IncomingCall);
        assert_eq!(notice_kind("Входящий звонок"), NoticeKind::IncomingCall);
        assert_eq!(notice_kind("Missed call from Bob"), NoticeKind::MissedCall);
        assert_eq!(notice_kind("Connected to Telegram"), NoticeKind::Info);
        let content = json!({"msgtype": "m.notice", "body": "Incoming call"});
        assert_eq!(
            body_from_content(&content),
            MessageBody::Notice {
                kind: NoticeKind::IncomingCall,
                text: "Incoming call".into()
            }
        );
    }

    #[test]
    fn redacted_and_undecryptable_become_system_notices() {
        let redacted = to_message(meta(false), ItemContent::Redacted);
        assert!(matches!(
            redacted.body,
            MessageBody::Notice {
                kind: NoticeKind::System,
                ..
            }
        ));
        let utd = to_message(meta(false), ItemContent::Undecryptable);
        assert!(matches!(
            utd.body,
            MessageBody::Notice {
                kind: NoticeKind::System,
                ..
            }
        ));
    }

    #[test]
    fn reactions_are_counted_sorted_and_flag_own() {
        let mut m = meta(false);
        m.reactions = vec![
            ("👍".into(), vec!["@bob:example.org".into()]),
            (
                "❤️".into(),
                vec!["@me:example.org".into(), "@bob:example.org".into()],
            ),
        ];
        let content = json!({"msgtype": "m.text", "body": "x"});
        let message = to_message(m, ItemContent::Message(&content));
        assert_eq!(
            message.reactions,
            vec![
                Reaction {
                    emoji: "❤️".into(),
                    count: 2,
                    by_me: true
                },
                Reaction {
                    emoji: "👍".into(),
                    count: 1,
                    by_me: false
                },
            ]
        );
    }

    #[test]
    fn reply_and_edit_flags_pass_through() {
        let mut m = meta(true);
        m.reply_to = Some("$orig".into());
        m.edited = true;
        m.status = DeliveryStatus::Sending;
        let content = json!({"msgtype": "m.text", "body": "x"});
        let message = to_message(m, ItemContent::Message(&content));
        assert_eq!(message.reply_to, Some(MessageId::new("$orig")));
        assert!(message.edited && message.sender.is_self);
        assert_eq!(message.status, DeliveryStatus::Sending);
    }

    #[test]
    fn preview_of_latest_event() {
        let event =
            json!({"type": "m.room.message", "content": {"msgtype": "m.text", "body": "hi"}});
        assert_eq!(preview_of_event(&event).as_deref(), Some("hi"));

        let edit = json!({"type": "m.room.message", "content": {
            "msgtype": "m.text", "body": "* new",
            "m.new_content": {"msgtype": "m.text", "body": "new"}
        }});
        assert_eq!(preview_of_event(&edit).as_deref(), Some("new"));

        let redacted = json!({"type": "m.room.message", "content": {}});
        assert_eq!(
            preview_of_event(&redacted).as_deref(),
            Some("Message deleted")
        );

        let member = json!({"type": "m.room.member", "content": {}});
        assert_eq!(preview_of_event(&member), None);
    }

    #[test]
    fn localpart_of_ids() {
        assert_eq!(localpart("@alice:example.org"), "alice");
        assert_eq!(localpart("alice"), "alice");
    }
}
