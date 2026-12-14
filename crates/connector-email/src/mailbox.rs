//! One connected mailbox: a background task that keeps IMAP IDLE open, reconnects after
//! failures and hands new messages to a [`MailSink`], plus sending through SMTP.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use most_analytics::{Event, EventKind, EventSink};
use most_connector::ConnectionState;
use most_types::{
    AccountId, DeliveryStatus, EmailAddress, Message, MessageId, OutgoingBody, OutgoingMessage,
    ServiceKind, TimestampMs,
};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::config::MailboxConfig;
use crate::convert::{conversation_id, to_message};
use crate::error::MailError;
use crate::imap::{self, ImapSession};
use crate::parse::{ParsedAttachment, ParsedEmail, parse};
use crate::smtp::{self, OutFile, OutMail};
use crate::thread::ThreadIndex;

/// How long one IDLE lasts before it is renewed. Servers drop idle clients after 30 minutes.
const IDLE_RENEW: Duration = Duration::from_secs(9 * 60);
const BACKOFF_START: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(60);

/// A new message handed to the consumer.
#[derive(Debug, Clone)]
pub struct Delivered {
    /// The message in the unified model.
    pub message: Message,
    /// The parsed email with attachment bytes, for storing media and the HTML view.
    pub mail: ParsedEmail,
    /// True for history loaded on the first connection, false for live mail.
    pub backlog: bool,
}

/// Receives messages from a mailbox, for example the Matrix application service.
#[async_trait]
pub trait MailSink: Send + Sync {
    /// Called once per new message, oldest first. Redelivery after a restart is possible;
    /// `message.id` is stable, so consumers should deduplicate on it.
    async fn deliver(&self, delivered: Delivered);
}

/// Drops everything.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullSink;

#[async_trait]
impl MailSink for NullSink {
    async fn deliver(&self, _delivered: Delivered) {}
}

/// Forwards messages into a channel.
#[derive(Debug, Clone)]
pub struct ChannelSink(pub mpsc::UnboundedSender<Delivered>);

#[async_trait]
impl MailSink for ChannelSink {
    async fn deliver(&self, delivered: Delivered) {
        let _ = self.0.send(delivered);
    }
}

/// Services a mailbox needs from its owner.
#[derive(Clone)]
pub struct Deps {
    /// Where `message.received` and `message.sent` events go.
    pub events: Arc<dyn EventSink>,
    /// Where new messages go.
    pub sink: Arc<dyn MailSink>,
    /// How many of the newest messages to load on the first connection.
    pub backlog: usize,
}

impl std::fmt::Debug for Deps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Deps")
            .field("backlog", &self.backlog)
            .finish_non_exhaustive()
    }
}

impl Deps {
    /// Dependencies that discard events and messages, with a backlog of 50.
    pub fn null() -> Self {
        Self {
            events: Arc::new(most_analytics::NoopSink),
            sink: Arc::new(NullSink),
            backlog: 50,
        }
    }
}

#[derive(Debug, Clone)]
struct Known {
    message_id: Option<String>,
    references: Vec<String>,
    subject: String,
    from: Option<EmailAddress>,
    to: Vec<EmailAddress>,
}

#[derive(Debug, Default)]
struct Shared {
    threads: Mutex<ThreadIndex>,
    known: Mutex<HashMap<String, Known>>,
}

/// Handle of a running mailbox.
#[derive(Debug)]
pub struct MailboxHandle {
    account: AccountId,
    cfg: MailboxConfig,
    deps: Deps,
    shared: Arc<Shared>,
    state: watch::Receiver<ConnectionState>,
    stop: watch::Sender<bool>,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl MailboxHandle {
    /// Starts watching the mailbox in the background.
    pub fn spawn(account: AccountId, cfg: MailboxConfig, deps: Deps) -> Self {
        let shared = Arc::new(Shared::default());
        let (state_tx, state_rx) = watch::channel(ConnectionState::Connecting);
        let (stop_tx, stop_rx) = watch::channel(false);
        let worker = Worker {
            account: account.clone(),
            cfg: cfg.clone(),
            deps: deps.clone(),
            shared: shared.clone(),
            state: state_tx,
            stop: stop_rx,
        };
        let task = tokio::spawn(worker.run());
        Self {
            account,
            cfg,
            deps,
            shared,
            state: state_rx,
            stop: stop_tx,
            task: Mutex::new(Some(task)),
        }
    }

    /// The account id.
    pub fn account(&self) -> &AccountId {
        &self.account
    }

    /// Current connection state.
    pub fn state(&self) -> ConnectionState {
        *self.state.borrow()
    }

    /// Watches state changes.
    pub fn subscribe_state(&self) -> watch::Receiver<ConnectionState> {
        self.state.clone()
    }

    /// Stops the background task and waits for it to finish.
    pub async fn stop(&self) {
        let _ = self.stop.send(true);
        let task = self.task.lock().ok().and_then(|mut t| t.take());
        if let Some(task) = task {
            let _ = task.await;
        }
    }

    /// Sends a message and returns it as stored in the conversation.
    ///
    /// A reply (`reply_to` set) goes to the sender of the original, with `In-Reply-To` and
    /// `References` filled in, so it lands in the same thread on both sides. Records a
    /// `message.sent` event. The sent mail is not passed to the [`MailSink`]; the caller
    /// stores the returned message.
    pub async fn send(&self, msg: OutgoingMessage) -> Result<Message, MailError> {
        let prefix = format!("email:{}:", self.account);
        let original = msg
            .reply_to
            .as_ref()
            .map(|id| {
                let own = id.as_str().strip_prefix(&prefix).unwrap_or(id.as_str());
                self.shared
                    .known
                    .lock()
                    .ok()
                    .and_then(|k| k.get(own).cloned())
                    .ok_or_else(|| MailError::InvalidInput("unknown message to reply to".into()))
            })
            .transpose()?;

        let mut out = OutMail::default();
        if let Some(orig) = &original {
            let me = self.cfg.address.to_ascii_lowercase();
            out.to = match &orig.from {
                Some(f) if f.address.to_ascii_lowercase() != me => vec![f.clone()],
                _ => orig.to.clone(),
            };
            out.in_reply_to = orig.message_id.clone();
            out.references = orig.references.clone();
            if let Some(id) = &orig.message_id
                && !out.references.contains(id)
            {
                out.references.push(id.clone());
            }
            out.subject = reply_subject(&orig.subject);
        }
        match msg.body {
            OutgoingBody::Text { text } => out.text = text,
            OutgoingBody::Email {
                subject,
                text,
                html,
                to,
                cc,
            } => {
                if !subject.is_empty() {
                    out.subject = subject;
                }
                if !to.is_empty() {
                    out.to = to;
                }
                out.cc = cc;
                out.text = text;
                out.html = html;
            }
        }
        for up in &msg.attachments {
            let data = tokio::fs::read(&up.path)
                .await
                .map_err(|_| MailError::InvalidInput(format!("cannot read {}", up.path)))?;
            let name = up.name.clone().unwrap_or_else(|| {
                std::path::Path::new(&up.path)
                    .file_name()
                    .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned())
            });
            out.files.push(OutFile {
                name,
                mime: up
                    .mime
                    .clone()
                    .unwrap_or_else(|| "application/octet-stream".into()),
                data,
            });
        }

        self.send_mail(out).await
    }

    /// Sends an already prepared mail (headers, recipients and files set by the caller) and
    /// returns it as stored in the conversation.
    ///
    /// For consumers that keep their own record of past mail, such as the Matrix bridge,
    /// and so cannot rely on the in-memory headers of [`MailboxHandle::send`] after a restart.
    pub async fn send_mail(&self, out: OutMail) -> Result<Message, MailError> {
        let id = smtp::send(&self.cfg, &out).await?;

        let parsed = ParsedEmail {
            message_id: Some(id.clone()),
            in_reply_to: out.in_reply_to.clone().into_iter().collect(),
            references: out.references.clone(),
            subject: out.subject.clone(),
            from: Some(EmailAddress {
                address: self.cfg.address.clone(),
                name: self.cfg.display_name.clone(),
            }),
            to: out.to.clone(),
            cc: out.cc.clone(),
            date_ms: Some(TimestampMs::now().0),
            text: out.text.clone(),
            html: out.html.clone(),
            attachments: out
                .files
                .iter()
                .map(|f| ParsedAttachment {
                    name: f.name.clone(),
                    mime: f.mime.clone(),
                    data: f.data.clone(),
                })
                .collect(),
        };
        let message = register(
            &self.shared,
            &self.account,
            &self.cfg.address,
            &parsed,
            DeliveryStatus::Sent,
        );
        self.record(EventKind::MessageSent, &message);
        Ok(message)
    }

    fn record(&self, kind: EventKind, message: &Message) {
        record(&self.deps, &self.account, kind, message);
    }
}

fn record(deps: &Deps, account: &AccountId, kind: EventKind, message: &Message) {
    // Metadata only: no addresses, no text.
    let event = Event::now(kind)
        .with_service(ServiceKind::Email)
        .with_account(account.clone())
        .with_conversation(message.conversation.clone());
    if let Err(e) = deps.events.record(event) {
        tracing::warn!(account = %account, error = %e, "failed to record event");
    }
}

fn reply_subject(subject: &str) -> String {
    let s = subject.trim();
    let lower = s.to_lowercase();
    if lower.starts_with("re:") || lower.starts_with("re :") {
        s.to_owned()
    } else {
        format!("Re: {s}")
    }
}

/// Threads the mail, remembers its headers for later replies and builds the message.
fn register(
    shared: &Shared,
    account: &AccountId,
    my_address: &str,
    mail: &ParsedEmail,
    status: DeliveryStatus,
) -> Message {
    let own = ThreadIndex::own_id(mail);
    let root = shared
        .threads
        .lock()
        .map(|mut t| t.assign(mail))
        .unwrap_or_else(|_| own.clone());
    if let Ok(mut known) = shared.known.lock() {
        known.insert(
            own.clone(),
            Known {
                message_id: mail.message_id.clone(),
                references: mail.references.clone(),
                subject: mail.subject.clone(),
                from: mail.from.clone(),
                to: mail.to.clone(),
            },
        );
    }
    let is_self = mail
        .from
        .as_ref()
        .is_some_and(|f| f.address.eq_ignore_ascii_case(my_address));
    to_message(account, mail, &own, &root, is_self, status)
}

#[derive(Debug, Clone, Copy)]
struct Position {
    uid_validity: u32,
    last_uid: u32,
}

struct Worker {
    account: AccountId,
    cfg: MailboxConfig,
    deps: Deps,
    shared: Arc<Shared>,
    state: watch::Sender<ConnectionState>,
    stop: watch::Receiver<bool>,
}

impl Worker {
    fn set_state(&self, s: ConnectionState) {
        let _ = self.state.send(s);
    }

    async fn stopped(stop: &mut watch::Receiver<bool>) {
        // A dropped sender also means "stop".
        let _ = stop.wait_for(|v| *v).await;
    }

    async fn run(mut self) {
        let mut backoff = BACKOFF_START;
        let mut pos: Option<Position> = None;
        loop {
            if *self.stop.borrow() {
                break;
            }
            self.set_state(ConnectionState::Connecting);
            match self.session_once(&mut pos, &mut backoff).await {
                Ok(()) => break,
                Err(MailError::BadCredentials) => {
                    tracing::warn!(account = %self.account, "mailbox rejected the credentials");
                    self.set_state(ConnectionState::BadCredentials);
                    break;
                }
                Err(e) => {
                    tracing::warn!(account = %self.account, error = %e, "mailbox connection lost");
                    self.set_state(match e {
                        MailError::Network(_) => ConnectionState::TransientDisconnect,
                        _ => ConnectionState::UnknownError,
                    });
                    let mut stop = self.stop.clone();
                    tokio::select! {
                        () = tokio::time::sleep(backoff) => {}
                        () = Self::stopped(&mut stop) => break,
                    }
                    backoff = (backoff * 2).min(BACKOFF_MAX);
                }
            }
        }
        tracing::debug!(account = %self.account, "mailbox task finished");
    }

    async fn session_once(
        &mut self,
        pos: &mut Option<Position>,
        backoff: &mut Duration,
    ) -> Result<(), MailError> {
        let mut session = imap::connect(&self.cfg).await?;
        let folder = imap::select(&mut session, &self.cfg.folder).await?;
        self.set_state(ConnectionState::Connected);
        *backoff = BACKOFF_START;

        self.catch_up(&mut session, folder, pos).await?;

        loop {
            let mut idle = session.idle();
            idle.init().await.map_err(net)?;
            let mut stop = self.stop.clone();
            let stopped = {
                let (wait, _interrupt) = idle.wait_with_timeout(IDLE_RENEW);
                tokio::select! {
                    r = wait => { r.map_err(net)?; false }
                    () = Self::stopped(&mut stop) => true,
                }
            };
            session = idle.done().await.map_err(net)?;
            if stopped {
                let _ = session.logout().await;
                return Ok(());
            }
            let folder = imap::select(&mut session, &self.cfg.folder).await?;
            self.catch_up(&mut session, folder, pos).await?;
        }
    }

    /// Fetches everything newer than the saved position (or the backlog on first contact).
    async fn catch_up(
        &self,
        session: &mut ImapSession,
        folder: imap::FolderState,
        pos: &mut Option<Position>,
    ) -> Result<(), MailError> {
        let newest = folder.uid_next.saturating_sub(1);
        let (set, min_uid, backlog) = match *pos {
            Some(p) if p.uid_validity == folder.uid_validity => {
                (format!("{}:*", p.last_uid + 1), p.last_uid + 1, false)
            }
            _ => {
                *pos = Some(Position {
                    uid_validity: folder.uid_validity,
                    last_uid: newest,
                });
                if self.deps.backlog == 0 || newest == 0 {
                    return Ok(());
                }
                let uids = imap::latest_uids(session, self.deps.backlog).await?;
                if uids.is_empty() {
                    return Ok(());
                }
                let set = uids
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                (set, 0, true)
            }
        };
        if !backlog && newest < min_uid {
            return Ok(());
        }
        for fetched in imap::fetch(session, &set, min_uid).await? {
            self.handle(&fetched.raw, backlog).await;
            if let Some(p) = pos
                && !backlog
            {
                p.last_uid = p.last_uid.max(fetched.uid);
            }
        }
        Ok(())
    }

    async fn handle(&self, raw: &[u8], backlog: bool) {
        let mail = match parse(raw) {
            Ok(m) => m,
            Err(_) => {
                tracing::warn!(account = %self.account, "skipping an unparseable message");
                return;
            }
        };
        let message = register(
            &self.shared,
            &self.account,
            &self.cfg.address,
            &mail,
            DeliveryStatus::Delivered,
        );
        if !backlog && !message.sender.is_self {
            record(
                &self.deps,
                &self.account,
                EventKind::MessageReceived,
                &message,
            );
        }
        self.deps
            .sink
            .deliver(Delivered {
                message,
                mail,
                backlog,
            })
            .await;
    }
}

fn net(e: impl std::fmt::Display) -> MailError {
    MailError::Network(e.to_string())
}

/// Conversation id for a thread root, re-exported for consumers that map rooms.
pub fn thread_conversation(account: &AccountId, root: &str) -> most_types::ConversationId {
    conversation_id(account, root)
}

/// The id a consumer passes as `reply_to` for a mail with this `Message-ID`.
pub fn reply_target(account: &AccountId, message_id: &str) -> MessageId {
    crate::convert::message_id(account, message_id)
}
