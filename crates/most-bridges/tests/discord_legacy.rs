//! Discord login against a mock of the legacy mautrix-discord provisioning API (`/v1`).
//!
//! Answers are shaped like `provisioning.go` of mautrix-discord v0.7.7.

use std::sync::{Arc, Mutex};

use axum::{
    Json, Router,
    extract::{
        Query, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use most_bridges::{BridgeConfig, BridgeConnector, networks};
use most_connector::{
    ConnectionState, Connector, ConnectorError, DisplayKind, FlowId, LoginInput, LoginStep,
};
use most_types::{AccountId, ServiceKind};
use serde_json::{Value, json};

const SECRET: &str = "s3cret";
const USER: &str = "@alice:example.org";

#[derive(Default)]
struct Seen {
    requests: Vec<String>,
    tokens: Vec<String>,
}

type Shared = Arc<Mutex<Seen>>;

fn authorized(headers: &HeaderMap, q: &std::collections::HashMap<String, String>) -> bool {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == format!("Bearer {SECRET}"))
        && q.get("user_id").map(String::as_str) == Some(USER)
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({"error": "Invalid auth token", "errcode": "M_UNKNOWN_TOKEN"})),
    )
        .into_response()
}

async fn ping(
    State(seen): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Response {
    if !authorized(&headers, &q) {
        return unauthorized();
    }
    seen.lock().unwrap().requests.push("ping".into());
    Json(json!({
        "discord": {"id": "777", "logged_in": true, "connected": true, "conn": {}},
        "mxid": USER,
        "management_room": "!m:example.org"
    }))
    .into_response()
}

async fn token_login(
    State(seen): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<std::collections::HashMap<String, String>>,
    Json(body): Json<Value>,
) -> Response {
    if !authorized(&headers, &q) {
        return unauthorized();
    }
    let token = body["token"].as_str().unwrap_or_default().to_owned();
    seen.lock().unwrap().tokens.push(token.clone());
    if token.ends_with("bad") {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "success": false,
                "error": "Failed to connect to Discord",
                "errcode": "FI.MAU.DISCORD.POST_LOGIN_CONNECTION_FAILED"
            })),
        )
            .into_response();
    }
    Json(json!({"success": true, "id": "777", "username": "ivan", "discriminator": "0"}))
        .into_response()
}

async fn logout(
    State(seen): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Response {
    if !authorized(&headers, &q) {
        return unauthorized();
    }
    seen.lock().unwrap().requests.push("logout".into());
    Json(json!({"success": true, "status": "Logged out successfully."})).into_response()
}

async fn qr(
    State(seen): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<std::collections::HashMap<String, String>>,
    ws: WebSocketUpgrade,
) -> Response {
    if !authorized(&headers, &q) {
        return unauthorized();
    }
    seen.lock().unwrap().requests.push("qr".into());
    ws.on_upgrade(|mut socket: WebSocket| async move {
        let send = |v: Value| Message::text(v.to_string());
        let _ = socket
            .send(send(
                json!({"code": "https://discord.com/ra/one", "timeout": 120}),
            ))
            .await;
        let _ = socket
            .send(send(
                json!({"code": "https://discord.com/ra/two", "timeout": 120}),
            ))
            .await;
        let _ = socket
            .send(send(json!({
                "success": true, "id": "777", "username": "ivan", "discriminator": "1234"
            })))
            .await;
    })
}

async fn spawn_bridge() -> (String, Shared) {
    let seen: Shared = Arc::default();
    let app = Router::new()
        .route("/_matrix/provision/v1/ping", get(ping))
        .route("/_matrix/provision/v1/login/token", post(token_login))
        .route("/_matrix/provision/v1/login/qr", get(qr))
        .route("/_matrix/provision/v1/logout", post(logout))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, seen)
}

fn connector(base: &str) -> BridgeConnector {
    BridgeConnector::new(BridgeConfig {
        service: ServiceKind::Discord,
        base_url: base.into(),
        provisioning_secret: SECRET.into(),
        matrix_user_id: USER.into(),
    })
    .unwrap()
}

fn input(token: &str) -> LoginInput {
    [("token".to_owned(), token.to_owned())].into()
}

#[test]
fn discord_offers_qr_user_and_bot_flows() {
    let ids: Vec<_> = networks::login_flows(ServiceKind::Discord)
        .unwrap()
        .into_iter()
        .map(|f| f.id.0)
        .collect();
    assert_eq!(ids, ["qr", "user", "bot"]);
    for tos in ["qr", "user"] {
        assert!(networks::flow_violates_tos(ServiceKind::Discord, tos));
    }
    assert!(!networks::flow_violates_tos(ServiceKind::Discord, "bot"));
}

#[tokio::test]
async fn token_login_as_user_sends_the_token_as_is() {
    let (base, seen) = spawn_bridge().await;
    let c = connector(&base);
    let session = c.start_login(&FlowId::new("user")).await.unwrap();
    let LoginStep::UserInput { fields } = &session.step else {
        panic!("expected a token field");
    };
    assert_eq!(fields[0].id, "token");
    let done = c
        .submit_step(&session.login, input("  abc.def  "))
        .await
        .unwrap();
    let LoginStep::Complete { account } = done else {
        panic!("login did not complete");
    };
    assert_eq!(account.id, AccountId::new("discord:777"));
    assert_eq!(account.label, "ivan");
    assert_eq!(seen.lock().unwrap().tokens, ["abc.def"]);
}

#[tokio::test]
async fn bot_login_adds_the_bot_prefix_once() {
    let (base, seen) = spawn_bridge().await;
    let c = connector(&base);
    for pasted in ["abc.def", "Bot abc.def"] {
        let session = c.start_login(&FlowId::new("bot")).await.unwrap();
        c.submit_step(&session.login, input(pasted)).await.unwrap();
    }
    assert_eq!(seen.lock().unwrap().tokens, ["Bot abc.def", "Bot abc.def"]);
}

#[tokio::test]
async fn bad_token_can_be_retried() {
    let (base, _) = spawn_bridge().await;
    let c = connector(&base);
    let session = c.start_login(&FlowId::new("user")).await.unwrap();
    let bad = c.submit_step(&session.login, input("xxbad")).await;
    assert_eq!(bad, Err(ConnectorError::BadCredentials));
    let ok = c.submit_step(&session.login, input("good")).await.unwrap();
    assert!(matches!(ok, LoginStep::Complete { .. }));
    // A finished login cannot be answered again.
    let again = c.submit_step(&session.login, input("good")).await;
    assert!(matches!(again, Err(ConnectorError::UnknownLogin { .. })));
}

#[tokio::test]
async fn empty_token_is_invalid_input_without_a_request() {
    let (base, seen) = spawn_bridge().await;
    let c = connector(&base);
    let session = c.start_login(&FlowId::new("user")).await.unwrap();
    let r = c.submit_step(&session.login, input("two words")).await;
    assert!(
        matches!(r, Err(ConnectorError::InvalidInput { .. })),
        "{r:?}"
    );
    assert!(seen.lock().unwrap().tokens.is_empty());
}

#[tokio::test]
async fn qr_login_renews_the_code_then_completes() {
    let (base, _) = spawn_bridge().await;
    let c = connector(&base);
    let session = c.start_login(&FlowId::new("qr")).await.unwrap();
    assert_eq!(
        session.step,
        LoginStep::DisplayAndWait {
            kind: DisplayKind::Qr,
            data: "https://discord.com/ra/one".into()
        }
    );
    // The QR code was renewed.
    let second = c
        .submit_step(&session.login, LoginInput::new())
        .await
        .unwrap();
    assert_eq!(
        second,
        LoginStep::DisplayAndWait {
            kind: DisplayKind::Qr,
            data: "https://discord.com/ra/two".into()
        }
    );
    let done = c
        .submit_step(&session.login, LoginInput::new())
        .await
        .unwrap();
    let LoginStep::Complete { account } = done else {
        panic!("login did not complete");
    };
    assert_eq!(account.id, AccountId::new("discord:777"));
    // A non-zero discriminator is part of the label.
    assert_eq!(account.label, "ivan#1234");
}

#[tokio::test]
async fn state_comes_from_ping_and_disconnect_logs_out() {
    let (base, seen) = spawn_bridge().await;
    let c = connector(&base);
    assert_eq!(
        c.state(&AccountId::new("discord:777")).await,
        Some(ConnectionState::Connected)
    );
    // Another Discord id is not this bridge's login.
    assert_eq!(c.state(&AccountId::new("discord:1")).await, None);
    c.disconnect(&AccountId::new("discord:777")).await.unwrap();
    assert_eq!(seen.lock().unwrap().requests, ["ping", "ping", "logout"]);
    assert!(c.check_flows().await.unwrap().is_empty());
}

#[tokio::test]
async fn wrong_secret_is_an_internal_error() {
    let (base, _) = spawn_bridge().await;
    let c = BridgeConnector::new(BridgeConfig {
        service: ServiceKind::Discord,
        base_url: base,
        provisioning_secret: "nope".into(),
        matrix_user_id: USER.into(),
    })
    .unwrap();
    let r = c.start_login(&FlowId::new("qr")).await;
    assert!(matches!(r, Err(ConnectorError::Internal { .. })), "{r:?}");
    let session = c.start_login(&FlowId::new("user")).await.unwrap();
    let r = c.submit_step(&session.login, input("abc")).await;
    assert!(matches!(r, Err(ConnectorError::Internal { .. })), "{r:?}");
}
