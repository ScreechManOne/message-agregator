//! Integration tests on a real PostgreSQL (`DATABASE_URL`), one fresh database per test.
//! No real messenger is involved: connectors are mocks.

use std::sync::Arc;

use argon2::Params;
use async_trait::async_trait;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use most_analytics::pg::PgEventSink;
use most_analytics::{EventKind, MemorySink};
use most_api::crypto::TokenCipher;
use most_api::{AppState, Connectors, connections, router};
use most_connector::{
    AccountId, Capabilities, ConnectedAccount, ConnectionState, Connector, ConnectorError, FlowId,
    LoginFlow, LoginId, LoginInput, LoginSession, LoginStep, MockConnector, ServiceKind,
};
use most_types::{TimestampMs, UserId};
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use tower::ServiceExt;

/// A connector whose only flow is a web login that completes on the first `submit_step`.
#[derive(Debug)]
struct WebConnector;

#[async_trait]
impl Connector for WebConnector {
    fn service(&self) -> ServiceKind {
        ServiceKind::Discord
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn login_flows(&self) -> Vec<LoginFlow> {
        vec![LoginFlow {
            id: FlowId::new("web"),
            name: "Browser".into(),
            description: "Log in on the service page".into(),
        }]
    }
    async fn start_login(&self, flow: &FlowId) -> Result<LoginSession, ConnectorError> {
        if flow.0 != "web" {
            return Err(ConnectorError::UnknownFlow {
                flow: flow.0.clone(),
            });
        }
        Ok(LoginSession {
            login: LoginId::new("web-login-1"),
            step: LoginStep::WebLogin {
                url: "https://example.test/login".into(),
            },
        })
    }
    async fn submit_step(
        &self,
        _login: &LoginId,
        _input: LoginInput,
    ) -> Result<LoginStep, ConnectorError> {
        Ok(LoginStep::Complete {
            account: ConnectedAccount {
                id: AccountId::new("discord-1"),
                service: ServiceKind::Discord,
                label: "SecretNick#0001".into(),
                state: ConnectionState::Connected,
                connected_at: TimestampMs::now(),
            },
        })
    }
    async fn state(&self, _account: &AccountId) -> Option<ConnectionState> {
        None
    }
    async fn disconnect(&self, _account: &AccountId) -> Result<(), ConnectorError> {
        Ok(())
    }
}

struct App {
    router: Router,
    pool: PgPool,
    memory: Arc<MemorySink>,
    telegram: Arc<MockConnector>,
}

fn app(pool: PgPool) -> App {
    let memory = Arc::new(MemorySink::default());
    let telegram = Arc::new(MockConnector::new(ServiceKind::Telegram));
    let mut connectors = Connectors::new();
    connectors
        .register(telegram.clone())
        .register(Arc::new(MockConnector::new(ServiceKind::Email)))
        .register(Arc::new(MockConnector::new(ServiceKind::Slack)))
        .register(Arc::new(WebConnector));
    let state = AppState::new(
        pool.clone(),
        memory.clone(),
        connectors,
        TokenCipher::new(&[9u8; 32]),
    )
    .with_argon2_params(Params::new(8, 1, 1, None).unwrap());
    App {
        router: router(state),
        pool,
        memory,
        telegram,
    }
}

impl App {
    async fn call(
        &self,
        method: &str,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri);
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let res = self.router.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        let json = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
        };
        (status, json)
    }

    async fn register(&self, email: &str) -> (String, String) {
        let (status, body) = self
            .call(
                "POST",
                "/v1/auth/register",
                None,
                Some(json!({"email": email, "password": "correct horse", "device_name": "laptop"})),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        (
            body["token"].as_str().unwrap().to_owned(),
            body["user"]["id"].as_str().unwrap().to_owned(),
        )
    }

    async fn set_plan(&self, user: &str, plan: &str) {
        sqlx::query("update users set plan = $2 where id = $1")
            .bind(user)
            .bind(plan)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    /// Runs the `password` flow of a mock service to the end and returns the account id.
    async fn connect_password(&self, token: &str, service: &str) -> String {
        let (status, body) = self
            .call(
                "POST",
                "/v1/connections/logins",
                Some(token),
                Some(json!({"service": service, "flow": "password"})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["step"]["type"], "user_input");
        let login = body["login"].as_str().unwrap();
        let (status, step) = self
            .call(
                "POST",
                &format!("/v1/connections/logins/{login}/steps"),
                Some(token),
                Some(json!({"input": {"login": "me@example.test", "password": "pw"}})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{step}");
        assert_eq!(step["type"], "complete");
        step["account"]["id"].as_str().unwrap().to_owned()
    }
}

// ---- accounts and sessions -------------------------------------------------------------

#[sqlx::test]
async fn health_is_open(pool: PgPool) {
    let (status, _) = app(pool).call("GET", "/health", None, None).await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test]
async fn register_then_login(pool: PgPool) {
    let app = app(pool);
    let (token, user_id) = app.register("Anna@Example.test").await;

    let (status, me) = app.call("GET", "/v1/me", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["email"], "anna@example.test");
    assert_eq!(me["plan"], "free");
    assert_eq!(me["id"], user_id);

    let (status, body) = app
        .call(
            "POST",
            "/v1/auth/login",
            None,
            Some(json!({"email": " ANNA@example.test ", "password": "correct horse", "device_name": "phone"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let second = body["token"].as_str().unwrap();
    assert_ne!(second, token);

    // The password is stored as an Argon2id hash, the token only as a hash.
    let row = sqlx::query("select password_hash from users")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    let hash: String = row.get("password_hash");
    assert!(hash.starts_with("$argon2id$"), "{hash}");
    let leaked: i64 =
        sqlx::query("select count(*) c from sessions where token_hash = convert_to($1, 'UTF8')")
            .bind(second)
            .fetch_one(&app.pool)
            .await
            .unwrap()
            .get("c");
    assert_eq!(leaked, 0);
}

#[sqlx::test]
async fn too_many_wrong_passwords_block_the_login(pool: PgPool) {
    let app = app(pool);
    app.register("lock@example.test").await;
    let login = |password: &'static str| {
        app.call(
            "POST",
            "/v1/auth/login",
            None,
            Some(json!({"email": "lock@example.test", "password": password})),
        )
    };
    for _ in 0..8 {
        assert_eq!(login("wrong password").await.0, StatusCode::UNAUTHORIZED);
    }
    // Even the right password waits once the limit is reached.
    let (status, body) = login("correct horse").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["error"]["code"], "too_many_requests");
}

#[sqlx::test]
async fn bridges_are_made_per_user(pool: PgPool) {
    #[derive(Debug)]
    struct Hub(std::sync::Mutex<Vec<String>>);
    impl most_api::matrix::UserConnectors for Hub {
        fn services(&self) -> Vec<ServiceKind> {
            vec![ServiceKind::Discord]
        }
        fn connector(&self, email: &str, service: ServiceKind) -> Option<Arc<dyn Connector>> {
            self.0.lock().unwrap().push(email.to_owned());
            (service == ServiceKind::Discord).then(|| Arc::new(WebConnector) as Arc<dyn Connector>)
        }
    }
    let hub = Arc::new(Hub(Default::default()));
    let state = AppState::new(
        pool,
        Arc::new(MemorySink::default()),
        Connectors::new(),
        TokenCipher::new(&[9u8; 32]),
    )
    .with_argon2_params(Params::new(8, 1, 1, None).unwrap())
    .with_user_connectors(hub.clone());
    let router = router(state);
    let call = |method: &'static str, uri: &'static str, token: Option<String>, body: Value| {
        let router = router.clone();
        async move {
            let mut req = Request::builder().method(method).uri(uri);
            if let Some(t) = token {
                req = req.header("authorization", format!("Bearer {t}"));
            }
            let res = router
                .oneshot(
                    req.header("content-type", "application/json")
                        .body(Body::from(body.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = res.status();
            let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
            (
                status,
                serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
            )
        }
    };
    let (_, grant) = call(
        "POST",
        "/v1/auth/register",
        None,
        json!({"email": "bridge@example.test", "password": "correct horse"}),
    )
    .await;
    let token = grant["token"].as_str().unwrap().to_owned();
    let (status, services) = call("GET", "/v1/services", Some(token), Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(services[0]["service"], "discord");
    assert_eq!(
        hub.0.lock().unwrap().first().unwrap(),
        "bridge@example.test"
    );
}

#[sqlx::test]
async fn wrong_password_and_unknown_email_look_the_same(pool: PgPool) {
    let app = app(pool);
    app.register("anna@example.test").await;
    let wrong = app
        .call(
            "POST",
            "/v1/auth/login",
            None,
            Some(json!({"email": "anna@example.test", "password": "not the password"})),
        )
        .await;
    let unknown = app
        .call(
            "POST",
            "/v1/auth/login",
            None,
            Some(json!({"email": "nobody@example.test", "password": "not the password"})),
        )
        .await;
    assert_eq!(wrong.0, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong, unknown);
    assert_eq!(wrong.1["error"]["code"], "invalid_credentials");
}

#[sqlx::test]
async fn registration_is_validated(pool: PgPool) {
    let app = app(pool);
    app.register("anna@example.test").await;
    for (email, password, status, code) in [
        (
            "anna@example.test",
            "correct horse",
            StatusCode::CONFLICT,
            "email_taken",
        ),
        (
            "ANNA@EXAMPLE.TEST",
            "correct horse",
            StatusCode::CONFLICT,
            "email_taken",
        ),
        (
            "not-an-email",
            "correct horse",
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_request",
        ),
        (
            "bob@example.test",
            "short",
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_request",
        ),
    ] {
        let (s, body) = app
            .call(
                "POST",
                "/v1/auth/register",
                None,
                Some(json!({"email": email, "password": password})),
            )
            .await;
        assert_eq!(s, status, "{email}");
        assert_eq!(body["error"]["code"], code, "{email}");
    }
}

#[sqlx::test]
async fn protected_routes_need_a_valid_token(pool: PgPool) {
    let app = app(pool);
    for token in [None, Some("garbage")] {
        let (status, body) = app.call("GET", "/v1/me", token, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"]["code"], "unauthorized");
    }
}

#[sqlx::test]
async fn logout_ends_the_session(pool: PgPool) {
    let app = app(pool);
    let (token, _) = app.register("anna@example.test").await;
    let (status, _) = app
        .call("POST", "/v1/auth/logout", Some(&token), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app.call("GET", "/v1/me", Some(&token), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn devices_can_be_listed_and_signed_out(pool: PgPool) {
    let app = app(pool);
    let (laptop, _) = app.register("anna@example.test").await;
    let (_, body) = app
        .call(
            "POST",
            "/v1/auth/login",
            None,
            Some(json!({"email": "anna@example.test", "password": "correct horse", "device_name": "phone"})),
        )
        .await;
    let phone = body["token"].as_str().unwrap().to_owned();
    let phone_session = body["session_id"].as_str().unwrap().to_owned();

    let (_, list) = app.call("GET", "/v1/sessions", Some(&laptop), None).await;
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["device_name"], "laptop");
    assert_eq!(list[0]["current"], true);
    assert_eq!(list[1]["current"], false);

    let (status, _) = app
        .call(
            "DELETE",
            &format!("/v1/sessions/{phone_session}"),
            Some(&laptop),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app.call("GET", "/v1/me", Some(&phone), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = app.call("GET", "/v1/me", Some(&laptop), None).await;
    assert_eq!(status, StatusCode::OK);
    // Already ended: gone.
    let (status, _) = app
        .call(
            "DELETE",
            &format!("/v1/sessions/{phone_session}"),
            Some(&laptop),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn one_user_cannot_end_the_session_of_another(pool: PgPool) {
    let app = app(pool);
    let (anna, _) = app.register("anna@example.test").await;
    let (bob, _) = app.register("bob@example.test").await;
    let (_, list) = app.call("GET", "/v1/sessions", Some(&anna), None).await;
    let id = list[0]["id"].as_str().unwrap();
    let (status, _) = app
        .call("DELETE", &format!("/v1/sessions/{id}"), Some(&bob), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app.call("GET", "/v1/me", Some(&anna), None).await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test]
async fn expired_sessions_are_rejected(pool: PgPool) {
    let app = app(pool);
    let (token, _) = app.register("anna@example.test").await;
    sqlx::query("update sessions set expires_at_ms = 1")
        .execute(&app.pool)
        .await
        .unwrap();
    let (status, _) = app.call("GET", "/v1/me", Some(&token), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

// ---- connections -----------------------------------------------------------------------

#[sqlx::test]
async fn services_show_plan_access(pool: PgPool) {
    let app = app(pool);
    let (token, _) = app.register("anna@example.test").await;
    let (status, body) = app.call("GET", "/v1/services", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    let services = body.as_array().unwrap();
    let allowed = |name: &str| {
        services
            .iter()
            .find(|s| s["service"] == name)
            .unwrap_or_else(|| panic!("{name} missing"))["allowed"]
            .as_bool()
            .unwrap()
    };
    assert!(allowed("telegram"));
    assert!(allowed("email"));
    assert!(!allowed("slack"));
    assert_eq!(services[0]["login_flows"][0]["id"], "password");
}

#[sqlx::test]
async fn connect_with_user_input_flow(pool: PgPool) {
    let app = app(pool);
    let (token, user) = app.register("anna@example.test").await;
    let account = app.connect_password(&token, "telegram").await;

    let (_, list) = app.call("GET", "/v1/connections", Some(&token), None).await;
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["id"], account);
    assert_eq!(list[0]["service"], "telegram");
    assert_eq!(list[0]["state"], "CONNECTED");

    let events = app.memory.events();
    assert_eq!(app.memory.kinds(), [EventKind::AccountConnected]);
    assert_eq!(events[0].service, Some(ServiceKind::Telegram));
    assert_eq!(events[0].account, Some(AccountId::new(account)));
    assert_eq!(events[0].actor, Some(UserId::new(user)));
    // Metadata only: neither the label nor the typed login or password is in the event.
    let dump = serde_json::to_string(&events).unwrap();
    assert!(
        !dump.contains("me@example.test") && !dump.contains("\"pw\""),
        "{dump}"
    );
}

#[sqlx::test]
async fn connect_with_qr_flow(pool: PgPool) {
    let app = app(pool);
    let (token, _) = app.register("anna@example.test").await;
    let (status, body) = app
        .call(
            "POST",
            "/v1/connections/logins",
            Some(&token),
            Some(json!({"service": "telegram", "flow": "qr"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["step"]["type"], "display_and_wait");
    assert_eq!(body["step"]["kind"], "qr");
    let login = body["login"].as_str().unwrap();
    let (status, step) = app
        .call(
            "POST",
            &format!("/v1/connections/logins/{login}/steps"),
            Some(&token),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(step["type"], "complete");
    assert_eq!(app.memory.kinds(), [EventKind::AccountConnected]);
}

#[sqlx::test]
async fn connect_with_web_flow(pool: PgPool) {
    let app = app(pool);
    let (token, _) = app.register("anna@example.test").await;
    let (_, body) = app
        .call(
            "POST",
            "/v1/connections/logins",
            Some(&token),
            Some(json!({"service": "discord", "flow": "web"})),
        )
        .await;
    assert_eq!(body["step"]["type"], "web_login");
    assert_eq!(body["step"]["url"], "https://example.test/login");
    let login = body["login"].as_str().unwrap();
    let (_, step) = app
        .call(
            "POST",
            &format!("/v1/connections/logins/{login}/steps"),
            Some(&token),
            Some(json!({})),
        )
        .await;
    assert_eq!(step["type"], "complete");
    // The finished login cannot be reused.
    let (status, again) = app
        .call(
            "POST",
            &format!("/v1/connections/logins/{login}/steps"),
            Some(&token),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(again["error"]["code"], "unknown_login");
}

#[sqlx::test]
async fn wrong_service_password_is_reported_and_ends_the_login(pool: PgPool) {
    let app = app(pool);
    let (token, _) = app.register("anna@example.test").await;
    let (_, body) = app
        .call(
            "POST",
            "/v1/connections/logins",
            Some(&token),
            Some(json!({"service": "telegram", "flow": "password"})),
        )
        .await;
    let login = body["login"].as_str().unwrap();
    let (status, err) = app
        .call(
            "POST",
            &format!("/v1/connections/logins/{login}/steps"),
            Some(&token),
            Some(json!({"input": {"login": "me", "password": "wrong"}})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err["error"]["code"], "bad_service_credentials");
    let (_, list) = app.call("GET", "/v1/connections", Some(&token), None).await;
    assert!(list.as_array().unwrap().is_empty());
    assert!(app.memory.events().is_empty());
}

#[sqlx::test]
async fn unknown_flow_and_service(pool: PgPool) {
    let app = app(pool);
    let (token, _) = app.register("anna@example.test").await;
    let (status, body) = app
        .call(
            "POST",
            "/v1/connections/logins",
            Some(&token),
            Some(json!({"service": "telegram", "flow": "nope"})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "unknown_flow");
    // Known service with no connector on this server.
    let (status, _) = app
        .call(
            "POST",
            "/v1/connections/logins",
            Some(&token),
            Some(json!({"service": "vk", "flow": "x"})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn business_service_needs_business_plan(pool: PgPool) {
    let app = app(pool);
    let (token, user) = app.register("anna@example.test").await;
    let start = json!({"service": "slack", "flow": "password"});
    let (status, body) = app
        .call(
            "POST",
            "/v1/connections/logins",
            Some(&token),
            Some(start.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "plan_required");

    app.set_plan(&user, "business").await;
    let (status, _) = app
        .call("POST", "/v1/connections/logins", Some(&token), Some(start))
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test]
async fn a_login_belongs_to_its_user(pool: PgPool) {
    let app = app(pool);
    let (anna, _) = app.register("anna@example.test").await;
    let (bob, _) = app.register("bob@example.test").await;
    let (_, body) = app
        .call(
            "POST",
            "/v1/connections/logins",
            Some(&anna),
            Some(json!({"service": "telegram", "flow": "password"})),
        )
        .await;
    let login = body["login"].as_str().unwrap();
    let (status, _) = app
        .call(
            "POST",
            &format!("/v1/connections/logins/{login}/steps"),
            Some(&bob),
            Some(json!({"input": {"login": "x", "password": "y"}})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn connections_are_private_and_states_are_live(pool: PgPool) {
    let app = app(pool);
    let (anna, _) = app.register("anna@example.test").await;
    let (bob, _) = app.register("bob@example.test").await;
    let account = app.connect_password(&anna, "telegram").await;

    let (_, bobs) = app.call("GET", "/v1/connections", Some(&bob), None).await;
    assert!(bobs.as_array().unwrap().is_empty());
    let (status, _) = app
        .call(
            "DELETE",
            &format!("/v1/connections/{account}"),
            Some(&bob),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    app.telegram
        .set_state(&AccountId::new(&account), ConnectionState::BadCredentials);
    let (_, list) = app.call("GET", "/v1/connections", Some(&anna), None).await;
    assert_eq!(list[0]["state"], "BAD_CREDENTIALS");
    // The fresh state is remembered.
    let stored: String = sqlx::query("select state from connections")
        .fetch_one(&app.pool)
        .await
        .unwrap()
        .get("state");
    assert_eq!(stored, "BAD_CREDENTIALS");
}

#[sqlx::test]
async fn disconnect_keeps_history_by_default(pool: PgPool) {
    let app = app(pool);
    let (token, _) = app.register("anna@example.test").await;
    let account = app.connect_password(&token, "telegram").await;
    let (status, _) = app
        .call(
            "DELETE",
            &format!("/v1/connections/{account}"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (_, list) = app.call("GET", "/v1/connections", Some(&token), None).await;
    assert!(list.as_array().unwrap().is_empty());
    assert_eq!(
        app.telegram.state(&AccountId::new(&account)).await,
        None,
        "the connector forgot the account"
    );
    let purges: i64 = sqlx::query("select count(*) c from history_purge_requests")
        .fetch_one(&app.pool)
        .await
        .unwrap()
        .get("c");
    assert_eq!(purges, 0);
    let events = app.memory.events();
    assert_eq!(events[1].kind, EventKind::AccountDisconnected);
    assert_eq!(events[1].meta["history"], "keep");
}

#[sqlx::test]
async fn disconnect_can_delete_history_and_revokes_the_token(pool: PgPool) {
    let app = app(pool.clone());
    let (token, user) = app.register("anna@example.test").await;
    let account = app.connect_password(&token, "telegram").await;
    let cipher = TokenCipher::new(&[9u8; 32]);
    let id = AccountId::new(&account);
    connections::set_secret(&pool, &cipher, &id, b"tg-session-token")
        .await
        .unwrap();

    let (status, _) = app
        .call(
            "DELETE",
            &format!("/v1/connections/{account}?history=delete"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let row =
        sqlx::query("select user_id, account_id, service, done_at_ms from history_purge_requests")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(row.get::<String, _>("user_id"), user);
    assert_eq!(row.get::<String, _>("account_id"), account);
    assert_eq!(row.get::<String, _>("service"), "telegram");
    assert_eq!(row.get::<Option<i64>, _>("done_at_ms"), None);
    // The token is gone together with the row.
    assert!(matches!(
        connections::get_secret(&pool, &cipher, &id).await,
        Err(most_api::ApiError::NotFound)
    ));
    assert_eq!(app.memory.events()[1].meta["history"], "delete");
}

#[sqlx::test]
async fn service_tokens_are_encrypted_at_rest(pool: PgPool) {
    let app = app(pool.clone());
    let (token, _) = app.register("anna@example.test").await;
    let account = app.connect_password(&token, "telegram").await;
    let id = AccountId::new(&account);
    let cipher = TokenCipher::new(&[9u8; 32]);
    connections::set_secret(&pool, &cipher, &id, b"tg-session-token")
        .await
        .unwrap();

    let raw: Vec<u8> = sqlx::query("select secret_enc from connections")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("secret_enc");
    assert!(
        !raw.windows(8).any(|w| w == b"tg-sessi"),
        "stored in plaintext"
    );
    assert_eq!(
        connections::get_secret(&pool, &cipher, &id)
            .await
            .unwrap()
            .unwrap(),
        b"tg-session-token"
    );
    // Another key cannot read it: a database dump alone is useless.
    assert!(
        connections::get_secret(&pool, &TokenCipher::new(&[1u8; 32]), &id)
            .await
            .is_err()
    );
}

// ---- events ----------------------------------------------------------------------------

#[sqlx::test]
async fn pg_event_sink_appends_events_without_text(pool: PgPool) {
    use most_analytics::{Event, EventSink};
    use most_types::ConversationId;

    let sink = PgEventSink::spawn(pool.clone());
    sink.record(
        Event::now(EventKind::AccountConnected)
            .with_service(ServiceKind::WhatsApp)
            .with_account(AccountId::new("acc-1"))
            .with_actor(UserId::new("u-1"))
            .with_meta("flow", "qr"),
    )
    .unwrap();
    sink.record(
        Event::now(EventKind::MessageReceived)
            .with_service(ServiceKind::Email)
            .with_conversation(ConversationId::new("c-1")),
    )
    .unwrap();
    sink.flush().await;

    let rows = sqlx::query(
        "select kind, service, account_id, conversation_id, actor, meta from events order by ts_ms, id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].get::<String, _>("kind"), "account.connected");
    assert_eq!(
        rows[0].get::<Option<String>, _>("service").as_deref(),
        Some("whatsapp")
    );
    assert_eq!(
        rows[0].get::<Option<String>, _>("account_id").as_deref(),
        Some("acc-1")
    );
    assert_eq!(
        rows[0].get::<Option<String>, _>("actor").as_deref(),
        Some("u-1")
    );
    assert_eq!(rows[0].get::<Value, _>("meta"), json!({"flow": "qr"}));
    assert_eq!(rows[1].get::<String, _>("kind"), "message.received");
    assert_eq!(
        rows[1]
            .get::<Option<String>, _>("conversation_id")
            .as_deref(),
        Some("c-1")
    );
}

#[sqlx::test]
async fn events_table_is_append_only(pool: PgPool) {
    use most_analytics::{Event, EventSink};
    let sink = PgEventSink::spawn(pool.clone());
    sink.record(Event::now(EventKind::CallStarted)).unwrap();
    sink.flush().await;
    assert!(
        sqlx::query("update events set kind = 'x'")
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("delete from events")
            .execute(&pool)
            .await
            .is_err()
    );
}

#[sqlx::test]
async fn full_flow_writes_events_to_postgres(pool: PgPool) {
    // The production wiring: PgEventSink instead of the in-memory one.
    let sink = PgEventSink::spawn(pool.clone());
    let mut connectors = Connectors::new();
    connectors.register(Arc::new(MockConnector::new(ServiceKind::Telegram)));
    let state = AppState::new(
        pool.clone(),
        Arc::new(sink.clone()),
        connectors,
        TokenCipher::new(&[9u8; 32]),
    )
    .with_argon2_params(Params::new(8, 1, 1, None).unwrap());
    let app = App {
        router: router(state),
        pool: pool.clone(),
        memory: Arc::new(MemorySink::default()),
        telegram: Arc::new(MockConnector::new(ServiceKind::Telegram)),
    };
    let (token, _) = app.register("anna@example.test").await;
    let account = app.connect_password(&token, "telegram").await;
    app.call(
        "DELETE",
        &format!("/v1/connections/{account}"),
        Some(&token),
        None,
    )
    .await;
    sink.flush().await;
    let kinds: Vec<String> = sqlx::query("select kind from events order by ts_ms, id")
        .fetch_all(&pool)
        .await
        .unwrap()
        .iter()
        .map(|r| r.get("kind"))
        .collect();
    assert_eq!(kinds, ["account.connected", "account.disconnected"]);
}
