//! Integration test of [`MatrixCore`] against a real homeserver.
//!
//! Needs a Matrix server with open registration and MSC4186 sliding sync (CI runs Tuwunel in a
//! container). Set `MOST_TEST_HOMESERVER` to its URL, for example `http://localhost:8008`;
//! `MOST_TEST_REG_TOKEN` is the registration token when the server asks for one. Without the
//! variable the test prints a note and passes, so a plain `cargo test` works everywhere.
//!
//! Two users talk through two cores: text, reaction, reply, file, read marker, the bridge
//! announcement that tells the service of a room, and the offline queue (a TCP proxy between
//! the first core and the server is cut while a message is sent).

use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::ruma::api::client::room::create_room::v3::Request as CreateRoom;
use most_core::api::{CoreApi, CoreEvent, ServerLogin};
use most_core::{CoreConfig, MatrixCore};
use most_types::{
    AttachmentUpload, ConversationFilter, ConversationId, DeliveryStatus, Message, MessageBody,
    OutgoingMessage, ServiceKind,
};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

const WAIT: Duration = Duration::from_secs(60);

fn homeserver() -> Option<String> {
    std::env::var("MOST_TEST_HOMESERVER")
        .ok()
        .filter(|v| !v.is_empty())
}

/// Repeats `check` until it returns `Some`, or panics after [`WAIT`].
async fn eventually<T, F, Fut>(what: &str, mut check: F) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
{
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if let Some(value) = check().await {
            return value;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for: {what}"
        );
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

struct User {
    email: String,
    password: String,
}

impl User {
    fn matrix_localpart(&self) -> String {
        most_core::client::matrix_username(&self.email)
    }
}

/// POSTs JSON and returns the status code and the JSON answer.
async fn post_json(url: &str, body: &serde_json::Value) -> (u16, serde_json::Value) {
    let response = matrix_sdk::reqwest::Client::new()
        .post(url)
        .header("content-type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .unwrap();
    let status = response.status().as_u16();
    let bytes = response.bytes().await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

/// Registers a user with the Matrix client-server API, walking through the interactive-auth
/// stages the server asks for (registration token when configured, then dummy).
async fn register(server: &str, user: &User) {
    let url = format!("{server}/_matrix/client/v3/register");
    let token = std::env::var("MOST_TEST_REG_TOKEN")
        .ok()
        .filter(|t| !t.is_empty());
    let mut body = serde_json::json!({
        "username": user.matrix_localpart(),
        "password": user.password,
        "inhibit_login": true,
    });
    let mut stages: Vec<serde_json::Value> = Vec::new();
    if let Some(token) = token {
        stages.push(serde_json::json!({"type": "m.login.registration_token", "token": token}));
    }
    stages.push(serde_json::json!({"type": "m.login.dummy"}));
    let (mut status, mut answer) = post_json(&url, &body).await;
    for mut stage in stages {
        if status == 200 {
            return;
        }
        assert_eq!(status, 401, "registration failed: {answer}");
        stage["session"] = answer["session"].clone();
        body["auth"] = stage;
        (status, answer) = post_json(&url, &body).await;
    }
    assert_eq!(status, 200, "registration failed: {answer}");
}

fn user(name: &str) -> User {
    let suffix = format!("{}{}", std::process::id(), most_types::TimestampMs::now().0);
    User {
        email: format!("{name}{suffix}@test.example"),
        password: "correct horse battery staple".into(),
    }
}

fn core(dir: &tempfile::TempDir, name: &str) -> MatrixCore {
    let path: PathBuf = dir.path().join(name);
    MatrixCore::new(CoreConfig::new(path))
}

async fn login(core: &MatrixCore, server: &str, user: &User) {
    core.login_server(ServerLogin {
        server_url: server.to_owned(),
        email: user.email.clone(),
        password: user.password.clone(),
    })
    .await
    .expect("login");
}

/// A TCP proxy that can be cut: existing connections are dropped and new ones refused.
struct Proxy {
    url: String,
    online: watch::Sender<bool>,
}

impl Proxy {
    async fn start(target: &str) -> Self {
        let target = target.trim_start_matches("http://").to_owned();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (online, rx) = watch::channel(true);
        tokio::spawn(async move {
            loop {
                let Ok((mut inbound, _)) = listener.accept().await else {
                    return;
                };
                let mut rx = rx.clone();
                if !*rx.borrow() {
                    let _ = inbound.shutdown().await;
                    continue;
                }
                let target = target.clone();
                tokio::spawn(async move {
                    let Ok(mut outbound) = TcpStream::connect(&target).await else {
                        return;
                    };
                    tokio::select! {
                        _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound) => {}
                        _ = async { while *rx.borrow() { if rx.changed().await.is_err() { break; } } } => {}
                    }
                });
            }
        });
        Self { url, online }
    }

    fn set_online(&self, online: bool) {
        self.online.send_replace(online);
    }
}

async fn conversation_of_room(core: &MatrixCore, room: &str) -> Option<most_types::Conversation> {
    core.list_conversations(ConversationFilter::default())
        .await
        .ok()?
        .into_iter()
        .find(|c| c.id.as_str() == room)
}

async fn timeline(core: &MatrixCore, room: &ConversationId) -> Vec<Message> {
    core.get_timeline(room.clone(), None, 50)
        .await
        .map(|p| p.messages)
        .unwrap_or_default()
}

fn text_of(message: &Message) -> Option<&str> {
    match &message.body {
        MessageBody::Text { text } => Some(text),
        _ => None,
    }
}

async fn find_text(core: &MatrixCore, room: &ConversationId, text: &str) -> Option<Message> {
    timeline(core, room)
        .await
        .into_iter()
        .find(|m| text_of(m) == Some(text))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_users_talk_through_the_core() {
    let Some(server) = homeserver() else {
        eprintln!("MOST_TEST_HOMESERVER is not set, skipping the integration test");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (alice, bob) = (user("alice"), user("bob"));
    register(&server, &alice).await;
    register(&server, &bob).await;

    // Alice's core goes through a proxy so that the network can be cut.
    let proxy = Proxy::start(&server).await;
    let alice_core = core(&dir, "alice");
    let bob_core = core(&dir, "bob");
    login(&alice_core, &proxy.url, &alice).await;
    login(&bob_core, &server, &bob).await;
    let mut alice_events = alice_core.subscribe();
    let mut bob_events = bob_core.subscribe();

    // Rooms are created and joined with plain SDK clients (the contract has no such command).
    let bob_admin = Client::builder()
        .homeserver_url(&server)
        .build()
        .await
        .unwrap();
    bob_admin
        .matrix_auth()
        .login_username(bob.matrix_localpart(), &bob.password)
        .await
        .unwrap();
    let bob_user = bob_admin.user_id().unwrap().to_owned();
    let alice_admin = Client::builder()
        .homeserver_url(&server)
        .build()
        .await
        .unwrap();
    alice_admin
        .matrix_auth()
        .login_username(alice.matrix_localpart(), &alice.password)
        .await
        .unwrap();
    let mut request = CreateRoom::new();
    request.invite = vec![bob_user.clone()];
    request.is_direct = true;
    let room = alice_admin.create_room(request).await.unwrap();
    let room_id = ConversationId::new(room.room_id().as_str());

    // Bob sees an invitation (a "request") and accepts it from another device.
    eventually("bob sees the invitation", || async {
        conversation_of_room(&bob_core, room_id.as_str())
            .await
            .filter(|c| c.is_request)
    })
    .await;
    bob_admin.sync_once(Default::default()).await.unwrap();
    bob_admin
        .get_room(room.room_id())
        .unwrap()
        .join()
        .await
        .unwrap();

    eventually("both see the room as a normal conversation", || async {
        let a = conversation_of_room(&alice_core, room_id.as_str()).await?;
        let b = conversation_of_room(&bob_core, room_id.as_str()).await?;
        (!a.is_request && !b.is_request).then_some(())
    })
    .await;
    assert_eq!(
        conversation_of_room(&alice_core, room_id.as_str())
            .await
            .unwrap()
            .service,
        ServiceKind::Matrix
    );

    // Text, with a local echo first and a live event on the other side.
    let echo = alice_core
        .send_message(room_id.clone(), OutgoingMessage::text("привет, Боб"))
        .await
        .unwrap();
    assert_eq!(echo.status, DeliveryStatus::Queued);
    assert!(echo.sender.is_self);
    wait_for_message_event(&mut bob_events, "привет, Боб").await;
    let from_alice = eventually("bob's history has the text", || async {
        find_text(&bob_core, &room_id, "привет, Боб").await
    })
    .await;
    assert!(!from_alice.sender.is_self);
    assert!(from_alice.id.as_str().starts_with('$'));
    eventually("alice's echo is confirmed", || async {
        timeline(&alice_core, &room_id)
            .await
            .iter()
            .any(|m| text_of(m) == Some("привет, Боб") && m.id.as_str().starts_with('$'))
            .then_some(())
    })
    .await;

    // Reaction.
    bob_core
        .react(room_id.clone(), from_alice.id.clone(), "👍".into(), true)
        .await
        .unwrap();
    eventually("alice sees the reaction", || async {
        let m = find_text(&alice_core, &room_id, "привет, Боб").await?;
        m.reactions
            .iter()
            .any(|r| r.emoji == "👍" && r.count == 1 && !r.by_me)
            .then_some(())
    })
    .await;
    eventually("bob's own reaction is flagged", || async {
        let m = find_text(&bob_core, &room_id, "привет, Боб").await?;
        m.reactions
            .iter()
            .any(|r| r.emoji == "👍" && r.by_me)
            .then_some(())
    })
    .await;
    bob_core
        .react(room_id.clone(), from_alice.id.clone(), "👍".into(), false)
        .await
        .unwrap();
    eventually("the reaction is removed", || async {
        let m = find_text(&alice_core, &room_id, "привет, Боб").await?;
        m.reactions.is_empty().then_some(())
    })
    .await;

    // Reply.
    let mut reply = OutgoingMessage::text("и тебе привет");
    reply.reply_to = Some(from_alice.id.clone());
    bob_core.send_message(room_id.clone(), reply).await.unwrap();
    let got = eventually("alice receives the reply", || async {
        find_text(&alice_core, &room_id, "и тебе привет").await
    })
    .await;
    assert_eq!(got.reply_to.as_ref(), Some(&from_alice.id));

    // File.
    let file = dir.path().join("report.txt");
    std::fs::write(&file, b"quarterly numbers").unwrap();
    let mut with_file = OutgoingMessage::text("");
    with_file.attachments = vec![AttachmentUpload {
        path: file.to_string_lossy().into_owned(),
        name: None,
        mime: None,
    }];
    alice_core
        .send_message(room_id.clone(), with_file)
        .await
        .unwrap();
    let file_message = eventually("bob receives the file", || async {
        timeline(&bob_core, &room_id)
            .await
            .into_iter()
            .find(|m| matches!(&m.body, MessageBody::File { attachment, .. } if attachment.name == "report.txt"))
    })
    .await;
    let MessageBody::File { attachment, .. } = &file_message.body else {
        unreachable!()
    };
    assert_eq!(attachment.size_bytes, 17);
    assert_eq!(attachment.mime, "text/plain");

    // Paging: the history is split into pages that chain by `before`.
    let page = bob_core
        .get_timeline(room_id.clone(), None, 2)
        .await
        .unwrap();
    assert_eq!(page.messages.len(), 2);
    let older = bob_core
        .get_timeline(room_id.clone(), Some(page.messages[0].id.clone()), 2)
        .await
        .unwrap();
    assert!(!older.messages.is_empty());
    assert!(older.messages.last().unwrap().timestamp <= page.messages[0].timestamp);

    // Read marker.
    let unread = eventually("bob has unread messages", || async {
        conversation_of_room(&bob_core, room_id.as_str())
            .await
            .filter(|c| c.unread_count > 0)
    })
    .await;
    assert!(unread.unread_count > 0);
    bob_core
        .mark_read(room_id.clone(), file_message.id.clone())
        .await
        .unwrap();
    eventually("bob's unread count is zero", || async {
        conversation_of_room(&bob_core, room_id.as_str())
            .await
            .filter(|c| c.unread_count == 0)
    })
    .await;

    // A room created by a bridge carries `m.bridge` from the start; the core tells the service
    // from it.
    let mut bridged = CreateRoom::new();
    bridged.invite = vec![bob_user.clone()];
    bridged.initial_state = vec![
        matrix_sdk::ruma::serde::Raw::new(&serde_json::json!({
            "type": "m.bridge",
            "state_key": "net.maunium.telegram://telegram/1",
            "content": {
                "bridgebot": "@telegrambot:test",
                "creator": "@x:test",
                "protocol": {"id": "telegram", "displayname": "Telegram"},
                "channel": {"id": "1"}
            }
        }))
        .unwrap()
        .cast_unchecked(),
    ];
    let bridged_room = alice_admin.create_room(bridged).await.unwrap();
    let bridged_id = ConversationId::new(bridged_room.room_id().as_str());
    eventually("bob sees the bridged invitation", || async {
        conversation_of_room(&bob_core, bridged_id.as_str()).await
    })
    .await;
    bob_admin.sync_once(Default::default()).await.unwrap();
    bob_admin
        .get_room(bridged_room.room_id())
        .unwrap()
        .join()
        .await
        .unwrap();
    eventually("the room is recognized as Telegram", || async {
        conversation_of_room(&bob_core, bridged_id.as_str())
            .await
            .filter(|c| c.service == ServiceKind::Telegram && !c.is_request)
    })
    .await;

    // A call notice from a bridge becomes an event.
    bridged_room
        .send(
            matrix_sdk::ruma::events::room::message::RoomMessageEventContent::notice_plain(
                "Incoming call",
            ),
        )
        .await
        .unwrap();
    let call_service = wait_for_call(&mut bob_events).await;
    assert_eq!(call_service, ServiceKind::Telegram);

    // Offline queue: the network is cut, the message waits, then it goes out.
    proxy.set_online(false);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let queued = alice_core
        .send_message(room_id.clone(), OutgoingMessage::text("написано без сети"))
        .await
        .unwrap();
    assert_eq!(queued.status, DeliveryStatus::Queued);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(
        find_text(&bob_core, &room_id, "написано без сети")
            .await
            .is_none(),
        "the message must not arrive while the network is cut"
    );
    proxy.set_online(true);
    eventually(
        "the queued message arrives after the network is back",
        || async { find_text(&bob_core, &room_id, "написано без сети").await },
    )
    .await;
    wait_for_status(&mut alice_events, DeliveryStatus::Sent).await;

    // Logout forgets the session.
    alice_core.logout().await.unwrap();
    assert!(
        alice_core
            .list_conversations(ConversationFilter::default())
            .await
            .is_err()
    );
}

async fn wait_for_message_event(events: &mut most_core::api::EventReceiver, text: &str) -> Message {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(left, events.recv()).await {
            Ok(Ok(CoreEvent::MessageReceived { message })) if text_of(&message) == Some(text) => {
                return message;
            }
            Ok(Ok(_)) | Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {}
            other => panic!("no message event with {text:?}: {other:?}"),
        }
    }
}

async fn wait_for_status(events: &mut most_core::api::EventReceiver, status: DeliveryStatus) {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(left, events.recv()).await {
            Ok(Ok(CoreEvent::MessageStatusChanged { status: s, .. })) if s == status => return,
            Ok(Ok(_)) | Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {}
            other => panic!("no status event {status:?}: {other:?}"),
        }
    }
}

async fn wait_for_call(events: &mut most_core::api::EventReceiver) -> ServiceKind {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(left, events.recv()).await {
            Ok(Ok(CoreEvent::IncomingCallNotice { service, .. })) => return service,
            Ok(Ok(_)) | Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {}
            other => panic!("no incoming call notice: {other:?}"),
        }
    }
}
