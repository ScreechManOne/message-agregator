use most_types::{AccountId, MediaId, ServiceKind};

use super::*;

const DAY: i64 = UNANSWERED_AFTER_MS;

fn conv(id: &str, service: ServiceKind, account: &str, activity: i64) -> Conversation {
    Conversation {
        id: id.into(),
        title: format!("Chat {id}"),
        avatar: None::<MediaId>,
        service,
        account: AccountId::new(account),
        kind: ConversationKind::Direct,
        last_message_preview: Some("hello".into()),
        last_activity: TimestampMs(activity),
        unread_count: 0,
        pinned: false,
        is_request: false,
        folders: Vec::new(),
    }
}

fn view<'a>(
    c: &'a Conversation,
    contacts: &'a [ContactId],
    from_self: Option<bool>,
) -> ConversationView<'a> {
    ConversationView {
        conversation: c,
        contacts,
        last_from_self: from_self,
    }
}

fn ids(v: Vec<FolderId>) -> Vec<String> {
    v.into_iter().map(|f| f.to_string()).collect()
}

fn rule(name: &str, match_all: bool, conditions: Vec<RuleCondition>) -> FolderRule {
    FolderRule {
        id: None,
        name: name.into(),
        match_all,
        conditions,
    }
}

#[test]
fn slack_workspace_rule_from_the_plan() {
    // «если источник = Slack и рабочее пространство = X, то папка Работа»:
    // a Slack workspace is one account, so the rule is service AND account.
    let mut engine = FolderEngine::new();
    let folder = engine
        .save_rule(rule(
            "Проект X",
            true,
            vec![
                RuleCondition::Service {
                    service: ServiceKind::Slack,
                },
                RuleCondition::Account {
                    account: AccountId::new("ws-x"),
                },
            ],
        ))
        .unwrap();
    let x = conv("1", ServiceKind::Slack, "ws-x", 0);
    let y = conv("2", ServiceKind::Slack, "ws-y", 0);
    let tg = conv("3", ServiceKind::Telegram, "ws-x", 0);
    let now = TimestampMs(0);
    assert!(ids(engine.classify(&view(&x, &[], None), now)).contains(&folder.id.to_string()));
    assert!(!ids(engine.classify(&view(&y, &[], None), now)).contains(&folder.id.to_string()));
    assert!(!ids(engine.classify(&view(&tg, &[], None), now)).contains(&folder.id.to_string()));
    // Slack is a business channel, so both Slack chats are also in the built-in «Работа».
    assert!(ids(engine.classify(&view(&y, &[], None), now)).contains(&WORK.to_string()));
}

#[test]
fn any_and_all_matching() {
    let c = conv("1", ServiceKind::Telegram, "a", 0);
    let contacts = [ContactId::new("anna")];
    let v = view(&c, &contacts, None);
    let any = rule(
        "any",
        false,
        vec![
            RuleCondition::Pinned,
            RuleCondition::Contact {
                contact: "anna".into(),
            },
        ],
    );
    let all = rule(
        "all",
        true,
        vec![
            RuleCondition::Pinned,
            RuleCondition::Contact {
                contact: "anna".into(),
            },
        ],
    );
    assert!(matches_rule(&any, &v));
    assert!(!matches_rule(&all, &v));
    assert!(!matches_rule(&rule("empty", true, vec![]), &v));
    assert!(!matches_rule(&rule("empty", false, vec![]), &v));
}

#[test]
fn text_unread_and_pinned_conditions() {
    let mut c = conv("1", ServiceKind::Email, "a", 0);
    c.title = "Счёт на оплату".into();
    c.unread_count = 2;
    c.pinned = true;
    let v = view(&c, &[], None);
    let t = |s: &str| {
        matches_rule(
            &rule(
                "t",
                true,
                vec![RuleCondition::TextContains { text: s.into() }],
            ),
            &v,
        )
    };
    assert!(t("СЧЁТ"));
    assert!(t("hello"));
    assert!(!t("договор"));
    assert!(!t(""));
    assert!(matches_rule(
        &rule(
            "u",
            true,
            vec![RuleCondition::Unread, RuleCondition::Pinned]
        ),
        &v
    ));
}

#[test]
fn builtin_folders_work_and_important() {
    let engine = FolderEngine::new();
    let now = TimestampMs(0);
    let mut slack = conv("1", ServiceKind::Slack, "a", 0);
    slack.pinned = true;
    let got = ids(engine.classify(&view(&slack, &[], None), now));
    assert_eq!(got, [INBOX, IMPORTANT, WORK]);
    let tg = conv("2", ServiceKind::Telegram, "a", 0);
    assert_eq!(ids(engine.classify(&view(&tg, &[], None), now)), [INBOX]);
}

#[test]
fn family_folder_is_filled_by_the_user() {
    let mut engine = FolderEngine::new();
    let c = conv("1", ServiceKind::Telegram, "a", 0);
    let mom = [ContactId::new("mom")];
    let now = TimestampMs(0);
    assert!(!ids(engine.classify(&view(&c, &mom, None), now)).contains(&FAMILY.to_string()));
    let mut family = rule(
        "Семья",
        false,
        vec![RuleCondition::Contact {
            contact: "mom".into(),
        }],
    );
    family.id = Some(FolderId::new(FAMILY));
    engine.save_rule(family).unwrap();
    assert!(ids(engine.classify(&view(&c, &mom, None), now)).contains(&FAMILY.to_string()));
    assert!(!ids(engine.classify(&view(&c, &[], None), now)).contains(&FAMILY.to_string()));
}

#[test]
fn unanswered_for_more_than_a_day() {
    let engine = FolderEngine::new();
    let now = TimestampMs(10 * DAY);
    let waiting = conv("1", ServiceKind::Telegram, "a", 10 * DAY - DAY - 1);
    let fresh = conv("2", ServiceKind::Telegram, "a", 10 * DAY - DAY + 1);
    let answered = conv("3", ServiceKind::Telegram, "a", 0);
    let empty = conv("4", ServiceKind::Telegram, "a", 0);
    let has = |c: &Conversation, from_self| {
        ids(engine.classify(&view(c, &[], from_self), now)).contains(&UNANSWERED.to_string())
    };
    assert!(has(&waiting, Some(false)));
    assert!(!has(&fresh, Some(false)));
    assert!(!has(&answered, Some(true)));
    assert!(!has(&empty, None));
    let mut channel = conv("5", ServiceKind::Telegram, "a", 0);
    channel.kind = ConversationKind::Channel;
    assert!(!has(&channel, Some(false)));
}

#[test]
fn requests_live_only_in_requests() {
    let engine = FolderEngine::new();
    let mut c = conv("1", ServiceKind::Slack, "a", 0);
    c.is_request = true;
    c.pinned = true;
    assert_eq!(
        ids(engine.classify(&view(&c, &[], Some(false)), TimestampMs(10 * DAY))),
        [REQUESTS]
    );
}

#[test]
fn save_update_delete_and_errors() {
    let mut engine = FolderEngine::new();
    let f = engine
        .save_rule(rule("  Клиенты ", true, vec![RuleCondition::Unread]))
        .unwrap();
    assert_eq!(f.name, "Клиенты");
    let id = f.id.clone();

    let mut edited = f.rule.clone().unwrap();
    edited.name = "VIP".into();
    assert_eq!(engine.save_rule(edited).unwrap().name, "VIP");
    assert_eq!(
        engine
            .rules()
            .iter()
            .filter(|r| r.id.as_ref() == Some(&id))
            .count(),
        1
    );

    assert_eq!(
        engine.save_rule(rule(" ", true, vec![])),
        Err(FolderError::EmptyName)
    );
    let mut ghost = rule("x", true, vec![]);
    ghost.id = Some(FolderId::new("folder-999"));
    assert!(matches!(
        engine.save_rule(ghost),
        Err(FolderError::NotFound(_))
    ));
    let mut sys = rule("x", true, vec![]);
    sys.id = Some(FolderId::new(INBOX));
    assert!(matches!(
        engine.save_rule(sys),
        Err(FolderError::BuiltIn(_))
    ));
    assert!(matches!(
        engine.delete(&FolderId::new(WORK)),
        Err(FolderError::BuiltIn(_))
    ));

    engine.delete(&id).unwrap();
    assert!(matches!(engine.delete(&id), Err(FolderError::NotFound(_))));
}

#[test]
fn list_counts_unread_conversations_per_folder() {
    let engine = FolderEngine::new();
    let now = TimestampMs(0);
    let mut a = conv("1", ServiceKind::Slack, "a", 0);
    a.unread_count = 3;
    let mut b = conv("2", ServiceKind::Telegram, "a", 0);
    b.unread_count = 1;
    let mut req = conv("3", ServiceKind::Telegram, "a", 0);
    req.unread_count = 1;
    req.is_request = true;
    let quiet = conv("4", ServiceKind::Slack, "a", 0);
    let views = [
        view(&a, &[], None),
        view(&b, &[], None),
        view(&req, &[], None),
        view(&quiet, &[], None),
    ];
    let folders = engine.list(&views, now);
    let unread = |id: &str| {
        folders
            .iter()
            .find(|f| f.id.as_str() == id)
            .unwrap()
            .unread_count
    };
    assert_eq!(unread(INBOX), 2);
    assert_eq!(unread(REQUESTS), 1);
    assert_eq!(unread(WORK), 1);
    assert_eq!(unread(FAMILY), 0);
    let order: Vec<&str> = folders.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(
        order,
        [INBOX, REQUESTS, UNANSWERED, IMPORTANT, WORK, FAMILY]
    );
    assert!(folders[0].rule.is_none() && folders[4].rule.is_some());
}

#[test]
fn state_roundtrips() {
    let mut engine = FolderEngine::new();
    engine
        .save_rule(rule("A", true, vec![RuleCondition::Unread]))
        .unwrap();
    let json = serde_json::to_string(engine.state()).unwrap();
    let back = FolderEngine::from_state(serde_json::from_str(&json).unwrap());
    assert_eq!(back.rules(), engine.rules());
}

fn signals(known: bool, outgoing: bool, invite: bool) -> RequestSignals {
    RequestSignals {
        sender_known: known,
        has_outgoing: outgoing,
        is_invite: invite,
    }
}

#[test]
fn request_classification() {
    use ConversationKind::*;
    assert_eq!(
        classify_request(Direct, signals(false, false, false)),
        Some(RequestReason::UnknownSender)
    );
    assert_eq!(classify_request(Direct, signals(true, false, false)), None);
    assert_eq!(classify_request(Direct, signals(false, true, false)), None);
    assert_eq!(
        classify_request(Group, signals(false, false, true)),
        Some(RequestReason::GroupInvite)
    );
    assert_eq!(
        classify_request(Channel, signals(true, true, true)),
        Some(RequestReason::GroupInvite)
    );
    // A joined group is never a request, even if nobody is known.
    assert_eq!(classify_request(Group, signals(false, false, false)), None);
    // Email from strangers is normal mail.
    assert_eq!(
        classify_request(EmailThread, signals(false, false, true)),
        None
    );
}

#[test]
fn accepting_a_request_moves_it_to_the_inbox_for_good() {
    let mut book = RequestBook::new();
    let mut c = conv("stranger", ServiceKind::Telegram, "a", 0);
    let strange = signals(false, false, false);
    assert_eq!(
        book.apply(&mut c, strange),
        Some(RequestReason::UnknownSender)
    );
    assert!(c.is_request);
    assert_eq!(c.folders, [FolderId::new(REQUESTS)]);

    assert!(book.accept(&c.id));
    assert!(!book.accept(&c.id));
    assert_eq!(book.apply(&mut c, strange), None);
    assert!(!c.is_request);
    assert!(c.folders.is_empty());

    let engine = FolderEngine::new();
    engine.apply(&mut c, &[], Some(false), TimestampMs(0));
    assert_eq!(ids(c.folders.clone()), [INBOX]);
}

#[test]
fn contacts_of_matches_identities() {
    use most_types::Identity;
    let identity = |ext: &str| Identity {
        service: ServiceKind::Telegram,
        account: AccountId::new("a"),
        external_id: ext.into(),
        handle: None,
    };
    let contacts = vec![
        Contact {
            id: "c1".into(),
            display_name: "A".into(),
            avatar: None,
            identities: vec![identity("u1")],
        },
        Contact {
            id: "c2".into(),
            display_name: "B".into(),
            avatar: None,
            identities: vec![identity("u2")],
        },
    ];
    let got = contacts_of(&contacts, &AccountId::new("a"), &["u2"]);
    assert_eq!(got, [ContactId::new("c2")]);
}
