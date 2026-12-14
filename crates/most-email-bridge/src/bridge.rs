//! The bridge itself: mailboxes on one side, Matrix rooms on the other.
//!
//! * Every connected mailbox runs a [`MailboxHandle`] whose new mail ends up in
//!   [`Bridge::on_mail`]: one room per thread, one ghost user per sender, attachments as
//!   Matrix media, the HTML part as an uploaded file for the "show as email" view.
//! * A message the owner writes in such a room goes to [`Bridge::on_room_message`] and is sent
//!   by SMTP as the owner, as a reply in the same thread.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use connector_email::connector::verify;
use connector_email::mailbox::{Delivered, Deps, MailSink, MailboxHandle};
use connector_email::parse::ParsedEmail;
use connector_email::providers::OAuthKind;
use connector_email::smtp::{OutFile, OutMail};
use connector_email::thread::{ThreadIndex, stable_hash};
use most_analytics::EventSink;
use most_connector::ConnectionState;
use most_types::{AccountId, EmailAddress};
use serde_json::{Value, json};

use crate::crypto::SecretBox;
use crate::discover::Resolver;
use crate::error::{BridgeError, Result};
use crate::ids::Naming;
use crate::matrix::Matrix;
use crate::oauth::{self, OAuthSettings};
use crate::secrets::{Credentials, NewLogin, mailbox_config, open_credentials, seal_login};
use crate::store::{LoginRecord, MailMeta, MessageRecord, RoomRecord, Store};

/// Largest attachment in either direction.
pub const MAX_FILE: usize = 25 * 1024 * 1024;
/// Text of one Matrix event is cut here; the whole mail stays in the HTML file.
const MAX_BODY: usize = 28_000;
const MAX_HTML: usize = 8 * 1024 * 1024;

/// Settings that do not come from the environment directly.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Names of the bot and ghosts.
    pub naming: Naming,
    /// Newest mails loaded when a mailbox connects.
    pub backlog: usize,
    /// Mailboxes per Matrix user.
    pub max_logins_per_user: usize,
    /// OAuth settings.
    pub oauth: OAuthSettings,
}

/// What the bridge is built from.
#[derive(Clone)]
pub struct Parts {
    /// Settings.
    pub settings: Settings,
    /// Storage.
    pub store: Arc<dyn Store>,
    /// Homeserver client.
    pub matrix: Matrix,
    /// Key for stored passwords.
    pub secret: SecretBox,
    /// Where analytics events go.
    pub events: Arc<dyn EventSink>,
    /// Finds mail servers.
    pub resolver: Arc<dyn Resolver>,
}

/// The bridge.
pub struct Bridge {
    pub(crate) settings: Settings,
    pub(crate) store: Arc<dyn Store>,
    pub(crate) matrix: Matrix,
    pub(crate) secret: SecretBox,
    pub(crate) resolver: Arc<dyn Resolver>,
    events: Arc<dyn EventSink>,
    http: reqwest::Client,
    mailboxes: Mutex<HashMap<String, Arc<MailboxHandle>>>,
    /// Logins whose OAuth grant was revoked.
    revoked: Mutex<HashSet<String>>,
    /// Ghosts known to exist, with the name they have now.
    ghosts: Mutex<HashMap<String, String>>,
    /// (room, user) pairs known to be joined.
    members: Mutex<HashSet<(String, String)>>,
    /// Room creation is serialized so one thread never gets two rooms.
    create_room: tokio::sync::Mutex<()>,
    self_ref: Weak<Bridge>,
}

impl std::fmt::Debug for Parts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Parts").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Bridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bridge").finish_non_exhaustive()
    }
}

struct LoginSink {
    bridge: Weak<Bridge>,
    login: String,
}

#[async_trait]
impl MailSink for LoginSink {
    async fn deliver(&self, delivered: Delivered) {
        let Some(bridge) = self.bridge.upgrade() else {
            return;
        };
        if let Err(e) = bridge.on_mail(&self.login, delivered).await {
            // The mail is not recorded, so a later redelivery (reconnect, restart) retries it.
            tracing::warn!(login = %self.login, error = %e, "could not bridge a mail");
        }
    }
}

fn addr_json(a: &EmailAddress) -> Value {
    json!({ "address": a.address, "name": a.name })
}

/// Cuts text to `max` bytes at a character boundary.
pub fn truncate(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n… (the rest is in the full email)", &text[..end])
}

fn clean_subject(subject: &str) -> String {
    let mut s = subject.trim();
    loop {
        let lower = s.to_lowercase();
        let cut = ["re:", "fwd:", "fw:", "ответ:", "пересл:"]
            .iter()
            .find(|p| lower.starts_with(**p))
            .map(|p| p.len());
        match cut {
            Some(n) => s = s[n..].trim_start(),
            None => break,
        }
    }
    if s.is_empty() {
        "(no subject)".into()
    } else {
        s.chars().take(200).collect()
    }
}

fn reply_subject(subject: &str) -> String {
    let s = subject.trim();
    let lower = s.to_lowercase();
    if lower.starts_with("re:") || lower.starts_with("ответ:") {
        s.to_owned()
    } else {
        format!("Re: {s}")
    }
}

fn txn(kind: &str, parts: &[&str]) -> String {
    format!("{kind}{}", stable_hash(&parts.join("\u{1}")))
}

fn msgtype_of(mime: &str) -> &'static str {
    match mime.split('/').next().unwrap_or_default() {
        "image" => "m.image",
        "video" => "m.video",
        "audio" => "m.audio",
        _ => "m.file",
    }
}

impl Bridge {
    /// Builds the bridge. Call [`Bridge::start`] to bring stored mailboxes up.
    pub fn new(parts: Parts) -> Arc<Self> {
        Arc::new_cyclic(|me| Bridge {
            settings: parts.settings,
            store: parts.store,
            matrix: parts.matrix,
            secret: parts.secret,
            resolver: parts.resolver,
            events: parts.events,
            http: reqwest::Client::new(),
            mailboxes: Mutex::new(HashMap::new()),
            revoked: Mutex::new(HashSet::new()),
            ghosts: Mutex::new(HashMap::new()),
            members: Mutex::new(HashSet::new()),
            create_room: tokio::sync::Mutex::new(()),
            self_ref: me.clone(),
        })
    }

    /// The Matrix names of the bridge.
    pub fn naming(&self) -> &Naming {
        &self.settings.naming
    }

    /// Registers the bot user and gives it a name. Safe to call again.
    pub async fn ensure_bot(&self) -> Result<()> {
        let bot = self.settings.naming.bot();
        self.matrix.ensure_user(&bot).await?;
        self.matrix.set_display_name(&bot, "Email").await?;
        Ok(())
    }

    /// Starts the mailboxes of all stored logins. The bot is registered first, retrying for
    /// a while because the homeserver may still be starting.
    pub async fn start(&self) -> Result<()> {
        let mut last = None;
        for attempt in 0..30u64 {
            match self.ensure_bot().await {
                Ok(()) => {
                    last = None;
                    break;
                }
                Err(e) => {
                    last = Some(e);
                    tokio::time::sleep(Duration::from_millis(500 + 250 * attempt.min(8))).await;
                }
            }
        }
        if let Some(e) = last {
            return Err(e);
        }
        for login in self.store.logins().await? {
            if let Err(e) = self.spawn_mailbox(&login).await {
                tracing::error!(login = %login.login_id, error = %e, "cannot start a mailbox");
            }
        }
        Ok(())
    }

    /// Stops all mailboxes.
    pub async fn shutdown(&self) {
        let all: Vec<_> = self.lock_mailboxes().drain().map(|(_, h)| h).collect();
        for h in all {
            h.stop().await;
        }
    }

    fn lock_mailboxes(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<MailboxHandle>>> {
        self.mailboxes.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn handle(&self, login: &str) -> Option<Arc<MailboxHandle>> {
        self.lock_mailboxes().get(login).cloned()
    }

    async fn spawn_mailbox(&self, login: &LoginRecord) -> Result<()> {
        let cfg = mailbox_config(&self.secret, login)?;
        let deps = Deps {
            events: self.events.clone(),
            sink: Arc::new(LoginSink {
                bridge: self.self_ref.clone(),
                login: login.login_id.clone(),
            }),
            backlog: self.settings.backlog,
        };
        let handle = Arc::new(MailboxHandle::spawn(
            AccountId::new(login.login_id.clone()),
            cfg,
            deps,
        ));
        let old = self.lock_mailboxes().insert(login.login_id.clone(), handle);
        if let Some(old) = old {
            old.stop().await;
        }
        if let Some(kind) = oauth::oauth_kind(login.auth) {
            self.spawn_token_refresh(login.login_id.clone(), kind);
        }
        Ok(())
    }

    /// Connection state of a login, `None` when it is not running.
    pub fn state(&self, login: &str) -> Option<ConnectionState> {
        if self
            .revoked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(login)
        {
            return Some(ConnectionState::BadCredentials);
        }
        self.handle(login).map(|h| h.state())
    }

    /// Logins of one Matrix user.
    pub async fn logins_of(&self, owner: &str) -> Result<Vec<LoginRecord>> {
        Ok(self
            .store
            .logins()
            .await?
            .into_iter()
            .filter(|l| l.owner == owner)
            .collect())
    }

    /// Checks the credentials against the servers, stores the login and starts watching the
    /// mailbox. An existing login of the same user is replaced; one of another user is refused.
    pub async fn connect(&self, owner: &str, new: NewLogin) -> Result<LoginRecord> {
        let login_id = new.address.trim().to_ascii_lowercase();
        if let Some(existing) = self.store.login(&login_id).await?
            && existing.owner != owner
        {
            return Err(BridgeError::Invalid(
                "this mailbox is already connected by another user".into(),
            ));
        }
        let mine = self.logins_of(owner).await?;
        if mine.len() >= self.settings.max_logins_per_user
            && !mine.iter().any(|l| l.login_id == login_id)
        {
            return Err(BridgeError::Invalid("too many mailboxes connected".into()));
        }
        let record = seal_login(&self.secret, owner, &new)?;
        verify(&mailbox_config(&self.secret, &record)?).await?;
        self.store.put_login(&record).await?;
        self.revoked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&login_id);
        self.spawn_mailbox(&record).await?;
        Ok(record)
    }

    /// Stops a mailbox and forgets its credentials. Rooms and history stay in Matrix.
    pub async fn disconnect(&self, owner: &str, login_id: &str) -> Result<bool> {
        match self.store.login(login_id).await? {
            Some(l) if l.owner == owner => {}
            _ => return Ok(false),
        }
        let handle = self.lock_mailboxes().remove(login_id);
        if let Some(h) = handle {
            h.stop().await;
        }
        self.store.delete_login(login_id).await?;
        self.revoked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(login_id);
        Ok(true)
    }

    fn spawn_token_refresh(&self, login_id: String, kind: OAuthKind) {
        let weak = self.self_ref.clone();
        tokio::spawn(async move {
            let mut wait = Duration::from_secs(1);
            loop {
                tokio::time::sleep(wait).await;
                let Some(bridge) = weak.upgrade() else { return };
                if bridge.handle(&login_id).is_none() {
                    return;
                }
                match bridge.refresh_tokens(&login_id, kind).await {
                    Ok(next) => wait = next,
                    Err(RefreshEnd::Revoked) => {
                        tracing::warn!(login = %login_id, "OAuth grant was revoked");
                        bridge
                            .revoked
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(login_id.clone());
                        let handle = bridge.lock_mailboxes().remove(&login_id);
                        if let Some(h) = handle {
                            h.stop().await;
                        }
                        return;
                    }
                    Err(RefreshEnd::Retry) => wait = Duration::from_secs(60),
                    Err(RefreshEnd::Gone) => return,
                }
            }
        });
    }

    /// Refreshes the access token when it is about to expire. Returns how long to wait.
    async fn refresh_tokens(
        &self,
        login_id: &str,
        kind: OAuthKind,
    ) -> Result<Duration, RefreshEnd> {
        let Some(login) = self.store.login(login_id).await.ok().flatten() else {
            return Err(RefreshEnd::Gone);
        };
        let Ok(Credentials::Oauth {
            refresh_token,
            expires_at_ms,
            ..
        }) = open_credentials(&self.secret, &login)
        else {
            return Err(RefreshEnd::Gone);
        };
        let now = most_types::TimestampMs::now().0;
        let margin = 5 * 60 * 1000;
        if expires_at_ms - now > margin {
            return Ok(Duration::from_millis((expires_at_ms - now - margin) as u64));
        }
        match oauth::refresh(&self.http, &self.settings.oauth, kind, &refresh_token).await {
            Ok(t) => {
                let creds = Credentials::Oauth {
                    access_token: t.access_token,
                    refresh_token: t.refresh_token.unwrap_or(refresh_token),
                    expires_at_ms: now + t.expires_in.as_millis() as i64,
                };
                let updated = seal_login(
                    &self.secret,
                    &login.owner,
                    &NewLogin {
                        address: login.address.clone(),
                        display_name: login.display_name.clone(),
                        imap: login.imap.clone(),
                        smtp: login.smtp.clone(),
                        auth: login.auth,
                        credentials: creds,
                    },
                )
                .map_err(|_| RefreshEnd::Retry)?;
                self.store
                    .put_login(&updated)
                    .await
                    .map_err(|_| RefreshEnd::Retry)?;
                // The mailbox holds the old token: restart it with the new one. The task of
                // this refresh loop keeps running, so only the mailbox is replaced here.
                let cfg = mailbox_config(&self.secret, &updated).map_err(|_| RefreshEnd::Retry)?;
                let deps = Deps {
                    events: self.events.clone(),
                    sink: Arc::new(LoginSink {
                        bridge: self.self_ref.clone(),
                        login: login_id.to_owned(),
                    }),
                    backlog: 0,
                };
                let handle = Arc::new(MailboxHandle::spawn(
                    AccountId::new(login_id.to_owned()),
                    cfg,
                    deps,
                ));
                let old = self.lock_mailboxes().insert(login_id.to_owned(), handle);
                if let Some(old) = old {
                    old.stop().await;
                }
                Ok(Duration::from_secs(
                    t.expires_in.as_secs().saturating_sub(300).max(60),
                ))
            }
            Err(oauth::OAuthError::Rejected) => Err(RefreshEnd::Revoked),
            Err(_) => Err(RefreshEnd::Retry),
        }
    }

    // ----- mail to Matrix ---------------------------------------------------------------

    async fn ensure_ghost(&self, address: &str, name: &str) -> Result<String> {
        let user = self.settings.naming.ghost(address);
        let known = self
            .ghosts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&user)
            .cloned();
        match known {
            Some(n) if n == name => return Ok(user),
            Some(_) => {}
            None => self.matrix.ensure_user(&user).await?,
        }
        self.matrix.set_display_name(&user, name).await?;
        self.ghosts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(user.clone(), name.to_owned());
        Ok(user)
    }

    async fn ensure_member(&self, room: &str, user: &str) -> Result<()> {
        let key = (room.to_owned(), user.to_owned());
        if self
            .members
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&key)
        {
            return Ok(());
        }
        self.matrix.ensure_member(room, user).await?;
        self.members
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key);
        Ok(())
    }

    /// The room of a received mail: existing, found through the threads of the mails it
    /// replies to, or new.
    async fn room_for(&self, login: &LoginRecord, d: &Delivered) -> Result<RoomRecord> {
        let conv = d.message.conversation.as_str().to_owned();
        if let Some(r) = self.store.room(&login.login_id, &conv).await? {
            return Ok(r);
        }
        let account = AccountId::new(login.login_id.clone());
        let refs: Vec<String> = d
            .mail
            .in_reply_to
            .iter()
            .chain(d.mail.references.iter().rev())
            .map(|id| connector_email::mailbox::reply_target(&account, id).to_string())
            .collect();
        if let Some(room_id) = self.store.room_of_messages(&login.login_id, &refs).await?
            && let Some(known) = self.store.room_by_id(&room_id).await?
        {
            let alias = RoomRecord {
                conv_key: conv,
                ..known
            };
            self.store.put_room(&alias).await?;
            return Ok(alias);
        }
        let _guard = self.create_room.lock().await;
        if let Some(r) = self.store.room(&login.login_id, &conv).await? {
            return Ok(r);
        }
        let subject = clean_subject(&d.mail.subject);
        let participants: Vec<String> = d
            .mail
            .from
            .iter()
            .chain(&d.mail.to)
            .map(|a| a.address.clone())
            .collect();
        let state_key = format!("io.most.email:{}:{conv}", login.login_id);
        let bridge_content = json!({
            "bridgebot": self.settings.naming.bot(),
            "creator": self.settings.naming.bot(),
            "protocol": { "id": "email", "displayname": "Email" },
            "network": { "id": "email", "displayname": "Email" },
            "channel": { "id": conv, "displayname": subject },
        });
        let state = vec![
            json!({"type": "m.bridge", "state_key": state_key, "content": bridge_content}),
            json!({"type": "uk.half-shot.bridge", "state_key": state_key, "content": bridge_content}),
        ];
        let room = self
            .matrix
            .create_room(
                &subject,
                Some(&participants.join(", ")),
                &[&login.owner],
                state,
            )
            .await?;
        let record = RoomRecord {
            login_id: login.login_id.clone(),
            conv_key: conv,
            room_id: room.to_string(),
            subject,
        };
        self.store.put_room(&record).await?;
        Ok(record)
    }

    /// Puts a received mail into Matrix.
    pub async fn on_mail(&self, login_id: &str, d: Delivered) -> Result<()> {
        let Some(login) = self.store.login(login_id).await? else {
            return Ok(());
        };
        let message_id = d.message.id.as_str().to_owned();
        if self.store.message(login_id, &message_id).await?.is_some() {
            return Ok(());
        }
        let mail = &d.mail;
        let room = self.room_for(&login, &d).await?;

        let (from_addr, from_name) = match &mail.from {
            Some(f) => (
                f.address.clone(),
                f.name.clone().unwrap_or_else(|| f.address.clone()),
            ),
            None => ("unknown@invalid".to_owned(), "Unknown sender".to_owned()),
        };
        let ghost = self.ensure_ghost(&from_addr, &from_name).await?;
        self.ensure_member(&room.room_id, &ghost).await?;

        let html_mxc = match &mail.html {
            Some(html) if html.len() <= MAX_HTML => Some(
                self.matrix
                    .upload(&ghost, html.as_bytes(), "text/html", "message.html")
                    .await?
                    .to_string(),
            ),
            _ => None,
        };
        let mut extra = json!({
            "message_id": mail.message_id,
            "subject": mail.subject,
            "date_ms": mail.date_ms,
            "from": mail.from.as_ref().map(addr_json),
            "to": mail.to.iter().map(addr_json).collect::<Vec<_>>(),
            "cc": mail.cc.iter().map(addr_json).collect::<Vec<_>>(),
        });
        if let Some(mxc) = &html_mxc {
            extra["html_mxc"] = json!(mxc);
        }

        let body = if mail.text.trim().is_empty() {
            if mail.attachments.is_empty() {
                "(empty message)".to_owned()
            } else {
                String::new()
            }
        } else {
            truncate(&mail.text, MAX_BODY)
        };
        let event_id = if body.is_empty() {
            None
        } else {
            Some(
                self.matrix
                    .send_text(
                        &room.room_id,
                        &ghost,
                        &txn("m", &[login_id, &message_id]),
                        &body,
                        Some(("dev.most.email", extra)),
                    )
                    .await?,
            )
        };

        let mut first_event = event_id.map(|e| e.to_string());
        for (i, att) in mail.attachments.iter().enumerate() {
            let note = if att.data.len() > MAX_FILE {
                Some(format!("[{}: file is too large to bridge]", att.name))
            } else {
                None
            };
            let n = i.to_string();
            let id = if let Some(note) = note {
                self.matrix
                    .send_text(
                        &room.room_id,
                        &ghost,
                        &txn("a", &[login_id, &message_id, &n]),
                        &note,
                        None,
                    )
                    .await?
            } else {
                let mxc = self
                    .matrix
                    .upload(&ghost, &att.data, &att.mime, &att.name)
                    .await?;
                let content = json!({
                    "msgtype": msgtype_of(&att.mime),
                    "body": att.name,
                    "filename": att.name,
                    "url": mxc.to_string(),
                    "info": { "mimetype": att.mime, "size": att.data.len() },
                });
                self.matrix
                    .send_event(
                        &room.room_id,
                        &ghost,
                        "m.room.message",
                        &txn("a", &[login_id, &message_id, &n]),
                        &content,
                    )
                    .await?
            };
            first_event.get_or_insert_with(|| id.to_string());
        }

        let record = MessageRecord {
            login_id: login_id.to_owned(),
            message_id,
            room_id: room.room_id,
            event_id: first_event.unwrap_or_default(),
            meta: meta_of(mail, !d.message.sender.is_self),
        };
        self.store.put_message(&record).await?;
        Ok(())
    }

    // ----- Matrix to mail ---------------------------------------------------------------

    /// Handles an `m.room.message` event from a room of the bridge.
    pub async fn on_room_message(&self, event: &Value) -> Result<()> {
        let (Some(room_id), Some(sender), Some(event_id)) = (
            event["room_id"].as_str(),
            event["sender"].as_str(),
            event["event_id"].as_str(),
        ) else {
            return Ok(());
        };
        if self.settings.naming.is_ours(sender) {
            return Ok(());
        }
        let Some(room) = self.store.room_by_id(room_id).await? else {
            return Ok(());
        };
        let Some(login) = self.store.login(&room.login_id).await? else {
            return Ok(());
        };
        if login.owner != sender {
            return Ok(());
        }
        let content = &event["content"];
        // Edits and anything that is not a message are not sent as mail.
        if content["m.relates_to"]["rel_type"] == "m.replace" {
            return Ok(());
        }
        let msgtype = content["msgtype"].as_str().unwrap_or_default();
        if !matches!(
            msgtype,
            "m.text" | "m.notice" | "m.emote" | "m.image" | "m.file" | "m.video" | "m.audio"
        ) {
            return Ok(());
        }
        if !self.store.claim_event(event_id).await? {
            return Ok(());
        }
        match self
            .send_from_matrix(&login, &room, event_id, content)
            .await
        {
            Ok(()) => Ok(()),
            Err(e) => {
                tracing::warn!(login = %login.login_id, error = %e, "could not send a reply");
                let text = format!("Could not send the email: {}", user_error(&e));
                let _ = self
                    .matrix
                    .notice(room_id, &txn("e", &[event_id]), &text)
                    .await;
                Ok(())
            }
        }
    }

    async fn send_from_matrix(
        &self,
        login: &LoginRecord,
        room: &RoomRecord,
        event_id: &str,
        content: &Value,
    ) -> Result<()> {
        let handle = self
            .handle(&login.login_id)
            .ok_or_else(|| BridgeError::Invalid("the mailbox is not connected".into()))?;

        let replied = match content["m.relates_to"]["m.in_reply_to"]["event_id"].as_str() {
            Some(target) => self.store.message_by_event(&room.room_id, target).await?,
            None => None,
        };
        let orig = match replied {
            Some(m) => Some(m),
            None => self.store.last_incoming(&room.room_id).await?,
        }
        .ok_or_else(|| BridgeError::Invalid("there is no mail in this room to reply to".into()))?;
        let meta = &orig.meta;

        let me = login.address.to_ascii_lowercase();
        let to = match &meta.from {
            Some(f) if f.address.to_ascii_lowercase() != me => vec![f.clone()],
            _ => meta.to.clone(),
        };
        if to.is_empty() {
            return Err(BridgeError::Invalid("the mail has no recipient".into()));
        }

        let mut out = OutMail {
            to,
            subject: reply_subject(&meta.subject),
            ..OutMail::default()
        };
        if !meta.message_id.starts_with("noid-") {
            out.in_reply_to = Some(meta.message_id.clone());
            out.references = meta.references.clone();
            if !out.references.contains(&meta.message_id) {
                out.references.push(meta.message_id.clone());
            }
        }

        let body = content["body"].as_str().unwrap_or_default();
        let msgtype = content["msgtype"].as_str().unwrap_or_default();
        if matches!(msgtype, "m.image" | "m.file" | "m.video" | "m.audio") {
            let mxc = content["url"].as_str().ok_or_else(|| {
                BridgeError::Invalid("the file is encrypted or has no address".into())
            })?;
            if content["info"]["size"].as_u64().unwrap_or(0) as usize > MAX_FILE {
                return Err(BridgeError::Invalid("the file is larger than 25 MB".into()));
            }
            let data = self.matrix.download(mxc).await?;
            if data.len() > MAX_FILE {
                return Err(BridgeError::Invalid("the file is larger than 25 MB".into()));
            }
            let name = content["filename"].as_str().unwrap_or(body).to_owned();
            let name = if name.trim().is_empty() {
                "file".to_owned()
            } else {
                name
            };
            out.files.push(OutFile {
                name: name.clone(),
                mime: content["info"]["mimetype"]
                    .as_str()
                    .unwrap_or("application/octet-stream")
                    .to_owned(),
                data,
            });
            // A caption is a body that differs from the file name.
            if body != name {
                out.text = body.to_owned();
            }
        } else {
            out.text =
                strip_reply_fallback(body, content["m.relates_to"]["m.in_reply_to"].is_object());
        }

        let sent = handle.send_mail(out.clone()).await?;
        let own = sent
            .id
            .as_str()
            .strip_prefix(&format!("email:{}:", login.login_id))
            .unwrap_or(sent.id.as_str())
            .to_owned();
        let mut references = out.references.clone();
        if let Some(id) = &out.in_reply_to
            && !references.contains(id)
        {
            references.push(id.clone());
        }
        self.store
            .put_message(&MessageRecord {
                login_id: login.login_id.clone(),
                message_id: sent.id.as_str().to_owned(),
                room_id: room.room_id.clone(),
                event_id: event_id.to_owned(),
                meta: MailMeta {
                    message_id: own,
                    references,
                    subject: out.subject,
                    from: Some(EmailAddress {
                        address: login.address.clone(),
                        name: login.display_name.clone(),
                    }),
                    to: out.to,
                    cc: out.cc,
                    incoming: false,
                    date_ms: most_types::TimestampMs::now().0,
                },
            })
            .await?;
        Ok(())
    }

    /// The bot was invited into a room: join and explain where mailboxes are connected.
    pub async fn on_bot_invited(&self, room_id: &str) {
        let bot = self.settings.naming.bot();
        if self.matrix.join(room_id, &bot).await.is_ok() {
            let _ = self
                .matrix
                .notice(
                    room_id,
                    &txn("h", &[room_id]),
                    "This is the email bridge. Connect a mailbox in the app: Settings, Accounts, Email. \
                     Every email thread then appears as a room here.",
                )
                .await;
        }
    }
}

enum RefreshEnd {
    Revoked,
    Retry,
    Gone,
}

fn meta_of(mail: &ParsedEmail, incoming: bool) -> MailMeta {
    MailMeta {
        message_id: ThreadIndex::own_id(mail),
        references: mail.references.clone(),
        subject: mail.subject.clone(),
        from: mail.from.clone(),
        to: mail.to.clone(),
        cc: mail.cc.clone(),
        incoming,
        date_ms: mail
            .date_ms
            .unwrap_or_else(|| most_types::TimestampMs::now().0),
    }
}

/// Removes the quoted fallback some clients put in front of a reply (`> ...` lines and a
/// blank line).
pub fn strip_reply_fallback(body: &str, is_reply: bool) -> String {
    if !is_reply || !body.starts_with("> ") {
        return body.to_owned();
    }
    let mut lines = body.lines().peekable();
    while lines.peek().is_some_and(|l| l.starts_with('>')) {
        lines.next();
    }
    if lines.peek().is_some_and(|l| l.trim().is_empty()) {
        lines.next();
    }
    lines.collect::<Vec<_>>().join("\n")
}

/// A message for the user that does not expose internals.
fn user_error(e: &BridgeError) -> String {
    match e {
        BridgeError::Mail(connector_email::error::MailError::BadCredentials) => {
            "the mail server rejected the password, connect the mailbox again".into()
        }
        BridgeError::Mail(connector_email::error::MailError::Network(_)) => {
            "the mail server is not reachable, try again later".into()
        }
        BridgeError::Invalid(m) => m.clone(),
        _ => "an internal error occurred".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subjects() {
        assert_eq!(clean_subject("Re: Re: Fwd: Plan"), "Plan");
        assert_eq!(clean_subject("  "), "(no subject)");
        assert_eq!(reply_subject("Plan"), "Re: Plan");
        assert_eq!(reply_subject("Re: Plan"), "Re: Plan");
    }

    #[test]
    fn truncation_keeps_characters_whole() {
        let s = "я".repeat(100);
        let t = truncate(&s, 11);
        assert!(t.starts_with(&"я".repeat(5)));
        assert!(t.contains("the rest"));
        assert_eq!(truncate("short", 100), "short");
    }

    #[test]
    fn reply_fallback_is_removed() {
        assert_eq!(
            strip_reply_fallback("> <@a:x> hi\n\nanswer", true),
            "answer"
        );
        assert_eq!(
            strip_reply_fallback("> quoted by hand", false),
            "> quoted by hand"
        );
        assert_eq!(strip_reply_fallback("plain", true), "plain");
    }

    #[test]
    fn media_types() {
        assert_eq!(msgtype_of("image/png"), "m.image");
        assert_eq!(msgtype_of("application/pdf"), "m.file");
    }
}
