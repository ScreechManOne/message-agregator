use std::time::{Duration, Instant};

use most_types::{
    Attachment, ContactId, MediaId, Participant, SearchQuery, ServiceKind, TimestampMs,
};

use super::*;

fn ctx(service: ServiceKind, account: &str) -> MessageContext {
    MessageContext {
        service,
        account: AccountId::new(account),
    }
}

fn msg(id: &str, conv: &str, contact: Option<&str>, ts: i64, body: MessageBody) -> Message {
    Message {
        id: MessageId::new(id),
        conversation: ConversationId::new(conv),
        sender: Participant {
            contact: contact.map(ContactId::new),
            display_name: "Anna".into(),
            external_id: "anna".into(),
            is_self: false,
        },
        timestamp: TimestampMs(ts),
        body,
        reply_to: None,
        reactions: Vec::new(),
        edited: false,
        status: most_types::DeliveryStatus::Delivered,
    }
}

fn text(t: &str) -> MessageBody {
    MessageBody::Text { text: t.into() }
}

fn file(name: &str) -> MessageBody {
    MessageBody::File {
        attachment: Attachment {
            id: MediaId::new("m1"),
            name: name.into(),
            mime: "application/pdf".into(),
            size_bytes: 10,
            width: None,
            height: None,
            duration_ms: None,
        },
        caption: None,
    }
}

fn q(text: &str) -> SearchQuery {
    SearchQuery {
        text: text.into(),
        ..SearchQuery::default()
    }
}

fn ids(hits: &[SearchHit]) -> Vec<String> {
    let mut v: Vec<String> = hits.iter().map(|h| h.message.to_string()).collect();
    v.sort();
    v
}

fn sample() -> SearchIndex {
    let idx = SearchIndex::in_ram().unwrap();
    let tg = ctx(ServiceKind::Telegram, "acc-tg");
    let sl = ctx(ServiceKind::Slack, "acc-slack");
    let em = ctx(ServiceKind::Email, "acc-mail");
    let items = [
        (
            msg(
                "1",
                "c1",
                Some("anna"),
                1_000,
                text("Подпишите договор до пятницы"),
            ),
            tg.clone(),
        ),
        (
            msg(
                "2",
                "c1",
                Some("boris"),
                2_000,
                text("Условия договора обсудим завтра"),
            ),
            tg.clone(),
        ),
        (
            msg(
                "3",
                "c2",
                Some("anna"),
                3_000,
                text("Встреча с договором на подписание"),
            ),
            sl.clone(),
        ),
        (
            msg(
                "4",
                "c3",
                Some("boris"),
                4_000,
                text("Lunch tomorrow? Bring the contracts"),
            ),
            em.clone(),
        ),
        (
            msg("5", "c3", None, 5_000, file("договор-аренды.pdf")),
            em.clone(),
        ),
        (
            msg("6", "c2", Some("anna"), 6_000, text("Просто привет")),
            sl,
        ),
    ];
    idx.index_messages(items.iter().map(|(m, c)| (m, c)))
        .unwrap();
    idx
}

#[test]
fn russian_morphology_finds_word_forms() {
    let idx = sample();
    let hits = idx.search(&q("договор")).unwrap();
    assert_eq!(ids(&hits), ["1", "2", "3", "5"]);
}

#[test]
fn english_morphology_finds_word_forms() {
    let idx = sample();
    assert_eq!(ids(&idx.search(&q("contract")).unwrap()), ["4"]);
}

#[test]
fn snippet_contains_the_match() {
    let idx = sample();
    let hits = idx.search(&q("договором")).unwrap();
    assert!(
        hits.iter().any(|h| h.snippet.contains("договор")),
        "{hits:?}"
    );
}

#[test]
fn all_words_must_match() {
    let idx = sample();
    assert_eq!(ids(&idx.search(&q("договор пятницы")).unwrap()), ["1"]);
}

#[test]
fn filters_combine() {
    let idx = sample();
    let mut query = q("договор");
    query.service = Some(ServiceKind::Telegram);
    assert_eq!(ids(&idx.search(&query).unwrap()), ["1", "2"]);

    query.from = Some(ContactId::new("boris"));
    assert_eq!(ids(&idx.search(&query).unwrap()), ["2"]);

    let mut by_account = q("договор");
    by_account.account = Some(AccountId::new("acc-slack"));
    assert_eq!(ids(&idx.search(&by_account).unwrap()), ["3"]);

    let mut by_conv = q("договор");
    by_conv.conversation = Some(ConversationId::new("c1"));
    assert_eq!(ids(&idx.search(&by_conv).unwrap()), ["1", "2"]);
}

#[test]
fn period_filter_is_half_open() {
    let idx = sample();
    let mut query = q("договор");
    query.after = Some(TimestampMs(2_000));
    query.before = Some(TimestampMs(5_000));
    assert_eq!(ids(&idx.search(&query).unwrap()), ["2", "3"]);
}

#[test]
fn attachment_filter() {
    let idx = sample();
    let mut with = q("договор");
    with.has_attachments = Some(true);
    assert_eq!(ids(&idx.search(&with).unwrap()), ["5"]);
    let mut without = q("договор");
    without.has_attachments = Some(false);
    assert_eq!(ids(&idx.search(&without).unwrap()), ["1", "2", "3"]);
}

#[test]
fn filters_without_text_list_newest_first() {
    let idx = sample();
    let query = SearchQuery {
        service: Some(ServiceKind::Telegram),
        ..SearchQuery::default()
    };
    let hits = idx.search(&query).unwrap();
    let order: Vec<&str> = hits.iter().map(|h| h.message.as_str()).collect();
    assert_eq!(order, ["2", "1"]);
    assert_eq!(hits[0].service, ServiceKind::Telegram);
}

#[test]
fn limit_and_offset_page_through_hits() {
    let idx = sample();
    let mut query = SearchQuery {
        limit: Some(2),
        ..SearchQuery::default()
    };
    let first = idx.search(&query).unwrap();
    query.offset = Some(2);
    let second = idx.search(&query).unwrap();
    assert_eq!(first.len(), 2);
    assert_eq!(second.len(), 2);
    assert!(
        first
            .iter()
            .all(|a| second.iter().all(|b| a.message != b.message))
    );
}

#[test]
fn reindexing_replaces_and_removal_deletes() {
    let idx = sample();
    let c = ctx(ServiceKind::Telegram, "acc-tg");
    let edited = msg("1", "c1", Some("anna"), 1_000, text("Теперь про отпуск"));
    idx.index_message(&edited, &c).unwrap();
    idx.remove_message(&MessageId::new("2")).unwrap();
    idx.commit().unwrap();
    assert_eq!(ids(&idx.search(&q("договор")).unwrap()), ["3", "5"]);
    assert_eq!(ids(&idx.search(&q("отпуск")).unwrap()), ["1"]);
    idx.remove_conversation(&ConversationId::new("c3")).unwrap();
    idx.commit().unwrap();
    assert_eq!(idx.len().unwrap(), 3);
}

#[test]
fn garbage_query_does_not_fail() {
    let idx = sample();
    assert!(idx.search(&q("\"unclosed (")).is_ok());
}

#[test]
fn index_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    {
        let idx = SearchIndex::open_in_dir(dir.path()).unwrap();
        let m = msg("1", "c1", None, 1, text("Привет, мир"));
        idx.index_messages([(&m, &ctx(ServiceKind::Telegram, "a"))])
            .unwrap();
    }
    let idx = SearchIndex::open_in_dir(dir.path()).unwrap();
    assert_eq!(ids(&idx.search(&q("привет")).unwrap()), ["1"]);
}

#[test]
fn ten_thousand_messages_index_and_search_quickly() {
    let words = [
        "договор",
        "встреча",
        "отчёт",
        "invoice",
        "проект",
        "оплата",
        "meeting",
        "документы",
        "срок",
        "согласование",
    ];
    let c = ctx(ServiceKind::Telegram, "acc");
    let messages: Vec<Message> = (0..10_000)
        .map(|i| {
            let t = format!(
                "{} {} {} номер {i}",
                words[i % 10],
                words[(i / 10) % 10],
                words[(i / 100) % 10]
            );
            msg(
                &format!("m{i}"),
                &format!("c{}", i % 50),
                None,
                i as i64,
                text(&t),
            )
        })
        .collect();
    let started = Instant::now();
    let idx = SearchIndex::in_ram().unwrap();
    idx.index_messages(messages.iter().map(|m| (m, &c)))
        .unwrap();
    let built = started.elapsed();
    assert_eq!(idx.len().unwrap(), 10_000);

    let started = Instant::now();
    let hits = idx.search(&q("договору")).unwrap();
    let searched = started.elapsed();
    assert!(!hits.is_empty());
    // Generous limits so slow shared CI runners in debug mode stay green.
    assert!(
        built < Duration::from_secs(30),
        "index build took {built:?}"
    );
    assert!(
        searched < Duration::from_secs(1),
        "search took {searched:?}"
    );
}
