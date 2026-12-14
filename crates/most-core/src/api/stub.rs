//! [`StubCore`]: a fake core with in-memory data.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use most_connector::{
    Capabilities, Connector, FlowId, LoginId, LoginInput, LoginSession, LoginStep, MockConnector,
};
use most_types::{
    AccountId, Attachment, ConnectedAccount, ConnectionState, Contact, ContactId, Conversation,
    ConversationFilter, ConversationId, ConversationKind, DeliveryStatus, ExportFormat,
    ExportResult, Folder, FolderId, FolderRule, Identity, MediaId, MergeSuggestion, Message,
    MessageBody, MessageId, OutgoingBody, OutgoingMessage, Participant, SearchHit, SearchQuery,
    ServiceKind, TimelinePage, TimestampMs, UserId, VideoKind,
};
use tokio::sync::broadcast;

use super::{
    ARCHIVED_FOLDER, ConversationAction, CoreApi, CoreError, CoreErrorCode, CoreEvent, CoreResult,
    EventReceiver, MediaFile, MediaVariant, SNOOZED_FOLDER, ServerLogin, ServiceOffer, SessionInfo,
};

const MINUTE: i64 = 60_000;

#[derive(Debug, Default)]
struct State {
    session: Option<SessionInfo>,
    accounts: Vec<ConnectedAccount>,
    conversations: Vec<Conversation>,
    messages: HashMap<ConversationId, Vec<Message>>,
    contacts: Vec<Contact>,
    folders: Vec<Folder>,
    login_services: HashMap<LoginId, ServiceKind>,
    next_id: u64,
}

/// Core that answers with fictional data and keeps changes in memory.
///
/// It is meant for the shell and the interface until the real core exists, and for their
/// tests. Sending a message really appends it, reading really clears the unread counters, and
/// connecting an account goes through [`MockConnector`] login flows, so every screen can be
/// exercised. Nothing touches the network or the disk; `export_chat` only counts messages.
pub struct StubCore {
    state: Mutex<State>,
    connectors: HashMap<ServiceKind, Arc<dyn Connector>>,
    events: broadcast::Sender<CoreEvent>,
}

impl std::fmt::Debug for StubCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StubCore").finish_non_exhaustive()
    }
}

impl Default for StubCore {
    fn default() -> Self {
        Self::new()
    }
}

fn person(name: &str, external: &str, is_self: bool, contact: Option<&str>) -> Participant {
    Participant {
        contact: contact.map(ContactId::new),
        display_name: name.into(),
        external_id: external.into(),
        is_self,
    }
}

impl StubCore {
    /// Creates a stub filled with demo accounts, conversations and messages.
    pub fn new() -> Self {
        let now = TimestampMs::now().0;
        let tg = AccountId::new("acc-telegram");
        let mail = AccountId::new("acc-email");
        let accounts = vec![
            ConnectedAccount {
                id: tg.clone(),
                service: ServiceKind::Telegram,
                label: "+1 555 0100".into(),
                state: ConnectionState::Connected,
                connected_at: TimestampMs(now - 3_600_000),
            },
            ConnectedAccount {
                id: mail.clone(),
                service: ServiceKind::Email,
                label: "me@example.org".into(),
                state: ConnectionState::Connected,
                connected_at: TimestampMs(now - 7_200_000),
            },
        ];

        let specs = [
            (
                "conv-anna",
                "Anna",
                ServiceKind::Telegram,
                &tg,
                ConversationKind::Direct,
                "c-anna",
                "Are we still on for Friday?",
                2u32,
                true,
            ),
            (
                "conv-team",
                "Project team",
                ServiceKind::Telegram,
                &tg,
                ConversationKind::Group,
                "c-boris",
                "Boris: build is green",
                0,
                false,
            ),
            (
                "conv-invoice",
                "Invoice 2026-12",
                ServiceKind::Email,
                &mail,
                ConversationKind::EmailThread,
                "c-shop",
                "Your invoice is ready",
                1,
                false,
            ),
            (
                "conv-stranger",
                "Unknown sender",
                ServiceKind::Telegram,
                &tg,
                ConversationKind::Direct,
                "c-stranger",
                "Hello, do you sell licenses?",
                1,
                false,
            ),
        ];

        let mut conversations = Vec::new();
        let mut messages = HashMap::new();
        for (i, (id, title, service, account, kind, who, text, unread, pinned)) in
            specs.iter().enumerate()
        {
            let cid = ConversationId::new(*id);
            let ts = now - (i as i64 + 1) * 10 * MINUTE;
            let incoming = Message {
                id: MessageId::new(format!("{id}-m2")),
                conversation: cid.clone(),
                sender: person(title, who, false, Some(who)),
                timestamp: TimestampMs(ts),
                body: if *kind == ConversationKind::EmailThread {
                    MessageBody::Email {
                        subject: (*title).into(),
                        text: (*text).into(),
                        html: None,
                        to: vec![],
                        cc: vec![],
                        attachments: vec![],
                    }
                } else {
                    MessageBody::Text {
                        text: (*text).into(),
                    }
                },
                reply_to: None,
                reactions: vec![],
                edited: false,
                status: DeliveryStatus::Delivered,
            };
            let earlier = Message {
                id: MessageId::new(format!("{id}-m1")),
                conversation: cid.clone(),
                sender: person("Me", "me", true, None),
                timestamp: TimestampMs(ts - 5 * MINUTE),
                body: MessageBody::Text { text: "Hi!".into() },
                reply_to: None,
                reactions: vec![],
                edited: false,
                status: DeliveryStatus::Read,
            };
            messages.insert(cid.clone(), vec![earlier, incoming]);
            conversations.push(Conversation {
                id: cid,
                title: (*title).into(),
                avatar: None,
                service: *service,
                account: (*account).clone(),
                kind: *kind,
                last_message_preview: Some((*text).into()),
                last_activity: TimestampMs(ts),
                unread_count: *unread,
                pinned: *pinned,
                is_request: *id == "conv-stranger",
                folders: vec![FolderId::new(if *id == "conv-stranger" {
                    "requests"
                } else {
                    "inbox"
                })],
            });
        }

        let (media_conv, media_messages) = sample_media_chat(&tg, now);
        conversations.push(media_conv);
        messages.insert(media_messages[0].conversation.clone(), media_messages);

        let contact = |id: &str, name: &str, service, account: &AccountId, handle: &str| Contact {
            id: ContactId::new(id),
            display_name: name.into(),
            avatar: None,
            identities: vec![Identity {
                service,
                account: account.clone(),
                external_id: handle.into(),
                handle: Some(handle.into()),
            }],
        };
        let contacts = vec![
            contact("c-anna", "Anna", ServiceKind::Telegram, &tg, "@anna"),
            contact(
                "c-anna-mail",
                "Anna K.",
                ServiceKind::Email,
                &mail,
                "anna@example.org",
            ),
            contact("c-boris", "Boris", ServiceKind::Telegram, &tg, "@boris"),
        ];

        let folders = vec![
            Folder {
                id: FolderId::new("inbox"),
                name: "Inbox".into(),
                rule: None,
                unread_count: 3,
            },
            Folder {
                id: FolderId::new("requests"),
                name: "Requests".into(),
                rule: None,
                unread_count: 1,
            },
        ];

        let mut connectors: HashMap<ServiceKind, Arc<dyn Connector>> = HashMap::new();
        for service in [
            ServiceKind::Email,
            ServiceKind::Telegram,
            ServiceKind::WhatsApp,
            ServiceKind::Discord,
            ServiceKind::Slack,
        ] {
            connectors.insert(
                service,
                Arc::new(MockConnector::with_capabilities(
                    service,
                    Capabilities {
                        replies: true,
                        reactions: true,
                        read_receipts: true,
                        ..Capabilities::default()
                    },
                )),
            );
        }

        let (events, _) = broadcast::channel(64);
        Self {
            state: Mutex::new(State {
                accounts,
                conversations,
                messages,
                contacts,
                folders,
                ..State::default()
            }),
            connectors,
            events,
        }
    }

    fn lock(&self) -> CoreResult<MutexGuard<'_, State>> {
        self.state
            .lock()
            .map_err(|_| CoreError::new(CoreErrorCode::Internal, "stub state poisoned"))
    }

    fn emit(&self, event: CoreEvent) {
        // No subscribers is fine.
        let _ = self.events.send(event);
    }

    fn unread_total(state: &State) -> u32 {
        state.conversations.iter().map(|c| c.unread_count).sum()
    }

    fn connector(&self, service: ServiceKind) -> CoreResult<Arc<dyn Connector>> {
        self.connectors.get(&service).cloned().ok_or_else(|| {
            CoreError::new(
                CoreErrorCode::Unsupported,
                format!("{service:?} is not supported by the stub"),
            )
        })
    }
}

#[async_trait]
impl CoreApi for StubCore {
    async fn login_server(&self, login: ServerLogin) -> CoreResult<SessionInfo> {
        if login.email.is_empty() || login.password.is_empty() {
            return Err(CoreError::new(
                CoreErrorCode::InvalidInput,
                "email and password are required",
            ));
        }
        let session = SessionInfo {
            user: UserId::new("user-stub"),
            display_name: login.email,
            server_url: login.server_url,
        };
        self.lock()?.session = Some(session.clone());
        Ok(session)
    }

    async fn list_conversations(
        &self,
        filter: ConversationFilter,
    ) -> CoreResult<Vec<Conversation>> {
        let state = self.lock()?;
        let mut list: Vec<Conversation> = state
            .conversations
            .iter()
            .filter(|c| filter.folder.as_ref().is_none_or(|f| c.folders.contains(f)))
            .filter(|c| filter.service.is_none_or(|s| c.service == s))
            .filter(|c| filter.account.as_ref().is_none_or(|a| &c.account == a))
            .filter(|c| !filter.unread_only || c.unread_count > 0)
            .filter(|c| filter.requests.is_none_or(|r| c.is_request == r))
            .cloned()
            .collect();
        list.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then(b.last_activity.cmp(&a.last_activity))
        });
        let offset = filter.offset.unwrap_or(0) as usize;
        let limit = filter.limit.map_or(usize::MAX, |l| l as usize);
        Ok(list.into_iter().skip(offset).take(limit).collect())
    }

    async fn get_timeline(
        &self,
        conversation: ConversationId,
        before: Option<MessageId>,
        limit: u32,
    ) -> CoreResult<TimelinePage> {
        let state = self.lock()?;
        let all = state
            .messages
            .get(&conversation)
            .ok_or_else(|| CoreError::not_found(format!("conversation {conversation}")))?;
        let end = match before {
            None => all.len(),
            Some(id) => all
                .iter()
                .position(|m| m.id == id)
                .ok_or_else(|| CoreError::not_found(format!("message {id}")))?,
        };
        let start = end.saturating_sub(limit as usize);
        Ok(TimelinePage {
            messages: all[start..end].to_vec(),
            has_more: start > 0,
        })
    }

    async fn send_message(
        &self,
        conversation: ConversationId,
        message: OutgoingMessage,
    ) -> CoreResult<Message> {
        let (sent, updated) = {
            let mut state = self.lock()?;
            state.next_id += 1;
            let seq = state.next_id;
            let conv = state
                .conversations
                .iter()
                .position(|c| c.id == conversation)
                .ok_or_else(|| CoreError::not_found(format!("conversation {conversation}")))?;
            let body = match message.body {
                OutgoingBody::Text { text } => MessageBody::Text { text },
                OutgoingBody::Email {
                    subject,
                    text,
                    html,
                    to,
                    cc,
                } => MessageBody::Email {
                    subject,
                    text,
                    html,
                    to,
                    cc,
                    attachments: vec![],
                },
            };
            let sent = Message {
                id: MessageId::new(format!("stub-out-{seq}")),
                conversation: conversation.clone(),
                sender: person("Me", "me", true, None),
                timestamp: TimestampMs::now(),
                body,
                reply_to: message.reply_to,
                reactions: vec![],
                edited: false,
                status: DeliveryStatus::Sent,
            };
            let c = &mut state.conversations[conv];
            c.last_message_preview = Some(sent.body.preview());
            c.last_activity = sent.timestamp;
            let updated = c.clone();
            state
                .messages
                .entry(conversation)
                .or_default()
                .push(sent.clone());
            (sent, updated)
        };
        self.emit(CoreEvent::MessageReceived {
            message: sent.clone(),
        });
        self.emit(CoreEvent::ConversationUpdated {
            conversation: updated,
        });
        Ok(sent)
    }

    async fn react(
        &self,
        conversation: ConversationId,
        message: MessageId,
        emoji: String,
        present: bool,
    ) -> CoreResult<()> {
        let mut state = self.lock()?;
        let msg = state
            .messages
            .get_mut(&conversation)
            .and_then(|list| list.iter_mut().find(|m| m.id == message))
            .ok_or_else(|| CoreError::not_found(format!("message {message}")))?;
        match msg.reactions.iter().position(|r| r.emoji == emoji) {
            Some(i) => {
                let r = &mut msg.reactions[i];
                if present && !r.by_me {
                    r.count += 1;
                    r.by_me = true;
                } else if !present && r.by_me {
                    r.count -= 1;
                    r.by_me = false;
                }
                if msg.reactions[i].count == 0 {
                    msg.reactions.remove(i);
                }
            }
            None if present => {
                msg.reactions.push(most_types::Reaction {
                    emoji,
                    count: 1,
                    by_me: true,
                });
            }
            None => {}
        }
        Ok(())
    }

    async fn current_session(&self) -> CoreResult<Option<SessionInfo>> {
        // The stub is always signed in, so the interface opens straight into the demo data.
        Ok(Some(self.lock()?.session.clone().unwrap_or(SessionInfo {
            user: UserId::new("@demo:stub.invalid"),
            display_name: "Demo".into(),
            server_url: "https://stub.invalid".into(),
        })))
    }

    async fn logout_server(&self) -> CoreResult<()> {
        self.lock()?.session = None;
        Ok(())
    }

    async fn list_services(&self) -> CoreResult<Vec<ServiceOffer>> {
        Ok(ServiceKind::ALL
            .into_iter()
            .filter_map(|service| self.connectors.get(&service))
            .map(|c| ServiceOffer {
                service: c.service(),
                allowed: true,
                capabilities: c.capabilities(),
                login_flows: c.login_flows(),
            })
            .collect())
    }

    async fn update_conversation(
        &self,
        conversation: ConversationId,
        action: ConversationAction,
    ) -> CoreResult<Option<Conversation>> {
        let updated = {
            let mut state = self.lock()?;
            let index = state
                .conversations
                .iter()
                .position(|c| c.id == conversation)
                .ok_or_else(|| CoreError::not_found(format!("conversation {conversation}")))?;
            if action == ConversationAction::Decline {
                state.conversations.remove(index);
                None
            } else {
                let c = &mut state.conversations[index];
                let mut set_folder = |id: &str, on: bool| {
                    c.folders.retain(|f| f.as_str() != id);
                    if on {
                        c.folders.push(most_types::FolderId::new(id));
                    }
                };
                match action {
                    ConversationAction::Pin { pinned } => c.pinned = pinned,
                    ConversationAction::Archive { archived } => {
                        set_folder(ARCHIVED_FOLDER, archived);
                    }
                    ConversationAction::Snooze { until } => {
                        set_folder(SNOOZED_FOLDER, until.is_some());
                    }
                    ConversationAction::Accept => c.is_request = false,
                    ConversationAction::Decline => {}
                }
                Some(c.clone())
            }
        };
        if let Some(conversation) = &updated {
            self.emit(CoreEvent::ConversationUpdated {
                conversation: conversation.clone(),
            });
        }
        Ok(updated)
    }

    async fn mark_read(&self, conversation: ConversationId, up_to: MessageId) -> CoreResult<()> {
        let (updated, total) = {
            let mut state = self.lock()?;
            let known = state
                .messages
                .get(&conversation)
                .is_some_and(|list| list.iter().any(|m| m.id == up_to));
            if !known {
                return Err(CoreError::not_found(format!("message {up_to}")));
            }
            let c = state
                .conversations
                .iter_mut()
                .find(|c| c.id == conversation)
                .ok_or_else(|| CoreError::not_found(format!("conversation {conversation}")))?;
            c.unread_count = 0;
            let updated = c.clone();
            (updated, Self::unread_total(&state))
        };
        self.emit(CoreEvent::ConversationUpdated {
            conversation: updated,
        });
        self.emit(CoreEvent::UnreadTotalChanged { total });
        Ok(())
    }

    async fn search(&self, query: SearchQuery) -> CoreResult<Vec<SearchHit>> {
        let state = self.lock()?;
        let needle = query.text.to_lowercase();
        let mut hits = Vec::new();
        for conv in &state.conversations {
            if query.service.is_some_and(|s| s != conv.service)
                || query.account.as_ref().is_some_and(|a| a != &conv.account)
                || query.conversation.as_ref().is_some_and(|c| c != &conv.id)
            {
                continue;
            }
            for m in state.messages.get(&conv.id).into_iter().flatten() {
                let text = m.body.preview();
                if !needle.is_empty() && !text.to_lowercase().contains(&needle) {
                    continue;
                }
                if query.after.is_some_and(|t| m.timestamp < t)
                    || query.before.is_some_and(|t| m.timestamp >= t)
                {
                    continue;
                }
                if query
                    .from
                    .as_ref()
                    .is_some_and(|f| m.sender.contact.as_ref() != Some(f))
                {
                    continue;
                }
                if query.has_attachments == Some(true) {
                    continue; // The stub has no attachments.
                }
                hits.push(SearchHit {
                    conversation: conv.id.clone(),
                    message: m.id.clone(),
                    service: conv.service,
                    snippet: text,
                    timestamp: m.timestamp,
                    score: 1.0,
                });
            }
        }
        hits.sort_by_key(|h| std::cmp::Reverse(h.timestamp));
        let offset = query.offset.unwrap_or(0) as usize;
        let limit = query.limit.map_or(usize::MAX, |l| l as usize);
        Ok(hits.into_iter().skip(offset).take(limit).collect())
    }

    async fn list_accounts(&self) -> CoreResult<Vec<ConnectedAccount>> {
        Ok(self.lock()?.accounts.clone())
    }

    async fn start_connect(&self, service: ServiceKind, flow: FlowId) -> CoreResult<LoginSession> {
        let connector = self.connector(service)?;
        let session = connector.start_login(&flow).await?;
        self.lock()?
            .login_services
            .insert(session.login.clone(), service);
        Ok(session)
    }

    async fn submit_login_step(&self, login: LoginId, input: LoginInput) -> CoreResult<LoginStep> {
        let service = self
            .lock()?
            .login_services
            .get(&login)
            .copied()
            .ok_or_else(|| CoreError::not_found(format!("login {}", login.0)))?;
        let step = self.connector(service)?.submit_step(&login, input).await?;
        if let LoginStep::Complete { account } = &step {
            {
                let mut state = self.lock()?;
                state.login_services.remove(&login);
                state.accounts.push(account.clone());
            }
            self.emit(CoreEvent::AccountStateChanged {
                account: account.id.clone(),
                state: account.state,
            });
        }
        Ok(step)
    }

    async fn disconnect_account(&self, account: AccountId) -> CoreResult<()> {
        let mut state = self.lock()?;
        let before = state.accounts.len();
        state.accounts.retain(|a| a.id != account);
        if state.accounts.len() == before {
            return Err(CoreError::not_found(format!("account {account}")));
        }
        drop(state);
        self.emit(CoreEvent::AccountStateChanged {
            account,
            state: ConnectionState::TransientDisconnect,
        });
        Ok(())
    }

    async fn list_contacts(&self) -> CoreResult<Vec<Contact>> {
        Ok(self.lock()?.contacts.clone())
    }

    async fn suggest_merges(&self) -> CoreResult<Vec<MergeSuggestion>> {
        let state = self.lock()?;
        let has = |id: &str| state.contacts.iter().any(|c| c.id.as_str() == id);
        if has("c-anna") && has("c-anna-mail") {
            return Ok(vec![MergeSuggestion {
                first: ContactId::new("c-anna"),
                second: ContactId::new("c-anna-mail"),
                reason: "Similar names".into(),
                confidence: 0.8,
            }]);
        }
        Ok(vec![])
    }

    async fn merge_contacts(&self, first: ContactId, second: ContactId) -> CoreResult<Contact> {
        let mut state = self.lock()?;
        let find = |state: &State, id: &ContactId| state.contacts.iter().position(|c| &c.id == id);
        let (Some(a), Some(b)) = (find(&state, &first), find(&state, &second)) else {
            return Err(CoreError::not_found("contact"));
        };
        if a == b {
            return Err(CoreError::new(
                CoreErrorCode::InvalidInput,
                "cannot merge a contact with itself",
            ));
        }
        let removed = state.contacts.remove(b);
        let a = if b < a { a - 1 } else { a };
        state.contacts[a].identities.extend(removed.identities);
        Ok(state.contacts[a].clone())
    }

    async fn list_folders(&self) -> CoreResult<Vec<Folder>> {
        Ok(self.lock()?.folders.clone())
    }

    async fn save_folder_rule(&self, mut rule: FolderRule) -> CoreResult<Folder> {
        let mut state = self.lock()?;
        state.next_id += 1;
        let id = rule
            .id
            .clone()
            .unwrap_or_else(|| FolderId::new(format!("folder-{}", state.next_id)));
        rule.id = Some(id.clone());
        let folder = Folder {
            id: id.clone(),
            name: rule.name.clone(),
            rule: Some(rule),
            unread_count: 0,
        };
        match state.folders.iter_mut().find(|f| f.id == id) {
            Some(existing) => *existing = folder.clone(),
            None => state.folders.push(folder.clone()),
        }
        Ok(folder)
    }

    async fn get_media(
        &self,
        media: MediaId,
        variant: MediaVariant,
        _mime: String,
    ) -> CoreResult<MediaFile> {
        sample_media_file(&media, variant)
    }

    async fn export_chat(
        &self,
        conversation: ConversationId,
        _format: ExportFormat,
        path: String,
    ) -> CoreResult<ExportResult> {
        let state = self.lock()?;
        let count = state
            .messages
            .get(&conversation)
            .ok_or_else(|| CoreError::not_found(format!("conversation {conversation}")))?
            .len();
        Ok(ExportResult {
            path,
            message_count: count as u32,
        })
    }

    fn subscribe(&self) -> EventReceiver {
        self.events.subscribe()
    }
}

// ---- Sample media ----

fn sample_attachment(
    id: &str,
    name: &str,
    mime: &str,
    size_bytes: u64,
    size: Option<(u32, u32)>,
    duration_ms: Option<u32>,
) -> Attachment {
    Attachment {
        id: MediaId::new(id),
        name: name.into(),
        mime: mime.into(),
        size_bytes,
        width: size.map(|s| s.0),
        height: size.map(|s| s.1),
        duration_ms,
    }
}

/// A chat with one message of every media kind, so the interface can be built without a server.
fn sample_media_chat(account: &AccountId, now: i64) -> (Conversation, Vec<Message>) {
    let cid = ConversationId::new("conv-media");
    let anna = person("Media", "c-media", false, None);
    let bodies = [
        MessageBody::Image {
            attachment: sample_attachment(
                "stub:image:1",
                "lake.svg",
                "image/svg+xml",
                2048,
                Some((1200, 800)),
                None,
            ),
            caption: Some("Lake".into()),
        },
        MessageBody::Image {
            attachment: sample_attachment(
                "stub:image:2",
                "hills.svg",
                "image/svg+xml",
                2048,
                Some((800, 1000)),
                None,
            ),
            caption: None,
        },
        MessageBody::Video {
            attachment: sample_attachment(
                "stub:video:1",
                "clip.mp4",
                "video/mp4",
                5_000_000,
                Some((1280, 720)),
                Some(42_000),
            ),
            caption: Some("Clip".into()),
            kind: VideoKind::Video,
            thumbnail: Some(MediaId::new("stub:image:3")),
        },
        MessageBody::Video {
            attachment: sample_attachment(
                "stub:video:2",
                "round.mp4",
                "video/mp4",
                900_000,
                Some((384, 384)),
                Some(14_000),
            ),
            caption: None,
            kind: VideoKind::Round,
            thumbnail: Some(MediaId::new("stub:image:4")),
        },
        MessageBody::Video {
            attachment: sample_attachment(
                "stub:video:3",
                "wave.mp4",
                "video/mp4",
                300_000,
                Some((480, 270)),
                Some(3_000),
            ),
            caption: None,
            kind: VideoKind::Gif,
            thumbnail: Some(MediaId::new("stub:image:5")),
        },
        MessageBody::Audio {
            attachment: sample_attachment(
                "stub:audio:1",
                "Arpeggio.wav",
                "audio/wav",
                352_000,
                None,
                Some(SAMPLE_AUDIO_MS),
            ),
            caption: None,
        },
        MessageBody::Voice {
            attachment: sample_attachment(
                "stub:audio:2",
                "voice.wav",
                "audio/wav",
                352_000,
                None,
                Some(SAMPLE_AUDIO_MS),
            ),
            waveform: (0..48u32).map(|i| (30 + (i * 37) % 200) as u8).collect(),
        },
    ];
    let messages: Vec<Message> = bodies
        .into_iter()
        .enumerate()
        .map(|(i, body)| Message {
            id: MessageId::new(format!("conv-media-m{}", i + 1)),
            conversation: cid.clone(),
            sender: anna.clone(),
            timestamp: TimestampMs(now - (8 - i as i64) * MINUTE),
            body,
            reply_to: None,
            reactions: vec![],
            edited: false,
            status: DeliveryStatus::Delivered,
        })
        .collect();
    let conversation = Conversation {
        id: cid,
        title: "Media sample".into(),
        avatar: None,
        service: ServiceKind::Telegram,
        account: account.clone(),
        kind: ConversationKind::Direct,
        last_message_preview: Some("Voice message".into()),
        last_activity: TimestampMs(now - MINUTE),
        unread_count: 0,
        pinned: false,
        is_request: false,
        folders: vec![FolderId::new("inbox")],
    };
    (conversation, messages)
}

const SAMPLE_AUDIO_MS: u32 = 8_000;
const SAMPLE_RATE: u32 = 22_050;

fn sample_svg(seed: u32, width: u32, height: u32) -> String {
    let (bg, fg) = if seed.is_multiple_of(2) {
        ("#44BBA4", "#393E41")
    } else {
        ("#393E41", "#D3D0CB")
    };
    let (w, h) = (width, height);
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{w}' height='{h}' viewBox='0 0 {w} {h}'>\
<rect width='{w}' height='{h}' fill='{bg}'/>\
<circle cx='{cx}' cy='{cy}' r='{r}' fill='{fg}'/>\
<rect x='0' y='{y}' width='{w}' height='{hh}' fill='#E7E5DF' opacity='0.5'/></svg>",
        cx = w * (20 + (seed % 60)) / 100,
        cy = h * 38 / 100,
        r = h.min(w) / 6,
        y = h * 70 / 100,
        hh = h * 30 / 100,
    )
}

/// 16-bit mono WAV with a rising arpeggio.
fn sample_wav() -> Vec<u8> {
    let samples = (SAMPLE_RATE as u64 * SAMPLE_AUDIO_MS as u64 / 1000) as u32;
    let notes = [261.63_f64, 329.63, 392.0, 523.25];
    let mut pcm = Vec::with_capacity(samples as usize * 2);
    for n in 0..samples {
        let t = f64::from(n) / f64::from(SAMPLE_RATE);
        let note = notes[((t * 4.0) as usize) % notes.len()];
        let fade = 1.0 - (t * 4.0).fract();
        let v = (t * note * std::f64::consts::TAU).sin() * fade * 0.4;
        pcm.extend_from_slice(&((v * f64::from(i16::MAX)) as i16).to_le_bytes());
    }
    let mut out = Vec::with_capacity(pcm.len() + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(&pcm);
    out
}

/// Writes a generated sample file to the temp folder and returns it.
fn sample_media_file(media: &MediaId, variant: MediaVariant) -> CoreResult<MediaFile> {
    let id = media.as_str();
    let seed = id
        .bytes()
        .fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b)));
    let (bytes, mime): (Vec<u8>, &str) = if id.starts_with("stub:image:") {
        let (w, h) = match variant {
            MediaVariant::Original => (1200, 800),
            MediaVariant::Thumbnail { width, height } => (width, height),
        };
        (sample_svg(seed, w, h).into_bytes(), "image/svg+xml")
    } else if id.starts_with("stub:audio:") && matches!(variant, MediaVariant::Original) {
        (sample_wav(), "audio/wav")
    } else if let (true, MediaVariant::Thumbnail { width, height }) =
        (id.starts_with("stub:video:"), variant)
    {
        (
            sample_svg(seed, width, height).into_bytes(),
            "image/svg+xml",
        )
    } else {
        return Err(CoreError::new(
            CoreErrorCode::Unsupported,
            "the stub has no such sample file",
        ));
    };
    let dir = std::env::temp_dir().join("most-stub-media");
    std::fs::create_dir_all(&dir)
        .map_err(|e| CoreError::new(CoreErrorCode::Internal, e.to_string()))?;
    let name = format!(
        "{}-{:?}.{}",
        id.replace(':', "_"),
        variant,
        if mime == "audio/wav" { "wav" } else { "svg" }
    )
    .replace([' ', '{', '}', ':', ','], "");
    let path = dir.join(name);
    std::fs::write(&path, &bytes)
        .map_err(|e| CoreError::new(CoreErrorCode::Internal, e.to_string()))?;
    Ok(MediaFile {
        path: path.to_string_lossy().into_owned(),
        mime: mime.to_owned(),
        size_bytes: bytes.len() as u64,
    })
}

#[cfg(test)]
mod media_tests {
    use super::*;

    #[test]
    fn sample_files_are_generated() {
        let img = sample_media_file(&MediaId::new("stub:image:1"), MediaVariant::Original).unwrap();
        assert_eq!(img.mime, "image/svg+xml");
        let wav = sample_media_file(&MediaId::new("stub:audio:1"), MediaVariant::Original).unwrap();
        assert!(std::fs::read(&wav.path).unwrap().starts_with(b"RIFF"));
        let err =
            sample_media_file(&MediaId::new("stub:video:1"), MediaVariant::Original).unwrap_err();
        assert_eq!(err.code, CoreErrorCode::Unsupported);
    }
}
