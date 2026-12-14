//! Tests on recorded provisioning API answers (JSON fixtures, no real accounts).

use std::sync::{Arc, Mutex};

use axum::{
    Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use most_bridges::{BridgeConfig, BridgeConnector, networks, wire};
use most_connector::{
    ConnectionState, Connector, ConnectorError, DisplayKind, FieldKind, FlowId, LoginInput,
    LoginStep,
};
use most_types::{AccountId, ServiceKind};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn step(name: &str) -> wire::WireStep {
    serde_json::from_str(&fixture(name)).unwrap()
}

// ---- translation of steps ----

#[test]
fn user_input_phone() {
    let wire::Translated::Step(LoginStep::UserInput { fields }, r) =
        wire::translate_step(&step("step_user_input_phone")).unwrap()
    else {
        panic!("not a user input");
    };
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].id, "phone");
    assert_eq!(fields[0].label, "Phone number");
    assert_eq!(fields[0].kind, FieldKind::Phone);
    assert_eq!(r.step_type, "user_input");
    assert_eq!(r.step_id, "fi.mau.telegram.enter_phone");
}

#[test]
fn user_input_field_kinds() {
    let wire::Translated::Step(LoginStep::UserInput { fields }, _) =
        wire::translate_step(&step("step_user_input_password")).unwrap()
    else {
        panic!("not a user input");
    };
    let kinds: Vec<_> = fields.iter().map(|f| f.kind).collect();
    assert_eq!(
        kinds,
        [
            FieldKind::Password,
            FieldKind::Code,
            FieldKind::Text,
            FieldKind::Email
        ]
    );
    // An empty name falls back to the id.
    assert_eq!(fields[2].label, "nick");
}

#[test]
fn cookies_become_web_login() {
    let wire::Translated::Step(LoginStep::WebLogin { url }, r) =
        wire::translate_step(&step("step_cookies")).unwrap()
    else {
        panic!("not a web login");
    };
    assert_eq!(url, "https://app.slack.com/");
    assert_eq!(r.step_type, "cookies");
}

#[test]
fn display_and_wait_variants() {
    let show = |name| match wire::translate_step(&step(name)).unwrap() {
        wire::Translated::Step(LoginStep::DisplayAndWait { kind, data }, _) => (kind, data),
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(
        show("step_display_qr"),
        (DisplayKind::Qr, "2@AbCdEf,GhIj,KlMn".into())
    );
    assert_eq!(
        show("step_display_code"),
        (DisplayKind::Code, "ABCD-1234".into())
    );
    // "nothing" shows the instructions.
    assert_eq!(
        show("step_display_nothing"),
        (
            DisplayKind::Code,
            "Approve the login in the Discord app".into()
        )
    );
}

#[test]
fn complete_uses_name_then_falls_back_to_id() {
    let wire::Translated::Complete { login_id, label } =
        wire::translate_step(&step("step_complete")).unwrap()
    else {
        panic!("not complete");
    };
    assert_eq!(
        (login_id.as_str(), label.as_str()),
        ("1234567", "Ivan Petrov")
    );
    let wire::Translated::Complete { login_id, label } =
        wire::translate_step(&step("step_complete_no_name")).unwrap()
    else {
        panic!("not complete");
    };
    assert_eq!((login_id.as_str(), label.as_str()), ("42", "42"));
}

#[test]
fn bad_steps_are_errors() {
    assert_eq!(
        wire::translate_step(&step("step_unknown_type")),
        Err(wire::TranslateError::UnknownType("hologram".into()))
    );
    assert!(matches!(
        wire::translate_step(&step("step_missing_payload")),
        Err(wire::TranslateError::MissingPayload(_))
    ));
}

// ---- translation of states ----

#[test]
fn every_bridge_state_maps_to_a_standard_state() {
    let who: wire::WireWhoami = serde_json::from_str(&fixture("whoami")).unwrap();
    let got: Vec<_> = who
        .logins
        .iter()
        .map(|l| wire::connection_state(&l.state.state_event))
        .collect();
    use ConnectionState::*;
    assert_eq!(
        got,
        [
            Connected,
            Connecting,
            Backfilling,
            TransientDisconnect,
            BadCredentials,
            BadCredentials,
            UnknownError,
            UnknownError
        ]
    );
}

// ---- networks ----

#[test]
fn four_networks_have_flows_and_capabilities() {
    for s in [
        ServiceKind::Telegram,
        ServiceKind::WhatsApp,
        ServiceKind::Discord,
        ServiceKind::Slack,
    ] {
        assert!(!networks::login_flows(s).unwrap().is_empty(), "{s:?}");
        assert!(networks::capabilities(s).unwrap().reactions, "{s:?}");
        assert!(
            networks::flow_warnings(s, "qr").contains(&networks::warning::E2E_BRIDGE_SEES_TEXT),
            "{s:?}"
        );
    }
    assert!(networks::login_flows(ServiceKind::Signal).is_none());
}

#[test]
fn email_has_flows_without_the_e2e_warning() {
    let ids: Vec<_> = networks::login_flows(ServiceKind::Email)
        .unwrap()
        .into_iter()
        .map(|f| f.id.0)
        .collect();
    assert_eq!(ids[0], networks::email::APP_PASSWORD);
    assert!(networks::flow_warnings(ServiceKind::Email, networks::email::APP_PASSWORD).is_empty());
    assert!(networks::capabilities(ServiceKind::Email).unwrap().replies);
}

#[test]
fn discord_has_bot_and_user_modes_with_tos_flag() {
    assert!(networks::flow_violates_tos(
        ServiceKind::Discord,
        networks::discord::USER
    ));
    assert!(!networks::flow_violates_tos(
        ServiceKind::Discord,
        networks::discord::BOT
    ));
    assert!(
        networks::flow_warnings(ServiceKind::Discord, networks::discord::USER)
            .contains(&networks::warning::DISCORD_USER_TOS)
    );
    assert!(
        networks::flow_warnings(ServiceKind::WhatsApp, "qr")
            .contains(&networks::warning::WHATSAPP_UNOFFICIAL)
    );
}

#[test]
fn unsupported_service_is_rejected() {
    let r = BridgeConnector::new(config(ServiceKind::Signal, "http://x"));
    assert!(r.is_err());
}

#[test]
fn config_debug_hides_the_secret() {
    let dbg = format!("{:?}", config(ServiceKind::Telegram, "http://x"));
    assert!(!dbg.contains("s3cret"));
}

#[test]
fn no_mautrix_code_is_linked() {
    // Only the HTTP contract is used: no dependency whose name mentions mautrix or mau.
    let manifest =
        std::fs::read_to_string(format!("{}/Cargo.toml", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut in_deps = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_deps = line.contains("dependencies");
        } else if in_deps {
            let name = line.split(['=', ' ']).next().unwrap_or("").to_lowercase();
            assert!(!name.contains("mau"), "dependency {name}");
        }
    }
}

// ---- end to end against a fake bridge serving the fixtures ----

#[derive(Default)]
struct Seen {
    requests: Vec<String>,
    bodies: Vec<String>,
}

type Shared = Arc<Mutex<Seen>>;

fn config(service: ServiceKind, base: &str) -> BridgeConfig {
    BridgeConfig {
        service,
        base_url: base.into(),
        provisioning_secret: "s3cret".into(),
        matrix_user_id: "@alice:example.org".into(),
    }
}

fn json(body: String) -> Response {
    ([("content-type", "application/json")], body).into_response()
}

fn authorized(headers: &HeaderMap, q: &std::collections::HashMap<String, String>) -> bool {
    headers.get("authorization").and_then(|v| v.to_str().ok()) == Some("Bearer s3cret")
        && q.get("user_id").map(String::as_str) == Some("@alice:example.org")
}

async fn spawn_bridge() -> (String, Shared) {
    use std::collections::HashMap;
    let seen: Shared = Arc::default();
    let app = Router::new()
        .route(
            "/_matrix/provision/v3/login/flows",
            get(
                |State(s): State<Shared>,
                 h: HeaderMap,
                 Query(q): Query<HashMap<String, String>>| async move {
                    if !authorized(&h, &q) {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    s.lock().unwrap().requests.push("flows".into());
                    json(fixture("flows"))
                },
            ),
        )
        .route(
            "/_matrix/provision/v3/login/start/{flow}",
            post(
                |State(s): State<Shared>,
                 h: HeaderMap,
                 Query(q): Query<HashMap<String, String>>,
                 Path(flow): Path<String>| async move {
                    if !authorized(&h, &q) {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    s.lock().unwrap().requests.push(format!("start {flow}"));
                    json(fixture("step_user_input_phone"))
                },
            ),
        )
        .route(
            "/_matrix/provision/v3/login/step/{login}/{step}/{kind}",
            post(
                |State(s): State<Shared>,
                 h: HeaderMap,
                 Query(q): Query<HashMap<String, String>>,
                 Path((login, step, kind)): Path<(String, String, String)>,
                 body: String| async move {
                    if !authorized(&h, &q) {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    {
                        let mut g = s.lock().unwrap();
                        g.requests.push(format!("step {login} {step} {kind}"));
                        g.bodies.push(body.clone());
                    }
                    match step.as_str() {
                        "fi.mau.telegram.enter_phone" => json(fixture("step_user_input_password")),
                        "fi.mau.telegram.2fa" if body.contains("wrong") => (
                            StatusCode::BAD_REQUEST,
                            r#"{"errcode":"FI.MAU.BAD_CREDENTIALS","error":"Invalid password"}"#,
                        )
                            .into_response(),
                        "fi.mau.telegram.2fa" => json(fixture("step_complete")),
                        _ => (
                            StatusCode::NOT_FOUND,
                            r#"{"errcode":"M_NOT_FOUND","error":"no such login process"}"#,
                        )
                            .into_response(),
                    }
                },
            ),
        )
        .route(
            "/_matrix/provision/v3/logout/{login}",
            post(
                |State(s): State<Shared>,
                 h: HeaderMap,
                 Query(q): Query<HashMap<String, String>>,
                 Path(login): Path<String>| async move {
                    if !authorized(&h, &q) {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    s.lock().unwrap().requests.push(format!("logout {login}"));
                    json("{}".into())
                },
            ),
        )
        .route(
            "/_matrix/provision/v3/contacts",
            get(
                |State(s): State<Shared>,
                 h: HeaderMap,
                 Query(q): Query<HashMap<String, String>>| async move {
                    if !authorized(&h, &q) {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    s.lock()
                        .unwrap()
                        .requests
                        .push(format!("contacts {}", q.get("login_id").cloned().unwrap_or_default()));
                    if q.get("login_id").map(String::as_str) == Some("nolist") {
                        return (
                            StatusCode::NOT_FOUND,
                            r#"{"errcode":"M_UNRECOGNIZED","error":"This bridge does not support listing contacts"}"#,
                        )
                            .into_response();
                    }
                    json(fixture("contacts"))
                },
            ),
        )
        .route(
            "/_matrix/provision/v3/whoami",
            get(
                |h: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
                    if !authorized(&h, &q) {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    json(fixture("whoami"))
                },
            ),
        )
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), seen)
}

fn input(pairs: &[(&str, &str)]) -> LoginInput {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[tokio::test]
async fn telegram_login_through_the_wizard_contract() {
    let (base, seen) = spawn_bridge().await;
    let c = BridgeConnector::new(config(ServiceKind::Telegram, &base)).unwrap();

    let session = c.start_login(&FlowId::new("phone")).await.unwrap();
    assert!(matches!(session.step, LoginStep::UserInput { .. }));

    let step = c
        .submit_step(&session.login, input(&[("phone", "+79990001122")]))
        .await
        .unwrap();
    assert!(matches!(step, LoginStep::UserInput { .. }));

    let step = c
        .submit_step(&session.login, input(&[("password", "pw")]))
        .await
        .unwrap();
    let LoginStep::Complete { account } = step else {
        panic!("login did not complete");
    };
    assert_eq!(account.id, AccountId::new("telegram:1234567"));
    assert_eq!(account.service, ServiceKind::Telegram);
    assert_eq!(account.label, "Ivan Petrov");

    // The finished login cannot be answered again.
    let again = c.submit_step(&session.login, input(&[])).await;
    assert!(matches!(again, Err(ConnectorError::UnknownLogin { .. })));

    let g = seen.lock().unwrap();
    assert_eq!(g.requests[0], "start phone");
    assert_eq!(
        g.requests[1],
        "step proc-1 fi.mau.telegram.enter_phone user_input"
    );
    assert_eq!(g.bodies[0], r#"{"phone":"+79990001122"}"#);
}

#[tokio::test]
async fn wrong_password_is_bad_credentials_and_can_be_retried() {
    let (base, _) = spawn_bridge().await;
    let c = BridgeConnector::new(config(ServiceKind::Telegram, &base)).unwrap();
    let session = c.start_login(&FlowId::new("phone")).await.unwrap();
    c.submit_step(&session.login, input(&[("phone", "+7")]))
        .await
        .unwrap();
    let bad = c
        .submit_step(&session.login, input(&[("password", "wrong")]))
        .await;
    assert_eq!(bad, Err(ConnectorError::BadCredentials));
    let ok = c
        .submit_step(&session.login, input(&[("password", "good")]))
        .await
        .unwrap();
    assert!(matches!(ok, LoginStep::Complete { .. }));
}

#[tokio::test]
async fn unknown_flow_is_rejected_without_a_request() {
    let (base, seen) = spawn_bridge().await;
    let c = BridgeConnector::new(config(ServiceKind::Telegram, &base)).unwrap();
    let r = c.start_login(&FlowId::new("hologram")).await;
    assert!(matches!(r, Err(ConnectorError::UnknownFlow { .. })));
    assert!(seen.lock().unwrap().requests.is_empty());
}

#[tokio::test]
async fn states_come_from_whoami() {
    let (base, _) = spawn_bridge().await;
    let c = BridgeConnector::new(config(ServiceKind::Telegram, &base)).unwrap();
    assert_eq!(
        c.state(&AccountId::new("telegram:1")).await,
        Some(ConnectionState::Connected)
    );
    assert_eq!(
        c.state(&AccountId::new("telegram:5")).await,
        Some(ConnectionState::BadCredentials)
    );
    assert_eq!(c.state(&AccountId::new("telegram:99")).await, None);
    // An account of another service is not ours.
    assert_eq!(c.state(&AccountId::new("slack:1")).await, None);
}

#[tokio::test]
async fn disconnect_calls_logout() {
    let (base, seen) = spawn_bridge().await;
    let c = BridgeConnector::new(config(ServiceKind::Telegram, &base)).unwrap();
    c.disconnect(&AccountId::new("telegram:1234567"))
        .await
        .unwrap();
    assert_eq!(seen.lock().unwrap().requests, ["logout 1234567"]);
    let r = c.disconnect(&AccountId::new("whatsapp:1")).await;
    assert!(matches!(r, Err(ConnectorError::UnknownAccount { .. })));
}

#[tokio::test]
async fn wrong_secret_is_an_internal_error_not_bad_credentials() {
    let (base, _) = spawn_bridge().await;
    let mut cfg = config(ServiceKind::Telegram, &base);
    cfg.provisioning_secret = "nope".into();
    let c = BridgeConnector::new(cfg).unwrap();
    let r = c.start_login(&FlowId::new("qr")).await;
    assert!(matches!(r, Err(ConnectorError::Internal { .. })), "{r:?}");
}

#[tokio::test]
async fn unreachable_bridge_is_a_network_error() {
    let c = BridgeConnector::new(config(ServiceKind::Telegram, "http://127.0.0.1:1")).unwrap();
    let r = c.start_login(&FlowId::new("qr")).await;
    assert!(matches!(r, Err(ConnectorError::Network { .. })), "{r:?}");
}

#[tokio::test]
async fn check_flows_reports_missing_ones() {
    let (base, _) = spawn_bridge().await;
    let c = BridgeConnector::new(config(ServiceKind::Telegram, &base)).unwrap();
    // The fixture bridge offers qr and phone, Most expects the same.
    assert!(c.check_flows().await.unwrap().is_empty());
    // Slack offers `token` and `email` in Most, the fixture bridge only lists two other flows.
    let s = BridgeConnector::new(config(ServiceKind::Slack, &base)).unwrap();
    assert_eq!(s.check_flows().await.unwrap().len(), 2);
}

/// Flow ids of the pinned bridge versions, read from their sources (login.go and friends).
/// If a bridge update changes them, this table and `networks::login_flows` change together.
#[test]
fn flow_ids_exist_in_the_pinned_bridges() {
    let pinned: [(ServiceKind, &[&str]); 3] = [
        (
            ServiceKind::Telegram,
            &["phone", "qr", "bot", "manual"], // mautrix-telegram v0.2611.0
        ),
        (ServiceKind::WhatsApp, &["qr", "phone"]), // mautrix-whatsapp v0.2611.0
        (ServiceKind::Slack, &["email", "token", "app"]), // mautrix-slack v0.2611.0
    ];
    for (service, ids) in pinned {
        for flow in networks::login_flows(service).unwrap() {
            assert!(
                ids.contains(&flow.id.0.as_str()),
                "{service:?} {}",
                flow.id.0
            );
        }
    }
}

#[tokio::test]
async fn contacts_are_imported_with_phones_and_usernames() {
    let (base, seen) = spawn_bridge().await;
    let c = BridgeConnector::new(config(ServiceKind::WhatsApp, &base)).unwrap();
    let list = c
        .contacts(&AccountId::new("whatsapp:1234"))
        .await
        .unwrap()
        .expect("whatsapp lists contacts");
    // The entry without an id is dropped.
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].display_name, "Анна Иванова");
    assert_eq!(list[0].phone.as_deref(), Some("+79123456789"));
    // No name: falls back to the phone, the @ of the username is dropped.
    assert_eq!(list[1].display_name, "+79001112233");
    assert_eq!(list[1].username.as_deref(), Some("petr_s"));
    assert_eq!(seen.lock().unwrap().requests[0], "contacts 1234");
}

#[tokio::test]
async fn network_without_contact_list_is_not_an_error() {
    let (base, _) = spawn_bridge().await;
    let c = BridgeConnector::new(config(ServiceKind::Slack, &base)).unwrap();
    let got = c.contacts(&AccountId::new("slack:nolist")).await.unwrap();
    assert_eq!(got, None);
    let wrong = c.contacts(&AccountId::new("telegram:1")).await;
    assert!(matches!(wrong, Err(ConnectorError::UnknownAccount { .. })));
}
