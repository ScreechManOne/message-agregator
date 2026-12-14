//! Behaviour of `StubCore`, the fake core other packages build against.

use most_connector::{FlowId, LoginInput, LoginStep};
use most_core::api::{CoreApi, CoreErrorCode, CoreEvent, ServerLogin, StubCore};
use most_types::{
    ConversationFilter, ConversationId, ExportFormat, FolderRule, MessageId, OutgoingMessage,
    SearchQuery, ServiceKind,
};

fn core() -> StubCore {
    StubCore::new()
}

#[tokio::test]
async fn login_requires_credentials() {
    let c = core();
    let bad = c
        .login_server(ServerLogin {
            server_url: "https://x".into(),
            email: String::new(),
            password: String::new(),
        })
        .await;
    assert_eq!(bad.unwrap_err().code, CoreErrorCode::InvalidInput);
    let ok = c
        .login_server(ServerLogin {
            server_url: "https://x".into(),
            email: "a@b.c".into(),
            password: "pw".into(),
        })
        .await
        .unwrap();
    assert_eq!(ok.display_name, "a@b.c");
}

#[tokio::test]
async fn lists_and_filters_conversations() {
    let c = core();
    let all = c
        .list_conversations(ConversationFilter::default())
        .await
        .unwrap();
    assert!(all.len() >= 3);
    assert!(all[0].pinned, "pinned conversations come first");
    let mail = c
        .list_conversations(ConversationFilter {
            service: Some(ServiceKind::Email),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(mail.iter().all(|x| x.service == ServiceKind::Email) && !mail.is_empty());
    let requests = c
        .list_conversations(ConversationFilter {
            requests: Some(true),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(requests.iter().all(|x| x.is_request) && !requests.is_empty());
    let page = c
        .list_conversations(ConversationFilter {
            limit: Some(1),
            offset: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(page.len(), 1);
}

#[tokio::test]
async fn timeline_paginates_and_reports_missing() {
    let c = core();
    let id = ConversationId::new("conv-anna");
    let newest = c.get_timeline(id.clone(), None, 1).await.unwrap();
    assert_eq!(newest.messages.len(), 1);
    assert!(newest.has_more);
    let older = c
        .get_timeline(id.clone(), Some(newest.messages[0].id.clone()), 10)
        .await
        .unwrap();
    assert_eq!(older.messages.len(), 1);
    assert!(!older.has_more);
    let missing = c.get_timeline(ConversationId::new("nope"), None, 10).await;
    assert_eq!(missing.unwrap_err().code, CoreErrorCode::NotFound);
}

#[tokio::test]
async fn send_message_appends_and_emits() {
    let c = core();
    let mut rx = c.subscribe();
    let id = ConversationId::new("conv-anna");
    let sent = c
        .send_message(id.clone(), OutgoingMessage::text("see you"))
        .await
        .unwrap();
    assert!(sent.sender.is_self);
    let page = c.get_timeline(id.clone(), None, 50).await.unwrap();
    assert_eq!(page.messages.last().unwrap().id, sent.id);
    assert!(matches!(
        rx.recv().await.unwrap(),
        CoreEvent::MessageReceived { .. }
    ));
    assert!(matches!(
        rx.recv().await.unwrap(),
        CoreEvent::ConversationUpdated { .. }
    ));
    let list = c
        .list_conversations(ConversationFilter::default())
        .await
        .unwrap();
    let conv = list.iter().find(|x| x.id == id).unwrap();
    assert_eq!(conv.last_message_preview.as_deref(), Some("see you"));
}

#[tokio::test]
async fn mark_read_clears_unread_and_reports_total() {
    let c = core();
    let mut rx = c.subscribe();
    let id = ConversationId::new("conv-anna");
    let last = c
        .get_timeline(id.clone(), None, 1)
        .await
        .unwrap()
        .messages
        .remove(0);
    c.mark_read(id.clone(), last.id).await.unwrap();
    assert!(
        matches!(rx.recv().await.unwrap(), CoreEvent::ConversationUpdated { conversation } if conversation.unread_count == 0)
    );
    assert!(matches!(
        rx.recv().await.unwrap(),
        CoreEvent::UnreadTotalChanged { total: 2 }
    ));
    let bad = c.mark_read(id, MessageId::new("nope")).await;
    assert_eq!(bad.unwrap_err().code, CoreErrorCode::NotFound);
}

#[tokio::test]
async fn reactions_toggle() {
    let c = core();
    let id = ConversationId::new("conv-anna");
    let m = c
        .get_timeline(id.clone(), None, 1)
        .await
        .unwrap()
        .messages
        .remove(0);
    c.react(id.clone(), m.id.clone(), "👍".into(), true)
        .await
        .unwrap();
    c.react(id.clone(), m.id.clone(), "👍".into(), true)
        .await
        .unwrap();
    let r = &c.get_timeline(id.clone(), None, 1).await.unwrap().messages[0].reactions;
    assert_eq!((r.len(), r[0].count, r[0].by_me), (1, 1, true));
    c.react(id.clone(), m.id.clone(), "👍".into(), false)
        .await
        .unwrap();
    assert!(
        c.get_timeline(id, None, 1).await.unwrap().messages[0]
            .reactions
            .is_empty()
    );
}

#[tokio::test]
async fn search_finds_text_case_insensitively() {
    let c = core();
    let hits = c
        .search(SearchQuery {
            text: "FRIDAY".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].service, ServiceKind::Telegram);
    let none = c
        .search(SearchQuery {
            text: "zzzz".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(none.is_empty());
}

#[tokio::test]
async fn connect_and_disconnect_account() {
    let c = core();
    let before = c.list_accounts().await.unwrap().len();
    let mut rx = c.subscribe();
    let session = c
        .start_connect(ServiceKind::Discord, FlowId::new("password"))
        .await
        .unwrap();
    let input = LoginInput::from([
        ("login".into(), "me".into()),
        ("password".into(), "pw".into()),
    ]);
    let LoginStep::Complete { account } = c
        .submit_login_step(session.login.clone(), input)
        .await
        .unwrap()
    else {
        panic!("expected Complete");
    };
    assert!(matches!(
        rx.recv().await.unwrap(),
        CoreEvent::AccountStateChanged { .. }
    ));
    assert_eq!(c.list_accounts().await.unwrap().len(), before + 1);
    c.disconnect_account(account.id.clone()).await.unwrap();
    assert_eq!(c.list_accounts().await.unwrap().len(), before);
    assert_eq!(
        c.disconnect_account(account.id).await.unwrap_err().code,
        CoreErrorCode::NotFound
    );
}

#[tokio::test]
async fn connect_errors_map_to_core_errors() {
    let c = core();
    let err = c
        .start_connect(ServiceKind::Vk, FlowId::new("qr"))
        .await
        .unwrap_err();
    assert_eq!(err.code, CoreErrorCode::Unsupported);
    let err = c
        .start_connect(ServiceKind::Slack, FlowId::new("nope"))
        .await
        .unwrap_err();
    assert_eq!(err.code, CoreErrorCode::InvalidInput);
    let session = c
        .start_connect(ServiceKind::Slack, FlowId::new("password"))
        .await
        .unwrap();
    let input = LoginInput::from([
        ("login".into(), "me".into()),
        ("password".into(), "wrong".into()),
    ]);
    let err = c.submit_login_step(session.login, input).await.unwrap_err();
    assert_eq!(err.code, CoreErrorCode::Connector);
}

#[tokio::test]
async fn contacts_merge() {
    let c = core();
    let suggestions = c.suggest_merges().await.unwrap();
    assert_eq!(suggestions.len(), 1);
    let s = &suggestions[0];
    let merged = c
        .merge_contacts(s.first.clone(), s.second.clone())
        .await
        .unwrap();
    assert_eq!(merged.identities.len(), 2);
    assert!(c.suggest_merges().await.unwrap().is_empty());
    assert_eq!(
        c.merge_contacts(s.first.clone(), s.second.clone())
            .await
            .unwrap_err()
            .code,
        CoreErrorCode::NotFound
    );
}

#[tokio::test]
async fn folders_and_export() {
    let c = core();
    let n = c.list_folders().await.unwrap().len();
    let rule = FolderRule {
        id: None,
        name: "Work".into(),
        match_all: true,
        conditions: vec![],
    };
    let folder = c.save_folder_rule(rule).await.unwrap();
    assert_eq!(c.list_folders().await.unwrap().len(), n + 1);
    let mut rule = folder.rule.unwrap();
    rule.name = "Work 2".into();
    c.save_folder_rule(rule).await.unwrap();
    assert_eq!(c.list_folders().await.unwrap().len(), n + 1);
    let r = c
        .export_chat(
            ConversationId::new("conv-anna"),
            ExportFormat::Json,
            "/tmp/x.json".into(),
        )
        .await
        .unwrap();
    assert_eq!(r.message_count, 2);
}

#[tokio::test]
async fn core_api_is_object_safe() {
    let c: Box<dyn CoreApi> = Box::new(core());
    assert!(!c.list_accounts().await.unwrap().is_empty());
}

#[tokio::test]
async fn conversation_actions_change_the_list() {
    use most_core::api::{ARCHIVED_FOLDER, ConversationAction};
    let c = core();
    let all = c
        .list_conversations(ConversationFilter::default())
        .await
        .unwrap();
    let id = all[0].id.clone();
    let pinned = c
        .update_conversation(id.clone(), ConversationAction::Pin { pinned: true })
        .await
        .unwrap()
        .unwrap();
    assert!(pinned.pinned);
    let archived = c
        .update_conversation(id.clone(), ConversationAction::Archive { archived: true })
        .await
        .unwrap()
        .unwrap();
    assert!(
        archived
            .folders
            .iter()
            .any(|f| f.as_str() == ARCHIVED_FOLDER)
    );
    let gone = c
        .update_conversation(id.clone(), ConversationAction::Decline)
        .await
        .unwrap();
    assert!(gone.is_none());
    let err = c
        .update_conversation(id, ConversationAction::Accept)
        .await
        .unwrap_err();
    assert_eq!(err.code, CoreErrorCode::NotFound);
}
