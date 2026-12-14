//! [`MatrixCore`]: the real implementation of [`CoreApi`] on top of matrix-rust-sdk.
//!
//! It owns login, sync, the conversation list, history, sending, reactions and read markers.
//! Search, contacts, folders and export run on [`LocalServices`], which learn from the same
//! messages. Messenger connections go to the Most API of the server ([`ApiClient`]).

use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::join_all;
use matrix_sdk::room::Room;
use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;
use matrix_sdk::ruma::events::receipt::ReceiptThread;
use matrix_sdk::ruma::{EventId, RoomId};
use matrix_sdk::{Client, RoomState};
use most_connector::{FlowId, LoginId, LoginInput, LoginSession, LoginStep};
use most_types::{
    AccountId, ConnectedAccount, Contact, ContactId, Conversation, ConversationFilter,
    ConversationId, ExportFormat, ExportResult, Folder, FolderId, FolderRule, MediaId,
    MergeSuggestion, Message, MessageId, OutgoingMessage, SearchHit, SearchQuery, ServiceKind,
    TimelinePage, TimestampMs, UserId,
};
use tokio::sync::{RwLock, broadcast};
use tokio::task::JoinHandle;

use crate::api::{
    ConversationAction, CoreApi, CoreError, CoreErrorCode, CoreEvent, CoreResult, EventReceiver,
    MediaFile, MediaVariant, SNOOZED_FOLDER, ServerLogin, ServiceOffer, SessionInfo,
};
use crate::client::api::ApiClient;
use crate::client::rooms::conversation_of;
use crate::client::{self, CoreConfig};
use crate::media::MediaCache;
use crate::services::LocalServices;
use crate::store::BridgeCache;
use crate::sync::{SyncDriver, unread_total};
use crate::timeline::Timelines;

/// Capacity of the event channel; slow receivers lose the oldest events.
const EVENT_CAPACITY: usize = 512;

struct Session {
    client: Client,
    info: SessionInfo,
    driver: SyncDriver,
    api: Arc<ApiClient>,
    indexer: JoinHandle<()>,
}

/// The core of the app, backed by a Matrix account on the Most server.
pub struct MatrixCore {
    config: CoreConfig,
    session: RwLock<Option<Session>>,
    events: broadcast::Sender<CoreEvent>,
    timelines: Timelines,
    bridges: Arc<BridgeCache>,
    media: MediaCache,
    services: Arc<LocalServices>,
    /// Set once the saved session was looked for, so the first `current_session` restores it.
    restored: tokio::sync::Mutex<bool>,
}

impl std::fmt::Debug for MatrixCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MatrixCore").finish_non_exhaustive()
    }
}

impl MatrixCore {
    /// Creates a core that keeps its data in `config.data_dir`.
    pub fn new(config: CoreConfig) -> Self {
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let bridges = Arc::new(BridgeCache::open(config.data_dir.join("bridges.json")));
        let media = MediaCache::new(config.data_dir.join("media"), config.media_cache_bytes);
        let services = Arc::new(LocalServices::open(config.data_dir.join("local")));
        Self {
            config,
            media,
            session: RwLock::new(None),
            events,
            timelines: Timelines::default(),
            bridges,
            services,
            restored: tokio::sync::Mutex::new(false),
        }
    }

    /// Restores the saved session, if there is one, and starts syncing. Call it on app start.
    pub async fn restore_session(&self) -> CoreResult<Option<SessionInfo>> {
        let Some((client, saved)) = client::restore(&self.config).await? else {
            return Ok(None);
        };
        let info = session_info(&client, &saved.server_url, saved.display_name)?;
        let api = Arc::new(ApiClient::new(&saved.server_url, saved.api_token)?);
        self.start(client, info.clone(), api).await?;
        Ok(Some(info))
    }

    /// Logs out: stops syncing, invalidates the token on the server and forgets the session.
    pub async fn logout(&self) -> CoreResult<()> {
        let Some(session) = self.session.write().await.take() else {
            return Ok(());
        };
        session.driver.stop().await;
        session.indexer.abort();
        session.api.logout().await;
        self.timelines.clear().await;
        self.bridges.clear();
        self.services.clear();
        client::forget_session(&self.config.data_dir);
        // The server may be unreachable; the local session is gone either way.
        let _ = session.client.logout().await;
        Ok(())
    }

    async fn start(
        &self,
        client: Client,
        info: SessionInfo,
        api: Arc<ApiClient>,
    ) -> CoreResult<()> {
        let driver =
            SyncDriver::start(client.clone(), self.events.clone(), self.bridges.clone()).await?;
        let indexer = self.spawn_indexer(client.clone());
        let previous = self.session.write().await.replace(Session {
            client,
            info,
            driver,
            api,
            indexer,
        });
        if let Some(previous) = previous {
            previous.driver.stop().await;
            previous.indexer.abort();
        }
        Ok(())
    }

    /// Feeds new messages to the search index and the contact book.
    fn spawn_indexer(&self, client: Client) -> JoinHandle<()> {
        let mut events = self.events.subscribe();
        let services = self.services.clone();
        let bridges = self.bridges.clone();
        tokio::spawn(async move {
            loop {
                match events.recv().await {
                    Ok(CoreEvent::MessageReceived { message }) => {
                        let room = RoomId::parse(message.conversation.as_str())
                            .ok()
                            .and_then(|id| client.get_room(&id));
                        if let Some(room) = room {
                            let conversation = conversation_of(&room, &bridges).await;
                            services.observe(&conversation, &[message]);
                        }
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        })
    }

    /// Logs in to the Most API next to the Matrix login. An account that exists only on the
    /// Matrix side (made before the API) is adopted: the API checks the password with Matrix.
    /// A server without the API still works for chatting.
    async fn connect_api(&self, login: &ServerLogin) -> Arc<ApiClient> {
        let device = self.config.device_name.as_str();
        let api = match ApiClient::new(&login.server_url, None) {
            Ok(api) => api,
            Err(error) => {
                tracing::warn!(%error, "cannot build the API client");
                return Arc::new(ApiClient::new("http://invalid.invalid", None).expect("client"));
            }
        };
        let first = api.login(&login.email, &login.password, device).await;
        if matches!(&first, Err(e) if e.code == CoreErrorCode::NotLoggedIn) {
            if let Err(error) = api.register(&login.email, &login.password, device).await {
                tracing::warn!(%error, "the Most API refused to adopt the account");
            }
        } else if let Err(error) = first {
            tracing::warn!(%error, "the Most API is not reachable");
        }
        client::store_api_token(&self.config.data_dir, api.token());
        Arc::new(api)
    }

    async fn api(&self) -> CoreResult<Arc<ApiClient>> {
        match self.session.read().await.as_ref() {
            Some(s) => Ok(s.api.clone()),
            None => Err(CoreError::new(
                CoreErrorCode::NotLoggedIn,
                "Not logged in to the Most server",
            )),
        }
    }

    /// Adds folders to conversations: smart folders, archive and snooze.
    fn decorate(&self, conversations: &mut [Conversation]) {
        let own: Vec<_> = conversations.iter().map(|c| c.folders.clone()).collect();
        self.services.classify(conversations);
        for (conversation, mut kept) in conversations.iter_mut().zip(own) {
            conversation.folders.append(&mut kept);
            if self.services.is_snoozed(&conversation.id) {
                conversation.folders.push(FolderId::new(SNOOZED_FOLDER));
            }
        }
    }

    async fn client(&self) -> CoreResult<(Client, SessionInfo)> {
        match self.session.read().await.as_ref() {
            Some(s) => Ok((s.client.clone(), s.info.clone())),
            None => Err(CoreError::new(
                CoreErrorCode::NotLoggedIn,
                "Not logged in to the Most server",
            )),
        }
    }

    async fn room(&self, conversation: &ConversationId) -> CoreResult<(Client, Room, SessionInfo)> {
        let (client, info) = self.client().await?;
        let room_id = RoomId::parse(conversation.as_str())
            .map_err(|_| CoreError::not_found(format!("conversation {conversation}")))?;
        let room = client
            .get_room(&room_id)
            .ok_or_else(|| CoreError::not_found(format!("conversation {conversation}")))?;
        Ok((client, room, info))
    }
}

fn session_info(
    client: &Client,
    server_url: &str,
    display_name: String,
) -> CoreResult<SessionInfo> {
    let user = client
        .user_id()
        .ok_or_else(|| CoreError::new(CoreErrorCode::NotLoggedIn, "No user in the session"))?;
    Ok(SessionInfo {
        user: UserId::new(user.as_str()),
        display_name,
        server_url: server_url.to_owned(),
    })
}

fn own_user_id(client: &Client) -> CoreResult<matrix_sdk::ruma::OwnedUserId> {
    client
        .user_id()
        .map(ToOwned::to_owned)
        .ok_or_else(|| CoreError::new(CoreErrorCode::NotLoggedIn, "No user in the session"))
}

fn matches_filter(conversation: &Conversation, filter: &ConversationFilter) -> bool {
    filter.service.is_none_or(|s| conversation.service == s)
        && filter
            .account
            .as_ref()
            .is_none_or(|a| &conversation.account == a)
        && filter
            .folder
            .as_ref()
            .is_none_or(|f| conversation.folders.contains(f))
        && (!filter.unread_only || conversation.unread_count > 0)
        && filter.requests.is_none_or(|r| conversation.is_request == r)
}

/// Pinned first, then newest activity first.
fn sort_conversations(conversations: &mut [Conversation]) {
    conversations.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.last_activity.cmp(&a.last_activity))
            .then_with(|| a.id.cmp(&b.id))
    });
}

#[async_trait]
impl CoreApi for MatrixCore {
    async fn login_server(&self, login: ServerLogin) -> CoreResult<SessionInfo> {
        // Any earlier session ends here.
        self.logout().await?;
        let (client, saved) = client::login(&self.config, &login).await?;
        let info = session_info(&client, &saved.server_url, saved.display_name)?;
        let api = self.connect_api(&login).await;
        self.start(client, info.clone(), api).await?;
        Ok(info)
    }

    async fn current_session(&self) -> CoreResult<Option<SessionInfo>> {
        let mut restored = self.restored.lock().await;
        if !*restored {
            *restored = true;
            if let Err(error) = self.restore_session().await {
                tracing::warn!(%error, "cannot restore the saved session");
            }
        }
        Ok(self.session.read().await.as_ref().map(|s| s.info.clone()))
    }

    async fn logout_server(&self) -> CoreResult<()> {
        self.logout().await
    }

    async fn register_server(&self, login: ServerLogin) -> CoreResult<SessionInfo> {
        let api = ApiClient::new(&login.server_url, None)?;
        api.register(&login.email, &login.password, &self.config.device_name)
            .await?;
        self.login_server(login).await
    }

    async fn list_services(&self) -> CoreResult<Vec<ServiceOffer>> {
        self.api().await?.services().await
    }

    async fn update_conversation(
        &self,
        conversation: ConversationId,
        action: ConversationAction,
    ) -> CoreResult<Option<Conversation>> {
        let (_, room, _) = self.room(&conversation).await?;
        let net = |e: matrix_sdk::Error| CoreError::new(CoreErrorCode::Network, e.to_string());
        match action {
            ConversationAction::Pin { pinned } => {
                room.set_is_favourite(pinned, None).await.map_err(net)?;
            }
            ConversationAction::Archive { archived } => {
                room.set_is_low_priority(archived, None)
                    .await
                    .map_err(net)?;
            }
            ConversationAction::Snooze { until } => self.services.snooze(&conversation, until),
            ConversationAction::Accept => room.join().await.map_err(net)?,
            ConversationAction::Decline => {
                room.leave().await.map_err(net)?;
                let _ = room.forget().await;
                return Ok(None);
            }
        }
        let mut updated = [conversation_of(&room, &self.bridges).await];
        self.decorate(&mut updated);
        let [updated] = updated;
        let _ = self.events.send(CoreEvent::ConversationUpdated {
            conversation: updated.clone(),
        });
        Ok(Some(updated))
    }

    async fn list_conversations(
        &self,
        filter: ConversationFilter,
    ) -> CoreResult<Vec<Conversation>> {
        let (client, _) = self.client().await?;
        let rooms: Vec<_> = client
            .rooms()
            .into_iter()
            .filter(|room| {
                matches!(room.state(), RoomState::Joined | RoomState::Invited) && !room.is_space()
            })
            .collect();
        let mut conversations: Vec<Conversation> = join_all(
            rooms
                .iter()
                .map(|room| conversation_of(room, &self.bridges)),
        )
        .await
        .into_iter()
        .collect();
        self.decorate(&mut conversations);
        conversations.retain(|c| matches_filter(c, &filter));
        sort_conversations(&mut conversations);
        let offset = filter.offset.unwrap_or(0) as usize;
        let limit = filter.limit.map_or(usize::MAX, |l| l as usize);
        Ok(conversations.into_iter().skip(offset).take(limit).collect())
    }

    async fn get_timeline(
        &self,
        conversation: ConversationId,
        before: Option<MessageId>,
        limit: u32,
    ) -> CoreResult<TimelinePage> {
        let (client, room, _) = self.room(&conversation).await?;
        let own = own_user_id(&client)?;
        let page = self
            .timelines
            .page(&room, &own, before.as_ref(), limit)
            .await?;
        let conversation = conversation_of(&room, &self.bridges).await;
        self.services.observe(&conversation, &page.messages);
        Ok(page)
    }

    async fn send_message(
        &self,
        conversation: ConversationId,
        message: OutgoingMessage,
    ) -> CoreResult<Message> {
        let (client, room, info) = self.room(&conversation).await?;
        let own = own_user_id(&client)?;
        self.timelines
            .send(&room, &own, Some(info.display_name), message)
            .await
    }

    async fn react(
        &self,
        conversation: ConversationId,
        message: MessageId,
        emoji: String,
        present: bool,
    ) -> CoreResult<()> {
        let (client, room, _) = self.room(&conversation).await?;
        let own = own_user_id(&client)?;
        self.timelines
            .react(&room, &own, &message, &emoji, present)
            .await
    }

    async fn mark_read(&self, conversation: ConversationId, up_to: MessageId) -> CoreResult<()> {
        let (client, room, _) = self.room(&conversation).await?;
        let event_id = EventId::parse(up_to.as_str()).map_err(|_| {
            CoreError::new(
                CoreErrorCode::InvalidInput,
                "The message is not confirmed by the server yet",
            )
        })?;
        room.send_single_receipt(ReceiptType::Read, ReceiptThread::Unthreaded, event_id)
            .await
            .map_err(|e| CoreError::new(CoreErrorCode::Network, e.to_string()))?;
        let _ = room.set_unread_flag(false).await;
        let conversation = conversation_of(&room, &self.bridges).await;
        let _ = self
            .events
            .send(CoreEvent::ConversationUpdated { conversation });
        let _ = self.events.send(CoreEvent::UnreadTotalChanged {
            total: unread_total(&client),
        });
        Ok(())
    }

    async fn search(&self, query: SearchQuery) -> CoreResult<Vec<SearchHit>> {
        self.services.search(&query)
    }

    async fn list_accounts(&self) -> CoreResult<Vec<ConnectedAccount>> {
        match self.api().await?.connections().await {
            Err(error) if error.code != CoreErrorCode::NotLoggedIn => {
                tracing::warn!(%error, "cannot list connected accounts");
                Ok(Vec::new())
            }
            other => other,
        }
    }

    async fn start_connect(&self, service: ServiceKind, flow: FlowId) -> CoreResult<LoginSession> {
        self.api().await?.start_login(service, &flow).await
    }

    async fn submit_login_step(&self, login: LoginId, input: LoginInput) -> CoreResult<LoginStep> {
        self.api().await?.submit_step(&login, &input).await
    }

    async fn disconnect_account(&self, account: AccountId) -> CoreResult<()> {
        self.api().await?.disconnect(&account).await
    }

    async fn get_media(
        &self,
        media: MediaId,
        variant: MediaVariant,
        mime: String,
    ) -> CoreResult<MediaFile> {
        let (client, _) = self.client().await?;
        crate::media::fetch(&client, &self.media, &media, variant, &mime).await
    }

    async fn list_contacts(&self) -> CoreResult<Vec<Contact>> {
        self.services.contacts()
    }

    async fn suggest_merges(&self) -> CoreResult<Vec<MergeSuggestion>> {
        self.services.suggest_merges()
    }

    async fn merge_contacts(&self, first: ContactId, second: ContactId) -> CoreResult<Contact> {
        self.services.merge_contacts(&first, &second)
    }

    async fn list_folders(&self) -> CoreResult<Vec<Folder>> {
        let conversations = match self.list_conversations(ConversationFilter::default()).await {
            Ok(list) => list,
            Err(e) if e.code == CoreErrorCode::NotLoggedIn => Vec::new(),
            Err(e) => return Err(e),
        };
        self.services.folders(&conversations)
    }

    async fn save_folder_rule(&self, rule: FolderRule) -> CoreResult<Folder> {
        self.services.save_folder_rule(rule)
    }

    async fn export_chat(
        &self,
        conversation: ConversationId,
        format: ExportFormat,
        path: String,
    ) -> CoreResult<ExportResult> {
        let title = self
            .list_conversations(ConversationFilter::default())
            .await?
            .into_iter()
            .find(|c| c.id == conversation)
            .ok_or_else(|| CoreError::not_found(format!("conversation {conversation}")))?;
        // Oldest pages are read until the start of the history.
        let mut messages: Vec<Message> = Vec::new();
        let mut before: Option<MessageId> = None;
        loop {
            let page = self
                .get_timeline(conversation.clone(), before.clone(), 200)
                .await?;
            let first = page.messages.first().map(|m| m.id.clone());
            messages.splice(0..0, page.messages);
            match (page.has_more, first) {
                (true, Some(id)) => before = Some(id),
                _ => break,
            }
        }
        let dir = std::path::Path::new(&path)
            .parent()
            .filter(|p| p.is_absolute() && p.is_dir())
            .map_or_else(
                || self.config.export_dir.clone(),
                std::path::Path::to_path_buf,
            );
        let meta = crate::export::ExportMeta {
            title: title.title,
            service: title.service,
            exported_at: TimestampMs::now(),
        };
        crate::export::export_to_dir(&dir, &meta, &messages, format)
            .map_err(|e| CoreError::new(CoreErrorCode::Internal, e.to_string()))
    }

    fn subscribe(&self) -> EventReceiver {
        self.events.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use most_types::{ConversationKind, FolderId, TimestampMs};

    fn conv(
        id: &str,
        service: ServiceKind,
        activity: i64,
        pinned: bool,
        unread: u32,
    ) -> Conversation {
        Conversation {
            id: ConversationId::new(id),
            title: id.into(),
            avatar: None,
            service,
            account: AccountId::new("acc"),
            kind: ConversationKind::Direct,
            last_message_preview: None,
            last_activity: TimestampMs(activity),
            unread_count: unread,
            pinned,
            is_request: false,
            folders: vec![],
        }
    }

    #[test]
    fn sorting_puts_pinned_first_then_newest() {
        let mut list = vec![
            conv("old", ServiceKind::Telegram, 1, false, 0),
            conv("new", ServiceKind::Telegram, 9, false, 0),
            conv("pin", ServiceKind::Telegram, 0, true, 0),
        ];
        sort_conversations(&mut list);
        let ids: Vec<_> = list.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["pin", "new", "old"]);
    }

    #[test]
    fn filters_combine() {
        let mut tg = conv("a", ServiceKind::Telegram, 1, false, 2);
        tg.folders = vec![FolderId::new("work")];
        let wa = conv("b", ServiceKind::WhatsApp, 1, false, 0);

        let by_service = ConversationFilter {
            service: Some(ServiceKind::Telegram),
            ..Default::default()
        };
        assert!(matches_filter(&tg, &by_service) && !matches_filter(&wa, &by_service));

        let unread = ConversationFilter {
            unread_only: true,
            ..Default::default()
        };
        assert!(matches_filter(&tg, &unread) && !matches_filter(&wa, &unread));

        let folder = ConversationFilter {
            folder: Some(FolderId::new("work")),
            ..Default::default()
        };
        assert!(matches_filter(&tg, &folder) && !matches_filter(&wa, &folder));

        let requests = ConversationFilter {
            requests: Some(true),
            ..Default::default()
        };
        assert!(!matches_filter(&tg, &requests));
    }

    #[tokio::test]
    async fn commands_need_a_login() {
        let dir = std::env::temp_dir().join("most-core-test-nologin");
        let core = MatrixCore::new(CoreConfig::new(dir));
        let err = core
            .list_conversations(ConversationFilter::default())
            .await
            .unwrap_err();
        assert_eq!(err.code, CoreErrorCode::NotLoggedIn);
        // What other packages own still answers.
        assert!(core.list_folders().await.is_ok());
    }
}
