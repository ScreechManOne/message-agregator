//! Integration tests against a GreenMail server (plain IMAP/SMTP on localhost).
//!
//! They run only when `GREENMAIL_HOST` is set, with users `user1:pw1@example.com` and
//! `user2:pw2@example.com`, as the CI workflow `email-integration.yml` does. Ports default to
//! GreenMail's test setup: SMTP 3025, IMAP 3143.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use connector_email::config::{Auth, MailboxConfig, Security, ServerConfig};
use connector_email::mailbox::{ChannelSink, Delivered, Deps, MailboxHandle};
use connector_email::secret::Secret;
use connector_email::smtp::{self, OutMail};
use most_analytics::{EventKind, MemorySink};
use most_connector::ConnectionState;
use most_types::{AccountId, EmailAddress, MessageBody, OutgoingMessage};
use tokio::sync::mpsc;
use tracing_subscriber::util::SubscriberInitExt;

fn host() -> Option<String> {
    std::env::var("GREENMAIL_HOST")
        .ok()
        .filter(|h| !h.is_empty())
}

fn port(var: &str, default: u16) -> u16 {
    std::env::var(var)
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(default)
}

fn cfg(host: &str, user: &str, password: &str) -> MailboxConfig {
    MailboxConfig::new(
        format!("{user}@example.com"),
        ServerConfig::new(host, port("GREENMAIL_IMAP_PORT", 3143), Security::Plain),
        ServerConfig::new(host, port("GREENMAIL_SMTP_PORT", 3025), Security::Plain),
        Auth::Password {
            user: user.into(),
            password: Secret::new(password),
        },
    )
}

fn addr(a: &str) -> EmailAddress {
    EmailAddress {
        address: a.into(),
        name: None,
    }
}

async fn wait_state(h: &MailboxHandle, want: ConnectionState) {
    let mut rx = h.subscribe_state();
    tokio::time::timeout(Duration::from_secs(15), rx.wait_for(|s| *s == want))
        .await
        .unwrap_or_else(|_| panic!("state never became {want:?}, is {:?}", h.state()))
        .unwrap();
}

async fn next(rx: &mut mpsc::UnboundedReceiver<Delivered>) -> Delivered {
    tokio::time::timeout(Duration::from_secs(15), rx.recv())
        .await
        .expect("no message within 15 s")
        .expect("channel closed")
}

#[tokio::test(flavor = "multi_thread")]
async fn mail_arrives_through_idle_and_reply_goes_out_through_smtp() {
    let Some(host) = host() else {
        eprintln!("GREENMAIL_HOST is not set, skipping");
        return;
    };
    let (tx1, mut rx1) = mpsc::unbounded_channel();
    let (tx2, mut rx2) = mpsc::unbounded_channel();
    let events1 = Arc::new(MemorySink::default());
    let events2 = Arc::new(MemorySink::default());
    let deps = |events: &Arc<MemorySink>, tx| Deps {
        events: events.clone(),
        sink: Arc::new(ChannelSink(tx)),
        backlog: 0,
    };
    let user1 = MailboxHandle::spawn(
        AccountId::new("user1"),
        cfg(&host, "user1", "pw1"),
        deps(&events1, tx1),
    );
    let user2 = MailboxHandle::spawn(
        AccountId::new("user2"),
        cfg(&host, "user2", "pw2"),
        deps(&events2, tx2),
    );
    wait_state(&user1, ConnectionState::Connected).await;
    wait_state(&user2, ConnectionState::Connected).await;

    // user2 -> user1, delivered to user1 by IDLE.
    smtp::send(
        &cfg(&host, "user2", "pw2"),
        &OutMail {
            to: vec![addr("user1@example.com")],
            subject: "Привет из GreenMail".into(),
            text: "Как дела? Это письмо на русском.".into(),
            html: Some("<p>Как <b>дела</b>?</p>".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let first = next(&mut rx1).await;
    assert!(!first.backlog);
    let MessageBody::Email {
        subject,
        text,
        html,
        ..
    } = &first.message.body
    else {
        panic!("not an email body");
    };
    assert_eq!(subject, "Привет из GreenMail");
    assert!(text.contains("Как дела?"));
    assert!(html.as_deref().unwrap().contains("<b>дела</b>"));
    assert_eq!(first.message.sender.external_id, "user2@example.com");
    assert!(!first.message.sender.is_self);

    // user1 replies through SMTP; user2 receives it in the same thread.
    let mut reply = OutgoingMessage::text("Спасибо, всё хорошо!");
    reply.reply_to = Some(first.message.id.clone());
    let sent = user1.send(reply).await.unwrap();
    assert_eq!(sent.reply_to.as_ref(), Some(&first.message.id));
    assert_eq!(sent.conversation, first.message.conversation);

    let got = next(&mut rx2).await;
    let MessageBody::Email { subject, text, .. } = &got.message.body else {
        panic!("not an email body");
    };
    assert_eq!(subject, "Re: Привет из GreenMail");
    assert!(text.contains("всё хорошо"));
    assert_eq!(
        got.mail.in_reply_to,
        first.mail.message_id.iter().cloned().collect::<Vec<_>>()
    );
    assert_eq!(got.mail.message_id.as_deref(), sent_id(&sent).as_deref());

    // Events: metadata only.
    assert_eq!(
        events1.kinds(),
        vec![EventKind::MessageReceived, EventKind::MessageSent]
    );
    assert_eq!(events2.kinds(), vec![EventKind::MessageReceived]);
    for e in events1.events() {
        assert!(e.meta.is_empty());
        let json = serde_json::to_string(&e).unwrap();
        assert!(!json.contains("Привет") && !json.contains("example.com"));
    }

    user1.stop().await;
    user2.stop().await;
}

fn sent_id(m: &most_types::Message) -> Option<String> {
    m.id.as_str()
        .rsplit_once(':')
        .map(|(_, id)| id.to_owned())
        .and_then(|_| {
            m.id.as_str()
                .strip_prefix("email:user1:")
                .map(str::to_owned)
        })
}

#[derive(Clone, Default)]
struct LogBuf(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for LogBuf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogBuf {
    type Writer = LogBuf;
    fn make_writer(&'a self) -> LogBuf {
        self.clone()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_password_is_reported_and_never_logged() {
    let Some(host) = host() else {
        eprintln!("GREENMAIL_HOST is not set, skipping");
        return;
    };
    let buf = LogBuf::default();
    // Global: the mailbox task runs on another thread. This is the only test that logs.
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(buf.clone())
        .finish()
        .try_init()
        .expect("global subscriber");

    let h = MailboxHandle::spawn(
        AccountId::new("bad"),
        cfg(&host, "user1", "super-secret-wrong-pw"),
        Deps::null(),
    );
    wait_state(&h, ConnectionState::BadCredentials).await;
    h.stop().await;

    let logs = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("rejected the credentials"));
    assert!(!logs.contains("super-secret-wrong-pw"));
    assert!(
        !format!("{:?}", cfg(&host, "user1", "super-secret-wrong-pw")).contains("super-secret")
    );
}
