//! The same behaviour from every [`Store`]: in memory and in PostgreSQL.
//!
//! The PostgreSQL test needs `DATABASE_URL` (CI provides it); `#[sqlx::test]` creates a
//! throwaway database for it.

use most_email_bridge::store::{
    AuthKind, LoginRecord, MailMeta, MemoryStore, MessageRecord, PgStore, RoomRecord, ServerSpec,
    Store,
};
use most_types::EmailAddress;

fn login(id: &str, owner: &str) -> LoginRecord {
    LoginRecord {
        login_id: id.into(),
        owner: owner.into(),
        address: id.into(),
        display_name: Some("Ann".into()),
        imap: ServerSpec {
            host: "imap.example.org".into(),
            port: 993,
            security: "tls".into(),
        },
        smtp: ServerSpec {
            host: "smtp.example.org".into(),
            port: 587,
            security: "starttls".into(),
        },
        auth: AuthKind::Password,
        secret: vec![1, 2, 3, 4],
    }
}

fn msg(login: &str, id: &str, room: &str, event: &str, incoming: bool) -> MessageRecord {
    MessageRecord {
        login_id: login.into(),
        message_id: id.into(),
        room_id: room.into(),
        event_id: event.into(),
        meta: MailMeta {
            message_id: format!("own-{id}"),
            references: vec!["root".into()],
            subject: "Plan".into(),
            from: Some(EmailAddress {
                address: "bob@example.org".into(),
                name: Some("Bob".into()),
            }),
            to: vec![EmailAddress {
                address: login.into(),
                name: None,
            }],
            cc: vec![],
            incoming,
            date_ms: 1_700_000_000_000,
        },
    }
}

async fn contract(s: &dyn Store) {
    // Logins.
    assert!(s.login("a@x.org").await.unwrap().is_none());
    s.put_login(&login("a@x.org", "@u:s")).await.unwrap();
    s.put_login(&login("b@x.org", "@u:s")).await.unwrap();
    let mut changed = login("a@x.org", "@u:s");
    changed.secret = vec![9];
    s.put_login(&changed).await.unwrap();
    assert_eq!(s.login("a@x.org").await.unwrap().unwrap(), changed);
    let all: Vec<_> = s
        .logins()
        .await
        .unwrap()
        .into_iter()
        .map(|l| l.login_id)
        .collect();
    assert_eq!(all, ["a@x.org", "b@x.org"]);

    // Rooms: a thread key and an alias lead to the same room.
    let room = RoomRecord {
        login_id: "a@x.org".into(),
        conv_key: "k1".into(),
        room_id: "!r1:s".into(),
        subject: "Plan".into(),
    };
    s.put_room(&room).await.unwrap();
    s.put_room(&RoomRecord {
        conv_key: "k2".into(),
        ..room.clone()
    })
    .await
    .unwrap();
    assert_eq!(s.room("a@x.org", "k1").await.unwrap().unwrap(), room);
    assert_eq!(
        s.room("a@x.org", "k2").await.unwrap().unwrap().room_id,
        "!r1:s"
    );
    assert!(s.room("b@x.org", "k1").await.unwrap().is_none());
    assert_eq!(
        s.room_by_id("!r1:s").await.unwrap().unwrap().login_id,
        "a@x.org"
    );
    assert!(s.room_by_id("!nope:s").await.unwrap().is_none());

    // Messages.
    let first = msg("a@x.org", "m1", "!r1:s", "$e1", true);
    assert!(s.put_message(&first).await.unwrap());
    assert!(
        !s.put_message(&first).await.unwrap(),
        "a second insert changes nothing"
    );
    assert!(
        s.put_message(&msg("a@x.org", "m2", "!r1:s", "$e2", false))
            .await
            .unwrap()
    );
    assert!(
        s.put_message(&msg("a@x.org", "m3", "!r1:s", "$e3", true))
            .await
            .unwrap()
    );
    assert_eq!(s.message("a@x.org", "m1").await.unwrap().unwrap(), first);
    assert!(s.message("b@x.org", "m1").await.unwrap().is_none());
    assert_eq!(
        s.message_by_event("!r1:s", "$e2")
            .await
            .unwrap()
            .unwrap()
            .message_id,
        "m2"
    );
    assert!(
        s.message_by_event("!other:s", "$e2")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        s.last_incoming("!r1:s").await.unwrap().unwrap().message_id,
        "m3"
    );
    assert!(s.last_incoming("!none:s").await.unwrap().is_none());
    let ids = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        s.room_of_messages("a@x.org", &ids(&["zzz", "m1"]))
            .await
            .unwrap()
            .as_deref(),
        Some("!r1:s")
    );
    assert!(
        s.room_of_messages("a@x.org", &ids(&["zzz"]))
            .await
            .unwrap()
            .is_none()
    );
    assert!(s.room_of_messages("a@x.org", &[]).await.unwrap().is_none());

    // Handled events.
    assert!(s.claim_event("$x").await.unwrap());
    assert!(!s.claim_event("$x").await.unwrap());

    // Deleting a login keeps history.
    s.delete_login("a@x.org").await.unwrap();
    assert!(s.login("a@x.org").await.unwrap().is_none());
    assert!(s.message("a@x.org", "m1").await.unwrap().is_some());
    assert!(s.room_by_id("!r1:s").await.unwrap().is_some());
}

#[tokio::test]
async fn memory_store_follows_the_contract() {
    contract(&MemoryStore::new()).await;
}

#[sqlx::test(migrations = "./migrations")]
async fn postgres_store_follows_the_contract(pool: sqlx::PgPool) {
    let store = PgStore::new(pool);
    // The migration is applied by the test harness; applying it again must be harmless.
    store.migrate().await.unwrap();
    contract(&store).await;
}
