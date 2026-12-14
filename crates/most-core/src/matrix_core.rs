//! [`MatrixCore`]: the real implementation of [`CoreApi`] on top of matrix-rust-sdk.
//!
//! It owns login, sync, the conversation list, history, sending, reactions and read markers.
//! Everything else in the contract (search, contacts, folders, export, account connection)
//! belongs to other packages and is forwarded to a delegate [`CoreApi`], which is
//! [`StubCore`] until those packages are wired in.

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
    ConversationId, ExportFormat, ExportResult, Folder, FolderRule, MediaId, MergeSuggestion,
    Message, MessageId, OutgoingMessage, SearchHit, SearchQuery, ServiceKind, TimelinePage, UserId,
};
use tokio::sync::{RwLock, broadcast};

use crate::api::{
    CoreApi, CoreError, CoreErrorCode, CoreEvent, CoreResult, EventReceiver, MediaFile,
    MediaVariant, ServerLogin, SessionInfo, StubCore,
};
use crate::client::rooms::conversation_of;
use crate::client::{self, CoreConfig};
use crate::media::MediaCache;
use crate::store::BridgeCache;
use crate::sync::{SyncDriver, unread_total};
use crate::timeline::Timelines;

/// Capacity of the event channel; slow receivers lose the oldest events.
const EVENT_CAPACITY: usize = 512;

struct Session {
    client: Client,
    info: SessionInfo,
    driver: SyncDriver,
}

/// The core of the app, backed by a Matrix account on the Most server.
pub struct MatrixCore {
    config: CoreConfig,
    session: RwLock<Option<Session>>,
    events: broadcast::Sender<CoreEvent>,
    timelines: Timelines,
    bridges: Arc<BridgeCache>,
    media: MediaCache,
    delegate: Arc<dyn CoreApi>,
}

impl std::fmt::Debug for MatrixCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MatrixCore").finish_non_exhaustive()
    }
}

impl MatrixCore {
    /// Creates a core that answers search, contacts, folders, export and account connection
    /// with the fake data of [`StubCore`] until the real parts are plugged in with
    /// [`Self::with_delegate`].
    pub fn new(config: CoreConfig) -> Self {
        Self::with_delegate(config, Arc::new(StubCore::new()))
    }

    /// Creates a core that forwards everything it does not own to `delegate`.
    pub fn with_delegate(config: CoreConfig, delegate: Arc<dyn CoreApi>) -> Self {
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let bridges = Arc::new(BridgeCache::open(config.data_dir.join("bridges.json")));
        let media = MediaCache::new(config.data_dir.join("media"), config.media_cache_bytes);
        Self {
            config,
            media,
            session: RwLock::new(None),
            events,
            timelines: Timelines::default(),
            bridges,
            delegate,
        }
    }

    /// Restores the saved session, if there is one, and starts syncing. Call it on app start.
    pub async fn restore_session(&self) -> CoreResult<Option<SessionInfo>> {
        let Some((client, saved)) = client::restore(&self.config).await? else {
            return Ok(None);
        };
        let info = session_info(&client, &saved.server_url, saved.display_name)?;
        self.start(client, info.clone()).await?;
        Ok(Some(info))
    }

    /// Logs out: stops syncing, invalidates the token on the server and forgets the session.
    pub async fn logout(&self) -> CoreResult<()> {
        let Some(session) = self.session.write().await.take() else {
            return Ok(());
        };
        session.driver.stop().await;
        self.timelines.clear().await;
        self.bridges.clear();
        client::forget_session(&self.config.data_dir);
        // The server may be unreachable; the local session is gone either way.
        let _ = session.client.logout().await;
        Ok(())
    }

    async fn start(&self, client: Client, info: SessionInfo) -> CoreResult<()> {
        let driver =
            SyncDriver::start(client.clone(), self.events.clone(), self.bridges.clone()).await?;
        let previous = self.session.write().await.replace(Session {
            client,
            info,
            driver,
        });
        if let Some(previous) = previous {
            previous.driver.stop().await;
        }
        Ok(())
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
        self.start(client, info.clone()).await?;
        Ok(info)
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
        let mut conversations: Vec<_> = join_all(
            rooms
                .iter()
                .map(|room| conversation_of(room, &self.bridges)),
        )
        .await
        .into_iter()
        .filter(|c| matches_filter(c, &filter))
        .collect();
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
        self.timelines
            .page(&room, &own, before.as_ref(), limit)
            .await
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
        self.delegate.search(query).await
    }

    async fn list_accounts(&self) -> CoreResult<Vec<ConnectedAccount>> {
        self.delegate.list_accounts().await
    }

    async fn start_connect(&self, service: ServiceKind, flow: FlowId) -> CoreResult<LoginSession> {
        self.delegate.start_connect(service, flow).await
    }

    async fn submit_login_step(&self, login: LoginId, input: LoginInput) -> CoreResult<LoginStep> {
        self.delegate.submit_login_step(login, input).await
    }

    async fn disconnect_account(&self, account: AccountId) -> CoreResult<()> {
        self.delegate.disconnect_account(account).await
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
        self.delegate.list_contacts().await
    }

    async fn suggest_merges(&self) -> CoreResult<Vec<MergeSuggestion>> {
        self.delegate.suggest_merges().await
    }

    async fn merge_contacts(&self, first: ContactId, second: ContactId) -> CoreResult<Contact> {
        self.delegate.merge_contacts(first, second).await
    }

    async fn list_folders(&self) -> CoreResult<Vec<Folder>> {
        self.delegate.list_folders().await
    }

    async fn save_folder_rule(&self, rule: FolderRule) -> CoreResult<Folder> {
        self.delegate.save_folder_rule(rule).await
    }

    async fn export_chat(
        &self,
        conversation: ConversationId,
        format: ExportFormat,
        path: String,
    ) -> CoreResult<ExportResult> {
        self.delegate.export_chat(conversation, format, path).await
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
