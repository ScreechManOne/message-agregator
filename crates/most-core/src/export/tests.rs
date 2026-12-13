use most_types::{
    Attachment, ConversationId, DeliveryStatus, EmailAddress, MediaId, MessageId, Participant,
    Reaction,
};

use super::*;

fn who(name: &str, me: bool) -> Participant {
    Participant {
        contact: None,
        display_name: name.into(),
        external_id: name.to_lowercase(),
        is_self: me,
    }
}

fn message(id: &str, ts: i64, sender: Participant, body: MessageBody) -> Message {
    Message {
        id: MessageId::new(id),
        conversation: ConversationId::new("c1"),
        sender,
        timestamp: TimestampMs(ts),
        body,
        reply_to: None,
        reactions: Vec::new(),
        edited: false,
        status: DeliveryStatus::Delivered,
    }
}

fn attachment(name: &str) -> Attachment {
    Attachment {
        id: MediaId::new("m1"),
        name: name.into(),
        mime: "application/pdf".into(),
        size_bytes: 1024,
        width: None,
        height: None,
        duration_ms: None,
    }
}

fn fixture() -> (ExportMeta, Vec<Message>) {
    let mut thanks = message(
        "m2",
        1_797_201_660_000,
        who("Вы", true),
        MessageBody::Text {
            text: "Спасибо, *посмотрю* <сегодня>".into(),
        },
    );
    thanks.reactions = vec![Reaction {
        emoji: "👍".into(),
        count: 2,
        by_me: false,
    }];
    let messages = vec![
        message(
            "m1",
            1_797_201_600_000,
            who("Анна", false),
            MessageBody::Text {
                text: "Привет!\nСкинула договор & смету".into(),
            },
        ),
        thanks,
        message(
            "m3",
            1_797_205_200_000,
            who("Анна", false),
            MessageBody::File {
                attachment: attachment("договор.pdf"),
                caption: Some("Вот он".into()),
            },
        ),
        message(
            "m4",
            1_797_205_260_000,
            who("Борис", false),
            MessageBody::Email {
                subject: "Счёт".into(),
                text: "Оплатите до пятницы".into(),
                html: Some("<script>alert(1)</script><b>Оплатите</b>".into()),
                to: vec![EmailAddress {
                    address: "me@example.org".into(),
                    name: None,
                }],
                cc: vec![],
                attachments: vec![attachment("счёт.pdf")],
            },
        ),
        message(
            "m5",
            1_797_205_300_000,
            who("Анна", false),
            MessageBody::Notice {
                kind: NoticeKind::MissedCall,
                text: "0:00".into(),
            },
        ),
    ];
    let meta = ExportMeta {
        title: "Анна & Борис <команда>".into(),
        service: ServiceKind::Telegram,
        exported_at: TimestampMs(1_797_300_000_000),
    };
    (meta, messages)
}

fn check_snapshot(name: &str, actual: &str, expected: &str) {
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/export/snapshots")
            .join(name);
        std::fs::write(path, actual).unwrap();
        return;
    }
    assert_eq!(
        actual, expected,
        "snapshot {name} differs; rerun with UPDATE_SNAPSHOTS=1 to update"
    );
}

#[test]
fn markdown_snapshot() {
    let (meta, msgs) = fixture();
    let out = render(&meta, &msgs, ExportFormat::Markdown).unwrap();
    check_snapshot("chat.md", &out, include_str!("snapshots/chat.md"));
}

#[test]
fn html_snapshot() {
    let (meta, msgs) = fixture();
    let out = render(&meta, &msgs, ExportFormat::Html).unwrap();
    check_snapshot("chat.html", &out, include_str!("snapshots/chat.html"));
}

#[test]
fn json_snapshot() {
    let (meta, msgs) = fixture();
    let out = render(&meta, &msgs, ExportFormat::Json).unwrap();
    check_snapshot("chat.json", &out, include_str!("snapshots/chat.json"));
}

#[test]
fn json_is_valid_and_complete() {
    let (meta, msgs) = fixture();
    let out = render(&meta, &msgs, ExportFormat::Json).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["message_count"], 5);
    assert_eq!(v["messages"].as_array().unwrap().len(), 5);
    assert_eq!(v["service"], "telegram");
    // Round trip: the messages come back unchanged.
    let back: Vec<Message> = serde_json::from_value(v["messages"].clone()).unwrap();
    assert_eq!(back, msgs);
}

#[test]
fn html_escapes_and_never_embeds_email_html() {
    let (meta, msgs) = fixture();
    let out = render(&meta, &msgs, ExportFormat::Html).unwrap();
    assert!(!out.contains("<script"));
    assert!(!out.contains("<b>Оплатите"));
    assert!(out.contains("&lt;сегодня&gt;"));
    assert!(out.contains("Анна &amp; Борис &lt;команда&gt;"));
}

#[test]
fn html_uses_only_palette_colors() {
    let (meta, msgs) = fixture();
    let out = render(&meta, &msgs, ExportFormat::Html).unwrap();
    let palette = ["#44bba4", "#e7e5df", "#d3d0cb", "#393e41"];
    let lower = out.to_lowercase();
    let mut found = 0;
    for (i, _) in lower.match_indices('#') {
        let candidate = &lower[i..(i + 7).min(lower.len())];
        if candidate.len() == 7 && candidate[1..].chars().all(|c| c.is_ascii_hexdigit()) {
            assert!(
                palette.contains(&candidate),
                "color {candidate} is not in the palette"
            );
            found += 1;
        }
    }
    assert!(found >= 4);
    assert!(!lower.contains("rgb(") && !lower.contains("hsl("));
}

#[test]
fn time_formatting() {
    assert_eq!(format_time(TimestampMs(0)), "1970-01-01 00:00 UTC");
    assert_eq!(
        format_time(TimestampMs(1_797_201_600_000)),
        "2026-12-13 22:40 UTC"
    );
    assert_eq!(
        format_time(TimestampMs(951_782_400_000)),
        "2000-02-29 00:00 UTC"
    );
    assert_eq!(
        format_time(TimestampMs(-86_400_000)),
        "1969-12-31 00:00 UTC"
    );
}

#[test]
fn empty_chat_exports() {
    let (meta, _) = fixture();
    for f in [
        ExportFormat::Markdown,
        ExportFormat::Html,
        ExportFormat::Json,
    ] {
        assert!(!render(&meta, &[], f).unwrap().is_empty());
    }
}

#[test]
fn files_get_safe_unique_names() {
    let (meta, msgs) = fixture();
    let dir = tempfile::tempdir().unwrap();
    let a = export_to_dir(dir.path(), &meta, &msgs, ExportFormat::Markdown).unwrap();
    let b = export_to_dir(dir.path(), &meta, &msgs, ExportFormat::Markdown).unwrap();
    assert_ne!(a.path, b.path);
    assert_eq!(a.message_count, 5);
    let name = std::path::Path::new(&a.path)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(name, "Анна _ Борис _команда_.md");
    assert!(std::fs::read_to_string(&a.path).unwrap().starts_with("# "));
    assert!(std::path::Path::new(&b.path).ends_with("Анна _ Борис _команда_-2.md"));
}
