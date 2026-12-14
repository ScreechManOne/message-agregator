//! Serde round-trip tests for every public type and wire-format checks.

use most_types::*;
use serde::{Serialize, de::DeserializeOwned};

fn roundtrip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: T) {
    let json = serde_json::to_string(&value).unwrap();
    let back: T = serde_json::from_str(&json).unwrap();
    assert_eq!(value, back, "round-trip changed {json}");
}

fn attachment() -> Attachment {
    Attachment {
        id: MediaId::new("m1"),
        name: "a.png".into(),
        mime: "image/png".into(),
        size_bytes: 5_000_000_000,
        width: Some(10),
        height: Some(20),
        duration_ms: None,
    }
}

fn participant() -> Participant {
    Participant {
        contact: Some(ContactId::new("c1")),
        display_name: "Anna".into(),
        external_id: "+100".into(),
        is_self: false,
    }
}

fn addr() -> EmailAddress {
    EmailAddress {
        address: "a@b.c".into(),
        name: Some("A".into()),
    }
}

#[test]
fn ids_and_time() {
    roundtrip(ConversationId::new("!r:s"));
    roundtrip(MessageId::new("m"));
    roundtrip(AccountId::new("a"));
    roundtrip(ContactId::new("c"));
    roundtrip(UserId::new("u"));
    roundtrip(MediaId::new("x"));
    roundtrip(FolderId::new("f"));
    roundtrip(TimestampMs(1_765_000_000_000));
    assert_eq!(
        serde_json::to_string(&ConversationId::new("x")).unwrap(),
        "\"x\""
    );
    assert_eq!(serde_json::to_string(&TimestampMs(5)).unwrap(), "5");
    assert!(TimestampMs::now().0 > 1_700_000_000_000);
}

#[test]
fn services() {
    for s in ServiceKind::ALL {
        roundtrip(s);
    }
    assert_eq!(
        serde_json::to_string(&ServiceKind::WhatsApp).unwrap(),
        "\"whatsapp\""
    );
    assert_eq!(
        serde_json::to_string(&ServiceKind::GoogleMessages).unwrap(),
        "\"google_messages\""
    );
    assert!(ServiceKind::Slack.in_mvp() && ServiceKind::Slack.is_business());
    assert!(!ServiceKind::Vk.in_mvp());
    assert!(!ServiceKind::Telegram.is_business());
}

#[test]
fn connection_state_uses_contract_names() {
    let json = serde_json::to_string(&ConnectionState::TransientDisconnect).unwrap();
    assert_eq!(json, "\"TRANSIENT_DISCONNECT\"");
}

#[test]
fn accounts_and_conversations() {
    for st in [
        ConnectionState::Connected,
        ConnectionState::Connecting,
        ConnectionState::Backfilling,
        ConnectionState::TransientDisconnect,
        ConnectionState::BadCredentials,
        ConnectionState::UnknownError,
    ] {
        roundtrip(st);
    }
    roundtrip(ConnectedAccount {
        id: AccountId::new("a"),
        service: ServiceKind::Telegram,
        label: "+100".into(),
        state: ConnectionState::Connected,
        connected_at: TimestampMs(1),
    });
    for k in [
        ConversationKind::Direct,
        ConversationKind::Group,
        ConversationKind::Channel,
        ConversationKind::EmailThread,
    ] {
        roundtrip(k);
    }
    roundtrip(Conversation {
        id: ConversationId::new("c"),
        title: "t".into(),
        avatar: Some(MediaId::new("av")),
        service: ServiceKind::Email,
        account: AccountId::new("a"),
        kind: ConversationKind::EmailThread,
        last_message_preview: Some("hi".into()),
        last_activity: TimestampMs(2),
        unread_count: 3,
        pinned: true,
        is_request: false,
        folders: vec![FolderId::new("f")],
    });
    roundtrip(ConversationFilter::default());
    roundtrip(ConversationFilter {
        folder: Some(FolderId::new("f")),
        service: Some(ServiceKind::Discord),
        account: Some(AccountId::new("a")),
        unread_only: true,
        requests: Some(false),
        limit: Some(10),
        offset: Some(5),
    });
}

#[test]
fn messages() {
    for s in [
        DeliveryStatus::Queued,
        DeliveryStatus::Sending,
        DeliveryStatus::Sent,
        DeliveryStatus::Delivered,
        DeliveryStatus::Read,
        DeliveryStatus::Failed,
    ] {
        roundtrip(s);
    }
    roundtrip(participant());
    roundtrip(attachment());
    roundtrip(addr());
    let bodies = vec![
        MessageBody::Text { text: "hi".into() },
        MessageBody::Email {
            subject: "s".into(),
            text: "t".into(),
            html: Some("<p>t</p>".into()),
            to: vec![addr()],
            cc: vec![],
            attachments: vec![attachment()],
        },
        MessageBody::Image {
            attachment: attachment(),
            caption: Some("c".into()),
        },
        MessageBody::File {
            attachment: attachment(),
            caption: None,
        },
        MessageBody::Voice {
            attachment: attachment(),
            waveform: vec![0, 128, 255],
        },
        MessageBody::Video {
            attachment: attachment(),
            caption: None,
            kind: VideoKind::Round,
            thumbnail: Some(MediaId::new("mxc://e/t")),
        },
        MessageBody::Audio {
            attachment: attachment(),
            caption: Some("song".into()),
        },
        MessageBody::Notice {
            kind: NoticeKind::IncomingCall,
            text: "call".into(),
        },
    ];
    for b in bodies {
        roundtrip(b.clone());
        roundtrip(Message {
            id: MessageId::new("m"),
            conversation: ConversationId::new("c"),
            sender: participant(),
            timestamp: TimestampMs(3),
            body: b,
            reply_to: Some(MessageId::new("p")),
            reactions: vec![Reaction {
                emoji: "👍".into(),
                count: 2,
                by_me: true,
            }],
            edited: true,
            status: DeliveryStatus::Read,
        });
    }
    for k in [
        NoticeKind::Info,
        NoticeKind::IncomingCall,
        NoticeKind::MissedCall,
        NoticeKind::System,
    ] {
        roundtrip(k);
    }
    roundtrip(OutgoingMessage::text("hi"));
    roundtrip(OutgoingMessage {
        body: OutgoingBody::Email {
            subject: "s".into(),
            text: "t".into(),
            html: None,
            to: vec![addr()],
            cc: vec![addr()],
        },
        attachments: vec![AttachmentUpload {
            path: "/x".into(),
            name: None,
            mime: Some("a/b".into()),
        }],
        reply_to: Some(MessageId::new("p")),
        via_account: Some(AccountId::new("a2")),
        client_txn_id: Some("tx".into()),
    });
    roundtrip(TimelinePage {
        messages: vec![],
        has_more: true,
    });
}

#[test]
fn message_body_wire_format_is_tagged() {
    let json = serde_json::to_value(MessageBody::Text { text: "x".into() }).unwrap();
    assert_eq!(json, serde_json::json!({"type": "text", "text": "x"}));
}

#[test]
fn preview() {
    assert_eq!(MessageBody::Text { text: "a".into() }.preview(), "a");
    assert_eq!(
        MessageBody::Voice {
            attachment: attachment(),
            waveform: vec![]
        }
        .preview(),
        "Voice message"
    );
    assert_eq!(
        MessageBody::Video {
            attachment: attachment(),
            caption: None,
            kind: VideoKind::Gif,
            thumbnail: None
        }
        .preview(),
        "GIF"
    );
    assert_eq!(
        MessageBody::Image {
            attachment: attachment(),
            caption: None
        }
        .preview(),
        "Photo"
    );
}

#[test]
fn contacts_search_folders() {
    let identity = Identity {
        service: ServiceKind::WhatsApp,
        account: AccountId::new("a"),
        external_id: "1".into(),
        handle: Some("+100".into()),
    };
    roundtrip(identity.clone());
    roundtrip(Contact {
        id: ContactId::new("c"),
        display_name: "Anna".into(),
        avatar: None,
        identities: vec![identity],
    });
    roundtrip(MergeSuggestion {
        first: ContactId::new("a"),
        second: ContactId::new("b"),
        reason: "same phone".into(),
        confidence: 0.5,
    });
    roundtrip(SearchQuery::default());
    roundtrip(SearchQuery {
        text: "invoice".into(),
        from: Some(ContactId::new("c")),
        service: Some(ServiceKind::Email),
        account: Some(AccountId::new("a")),
        conversation: Some(ConversationId::new("x")),
        after: Some(TimestampMs(1)),
        before: Some(TimestampMs(2)),
        has_attachments: Some(true),
        limit: Some(20),
        offset: Some(0),
    });
    roundtrip(SearchHit {
        conversation: ConversationId::new("c"),
        message: MessageId::new("m"),
        service: ServiceKind::Slack,
        snippet: "...".into(),
        timestamp: TimestampMs(1),
        score: 1.5,
    });
    let rule = FolderRule {
        id: None,
        name: "Work".into(),
        match_all: true,
        conditions: vec![
            RuleCondition::Service {
                service: ServiceKind::Slack,
            },
            RuleCondition::Account {
                account: AccountId::new("a"),
            },
            RuleCondition::Contact {
                contact: ContactId::new("c"),
            },
            RuleCondition::TextContains { text: "x".into() },
            RuleCondition::Unread,
            RuleCondition::Pinned,
        ],
    };
    roundtrip(rule.clone());
    roundtrip(Folder {
        id: FolderId::new("f"),
        name: "Work".into(),
        rule: Some(rule),
        unread_count: 1,
    });
    for f in [
        ExportFormat::Markdown,
        ExportFormat::Html,
        ExportFormat::Json,
    ] {
        roundtrip(f);
    }
    roundtrip(ExportResult {
        path: "/x.md".into(),
        message_count: 4,
    });
}

#[test]
fn typescript_export_works() {
    let types = register_types(specta::Types::default());
    let ts = specta_typescript::Typescript::default()
        .export(&types, specta_serde::Format)
        .expect("all types must be exportable to TypeScript");
    assert!(ts.contains("ConversationId"));
    assert!(ts.contains("MessageBody"));
}
