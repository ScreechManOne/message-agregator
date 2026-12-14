//! End to end: a real mail server (GreenMail), the real bridge, and a stand-in homeserver that
//! records what the bridge asks of it.
//!
//! Runs only when `GREENMAIL_HOST` is set, with users `user1:pw1@example.com` and
//! `user2:pw2@example.com` (ports as in `connector-email`'s tests, REST API on 8080), like the CI workflow does.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use connector_email::config::{Auth, MailboxConfig, Security, ServerConfig};
use connector_email::mailbox::{ChannelSink, Delivered, Deps, MailboxHandle};
use connector_email::secret::Secret;
use connector_email::smtp::{self, OutFile, OutMail};
use http_body_util::BodyExt;
use most_analytics::NoopSink;
use most_email_bridge::bridge::{Bridge, Parts, Settings};
use most_email_bridge::crypto::SecretBox;
use most_email_bridge::discover::{DiscoverError, Discovered, Resolver};
use most_email_bridge::http::{App, router};
use most_email_bridge::ids::Naming;
use most_email_bridge::matrix::Matrix;
use most_email_bridge::oauth::OAuthSettings;
use most_email_bridge::store::{MemoryStore, Store};
use most_types::{AccountId, EmailAddress};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tower::ServiceExt;

/// Form fields of the token requests the stand-in endpoint received.
type Asked = Arc<Mutex<Vec<HashMap<String, String>>>>;

const DOMAIN: &str = "test.local";
const OWNER: &str = "@alice:test.local";
const HS_TOKEN: &str = "hs-secret";
const PROVISION: &str = "provision-secret";
const AS_TOKEN: &str = "as-secret";

/// A fresh mailbox per run, so mail of earlier runs cannot leak into the test.
fn mailbox() -> &'static str {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        format!("bridge{nanos}@example.com")
    })
}

fn greenmail() -> Option<String> {
    std::env::var("GREENMAIL_HOST")
        .ok()
        .filter(|h| !h.is_empty())
}

fn port(var: &str, default: u16) -> u16 {
    std::env::var(var)
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(default)
}

fn imap_port() -> u16 {
    port("GREENMAIL_IMAP_PORT", 3143)
}

fn smtp_port() -> u16 {
    port("GREENMAIL_SMTP_PORT", 3025)
}

// ---- stand-in homeserver ---------------------------------------------------------------

#[derive(Debug, Clone)]
struct Call {
    method: String,
    path: String,
    user: Option<String>,
    body: Value,
}

#[derive(Default)]
struct Hs {
    calls: Vec<Call>,
    rooms: u32,
    events: u32,
    media: HashMap<String, Vec<u8>>,
    seen_txn: HashMap<String, String>,
}

type Shared = Arc<Mutex<Hs>>;

fn dec(s: &str) -> String {
    url::form_urlencoded::parse(s.as_bytes())
        .next()
        .map(|(k, _)| k.into_owned())
        .unwrap_or_default()
}

async fn homeserver(State(hs): State<Shared>, req: Request) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let query = req.uri().query().unwrap_or_default().to_owned();
    let user = url::form_urlencoded::parse(query.as_bytes())
        .find(|(k, _)| k == "user_id")
        .map(|(_, v)| v.into_owned());
    let auth_ok = req
        .headers()
        .get("authorization")
        .is_some_and(|h| h == format!("Bearer {AS_TOKEN}").as_str());
    let bytes = req.into_body().collect().await.unwrap().to_bytes();
    if !auth_ok {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(json!({"errcode": "M_UNKNOWN_TOKEN"})),
        )
            .into_response();
    }
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let mut g = hs.lock().unwrap();
    g.calls.push(Call {
        method: method.to_string(),
        path: path.clone(),
        user: user.clone(),
        body: body.clone(),
    });
    let ok = |v: Value| axum::Json(v).into_response();
    let parts: Vec<String> = path.split('/').map(dec).collect();
    match (
        method,
        parts
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice(),
    ) {
        (Method::POST, ["", "_matrix", "client", "v3", "register"]) => ok(json!({})),
        (Method::PUT, ["", "_matrix", "client", "v3", "profile", _, "displayname"]) => {
            ok(json!({}))
        }
        (Method::POST, ["", "_matrix", "client", "v3", "createRoom"]) => {
            g.rooms += 1;
            ok(json!({ "room_id": format!("!room{}:{DOMAIN}", g.rooms) }))
        }
        (Method::POST, ["", "_matrix", "client", "v3", "rooms", _, "invite"]) => ok(json!({})),
        (Method::POST, ["", "_matrix", "client", "v3", "join", _]) => ok(json!({})),
        (Method::PUT, ["", "_matrix", "client", "v3", "rooms", room, "send", _, txn]) => {
            let key = format!("{room}/{txn}");
            if let Some(id) = g.seen_txn.get(&key) {
                return ok(json!({ "event_id": id }));
            }
            g.events += 1;
            let id = format!("$ev{}", g.events);
            g.seen_txn.insert(key, id.clone());
            ok(json!({ "event_id": id }))
        }
        (Method::POST, ["", "_matrix", "media", "v3", "upload"]) => {
            let n = g.media.len() + 1;
            let mxc = format!("mxc://{DOMAIN}/m{n}");
            g.media.insert(format!("m{n}"), bytes.to_vec());
            ok(json!({ "content_uri": mxc }))
        }
        (Method::GET, ["", "_matrix", "client", "v1", "media", "download", _, id]) => {
            match g.media.get(*id) {
                Some(data) => data.clone().into_response(),
                None => StatusCode::NOT_FOUND.into_response(),
            }
        }
        other => panic!("unexpected homeserver call {other:?}"),
    }
}

async fn start_homeserver() -> (String, Shared) {
    let hs: Shared = Arc::default();
    let app = Router::new().fallback(homeserver).with_state(hs.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (url, hs)
}

// ---- mail servers of the test --------------------------------------------------------

struct Local(String);

#[async_trait]
impl Resolver for Local {
    async fn discover(&self, address: &str) -> Result<Discovered, DiscoverError> {
        if !address.ends_with("@example.com") {
            return Err(DiscoverError::NotFound);
        }
        Ok(Discovered {
            imap: ServerConfig::new(&self.0, imap_port(), Security::Plain),
            smtp: ServerConfig::new(&self.0, smtp_port(), Security::Plain),
            provider: "generic".into(),
            needs_app_password: false,
            app_password_url: None,
            oauth: None,
        })
    }

    async fn check_manual(&self, _: &ServerConfig, _: &ServerConfig) -> Result<(), DiscoverError> {
        Ok(())
    }
}

struct Env {
    bridge: Arc<Bridge>,
    store: Arc<MemoryStore>,
    hs: Shared,
    hs_url: String,
    host: String,
}

fn build(store: Arc<MemoryStore>, hs_url: &str, host: &str) -> Arc<Bridge> {
    Bridge::new(Parts {
        settings: Settings {
            naming: Naming::new(DOMAIN),
            backlog: 5,
            max_logins_per_user: 3,
            oauth: OAuthSettings::default(),
        },
        store,
        matrix: Matrix::new(hs_url, AS_TOKEN, &Naming::new(DOMAIN).bot()),
        secret: SecretBox::new(&[9u8; 32]),
        events: Arc::new(NoopSink),
        resolver: Arc::new(Local(host.to_owned())),
    })
}

async fn env(host: String) -> Env {
    let (hs_url, hs) = start_homeserver().await;
    let store = Arc::new(MemoryStore::new());
    let bridge = build(store.clone(), &hs_url, &host);
    Env {
        bridge,
        store,
        hs,
        hs_url,
        host,
    }
}

fn app(bridge: &Arc<Bridge>) -> Router {
    router(App::new(bridge.clone(), HS_TOKEN.into(), PROVISION.into()))
}

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let resp = app
        .clone()
        .oneshot(req.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn prov(path: &str) -> String {
    format!("/_matrix/provision/v3{path}?user_id={OWNER}")
}

async fn login(app: &Router, address: &str, password: &str) -> (StatusCode, Value) {
    let (st, step) = call(
        app,
        "POST",
        &prov("/login/start/app_password"),
        Some(PROVISION),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{step}");
    assert_eq!(step["type"], "user_input");
    let id = step["login_id"].as_str().unwrap();
    let sid = step["step_id"].as_str().unwrap();
    call(
        app,
        "POST",
        &prov(&format!("/login/step/{id}/{sid}/user_input")),
        Some(PROVISION),
        json!({ "address": address, "app_password": password }),
    )
    .await
}

async fn until<F: FnMut() -> bool>(what: &str, mut f: F) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

fn events_of(hs: &Shared, user: Option<&str>) -> Vec<Call> {
    hs.lock()
        .unwrap()
        .calls
        .iter()
        .filter(|c| c.method == "PUT" && c.path.contains("/send/"))
        .filter(|c| user.is_none_or(|u| c.user.as_deref() == Some(u)))
        .cloned()
        .collect()
}

/// GreenMail logs in with the short login of `-Dgreenmail.users`, real servers with the full
/// address. Create a user whose login is the address, through GreenMail's REST API.
async fn create_user(host: &str) {
    let api = port("GREENMAIL_API_PORT", 8080);
    let resp = reqwest::Client::new()
        .post(format!("http://{host}:{api}/api/user"))
        .json(&json!({ "email": mailbox(), "login": mailbox(), "password": "pw1" }))
        .send()
        .await
        .expect("GreenMail REST API (port 8080) is reachable");
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    assert!(
        status.is_success() || text.contains("already exists"),
        "{status}: {text}"
    );
}

fn addr(a: &str) -> EmailAddress {
    EmailAddress {
        address: a.into(),
        name: None,
    }
}

fn user2_cfg(host: &str) -> MailboxConfig {
    MailboxConfig::new(
        "user2@example.com",
        ServerConfig::new(host, imap_port(), Security::Plain),
        ServerConfig::new(host, smtp_port(), Security::Plain),
        Auth::Password {
            user: "user2".into(),
            password: Secret::new("pw2"),
        },
    )
}

async fn user2_inbox(host: &str) -> (MailboxHandle, mpsc::UnboundedReceiver<Delivered>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let deps = Deps {
        events: Arc::new(NoopSink),
        sink: Arc::new(ChannelSink(tx)),
        backlog: 0,
    };
    let h = MailboxHandle::spawn(AccountId::new("user2@example.com"), user2_cfg(host), deps);
    let mut state = h.subscribe_state();
    tokio::time::timeout(
        Duration::from_secs(15),
        state.wait_for(|s| *s == most_connector::ConnectionState::Connected),
    )
    .await
    .expect("user2 connects")
    .unwrap();
    (h, rx)
}

async fn mail_to_user1(host: &str, mail: OutMail) -> String {
    let mut cfg = user2_cfg(host);
    cfg.display_name = Some("Bob".into());
    smtp::send(&cfg, &mail).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn mail_in_reply_out_and_everything_around_it() {
    let Some(host) = greenmail() else {
        eprintln!("GREENMAIL_HOST is not set, skipping");
        return;
    };
    let _ = tracing_subscriber::fmt().with_env_filter("warn").try_init();
    create_user(&host).await;
    let env = env(host.clone()).await;
    let app = app(&env.bridge);

    // --- access control ---
    let (st, _) = call(&app, "GET", &prov("/whoami"), None, json!({})).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, _) = call(&app, "GET", &prov("/whoami"), Some("wrong"), json!({})).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, _) = call(
        &app,
        "GET",
        "/_matrix/provision/v3/whoami?user_id=@x:other.org",
        Some(PROVISION),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = call(
        &app,
        "PUT",
        "/_matrix/app/v1/transactions/t0",
        Some("nope"),
        json!({"events": []}),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, _) = call(&app, "GET", "/_matrix/mau/live", None, json!({})).await;
    assert_eq!(st, StatusCode::OK);

    // --- flows: OAuth is not offered without client ids ---
    let (_, flows) = call(
        &app,
        "GET",
        &prov("/login/flows"),
        Some(PROVISION),
        json!({}),
    )
    .await;
    let ids: Vec<_> = flows["flows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["app_password"]);
    let (st, _) = call(
        &app,
        "POST",
        &prov("/login/start/oauth_google"),
        Some(PROVISION),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // --- login: wrong password first, then the right one ---
    let (st, err) = login(&app, mailbox(), "nope").await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{err}");
    assert_eq!(err["errcode"], "M_BAD_CREDENTIALS");
    let (st, step) = login(&app, mailbox(), "pw1").await;
    assert_eq!(st, StatusCode::OK, "{step}");
    assert_eq!(step["type"], "complete");
    assert_eq!(step["complete"]["user_login_id"], mailbox());
    // The password is not stored in the clear.
    let stored = env.store.login(mailbox()).await.unwrap().unwrap();
    assert!(!stored.secret.windows(3).any(|w| w == b"pw1"));

    let (_, who) = call(&app, "GET", &prov("/whoami"), Some(PROVISION), json!({})).await;
    assert_eq!(who["logins"][0]["id"], mailbox());
    until("CONNECTED", || {
        env.bridge.state(mailbox()) == Some(most_connector::ConnectionState::Connected)
    })
    .await;
    let (_, who) = call(&app, "GET", &prov("/whoami"), Some(PROVISION), json!({})).await;
    assert_eq!(who["logins"][0]["state"]["state_event"], "CONNECTED");

    // Another user cannot take over the mailbox.
    let other = "@mallory:test.local";
    let (_, s) = call(
        &app,
        "POST",
        &format!("/_matrix/provision/v3/login/start/app_password?user_id={other}"),
        Some(PROVISION),
        json!({}),
    )
    .await;
    let (st, _) = call(
        &app,
        "POST",
        &format!(
            "/_matrix/provision/v3/login/step/{}/{}/user_input?user_id={other}",
            s["login_id"].as_str().unwrap(),
            s["step_id"].as_str().unwrap()
        ),
        Some(PROVISION),
        json!({ "address": mailbox(), "app_password": "pw1" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // --- mail in: a thread starts with an attachment ---
    let (user2, mut user2_rx) = user2_inbox(&host).await;
    let first_id = mail_to_user1(
        &host,
        OutMail {
            to: vec![addr(mailbox())],
            subject: "Budget".into(),
            text: "Hello, here is the budget.".into(),
            html: Some("<p>Hello, here is the <b>budget</b>.</p>".into()),
            files: vec![OutFile {
                name: "budget.txt".into(),
                mime: "text/plain".into(),
                data: b"1+1=2".to_vec(),
            }],
            ..OutMail::default()
        },
    )
    .await;
    until("the first mail in Matrix", || {
        events_of(&env.hs, None).len() >= 2
    })
    .await;

    let ghost = Naming::new(DOMAIN).ghost("user2@example.com");
    {
        let g = env.hs.lock().unwrap();
        let create: Vec<_> = g
            .calls
            .iter()
            .filter(|c| c.path.ends_with("/createRoom"))
            .collect();
        assert_eq!(create.len(), 1);
        assert_eq!(create[0].user.as_deref(), Some("@emailbot:test.local"));
        assert_eq!(create[0].body["name"], "Budget");
        assert_eq!(create[0].body["invite"], json!([OWNER]));
        assert_eq!(create[0].body["is_direct"], false);
        let bridge_state = &create[0].body["initial_state"][0];
        assert_eq!(bridge_state["type"], "m.bridge");
        assert_eq!(bridge_state["content"]["protocol"]["id"], "email");
        assert!(g.calls.iter().any(|c| c.path.contains("/register")
            && c.body["username"] == ghost.trim_start_matches('@').split(':').next().unwrap()));
        assert!(g.calls.iter().any(|c| c.path.ends_with("/displayname")
            && c.body["displayname"] == "Bob"
            || c.body["displayname"] == "user2@example.com"));
    }
    let sent = events_of(&env.hs, Some(&ghost));
    let text = sent
        .iter()
        .find(|c| c.body["msgtype"] == "m.text")
        .expect("text event");
    assert_eq!(text.body["body"], "Hello, here is the budget.");
    assert_eq!(text.body["dev.most.email"]["subject"], "Budget");
    assert!(
        text.body["dev.most.email"]["html_mxc"]
            .as_str()
            .unwrap()
            .starts_with("mxc://")
    );
    let file = sent
        .iter()
        .find(|c| c.body["msgtype"] == "m.file")
        .expect("file event");
    assert_eq!(file.body["body"], "budget.txt");
    assert_eq!(file.body["info"]["mimetype"], "text/plain");
    assert_eq!(file.body["info"]["size"], 5);
    {
        let g = env.hs.lock().unwrap();
        let data = g.media.values().any(|m| m == b"1+1=2");
        assert!(data, "attachment bytes were uploaded");
    }

    // --- reply from Matrix goes out by SMTP, in the same thread ---
    let text_event = "$ev1";
    let room = "!room1:test.local";
    let reply = json!({
        "type": "m.room.message", "room_id": room, "sender": OWNER, "event_id": "$user-1",
        "content": {
            "msgtype": "m.text", "body": "Thanks, looks good.",
            "m.relates_to": { "m.in_reply_to": { "event_id": text_event } }
        }
    });
    let (st, _) = call(
        &app,
        "PUT",
        "/_matrix/app/v1/transactions/t1",
        Some(HS_TOKEN),
        json!({ "events": [reply.clone()] }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let got = tokio::time::timeout(Duration::from_secs(15), user2_rx.recv())
        .await
        .expect("reply arrives")
        .unwrap();
    assert_eq!(got.mail.subject, "Re: Budget");
    assert_eq!(got.mail.text.trim(), "Thanks, looks good.");
    assert_eq!(got.mail.in_reply_to, vec![first_id.clone()]);
    assert_eq!(got.mail.from.as_ref().unwrap().address, mailbox());
    let reply_id = got.mail.message_id.clone().unwrap();

    // The same event again, in a new transaction and in a replayed one: no second mail.
    for txn in ["t1", "t2"] {
        call(
            &app,
            "PUT",
            &format!("/_matrix/app/v1/transactions/{txn}"),
            Some(HS_TOKEN),
            json!({ "events": [reply.clone()] }),
        )
        .await;
    }
    assert!(
        tokio::time::timeout(Duration::from_secs(2), user2_rx.recv())
            .await
            .is_err(),
        "duplicate mail was sent"
    );

    // Messages of other people in the room, and of the bridge itself, never leave.
    let noise = json!({
        "type": "m.room.message", "room_id": room, "sender": "@eve:test.local", "event_id": "$eve-1",
        "content": { "msgtype": "m.text", "body": "hi" }
    });
    let own = json!({
        "type": "m.room.message", "room_id": room, "sender": ghost, "event_id": "$ghost-1",
        "content": { "msgtype": "m.text", "body": "echo" }
    });
    call(
        &app,
        "PUT",
        "/_matrix/app/v1/transactions/t3",
        Some(HS_TOKEN),
        json!({ "events": [noise, own] }),
    )
    .await;
    assert!(
        tokio::time::timeout(Duration::from_secs(2), user2_rx.recv())
            .await
            .is_err()
    );

    // --- an answer from the other side lands in the same room ---
    let before = events_of(&env.hs, None).len();
    mail_to_user1(
        &host,
        OutMail {
            to: vec![addr(mailbox())],
            subject: "Re: Budget".into(),
            text: "Great, see you.".into(),
            in_reply_to: Some(reply_id.clone()),
            references: vec![first_id.clone(), reply_id.clone()],
            ..OutMail::default()
        },
    )
    .await;
    until("the answer in Matrix", || {
        events_of(&env.hs, None).len() > before
    })
    .await;
    assert_eq!(
        env.hs
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|c| c.path.ends_with("/createRoom"))
            .count(),
        1,
        "a thread must stay in one room"
    );
    let last = events_of(&env.hs, None).pop().unwrap();
    assert!(last.path.contains("%21room1"), "{}", last.path);
    assert_eq!(last.body["body"], "Great, see you.");

    // --- a file sent from Matrix becomes an attachment ---
    let mxc = {
        let mut g = env.hs.lock().unwrap();
        g.media.insert("up1".into(), b"%PDF-fake".to_vec());
        format!("mxc://{DOMAIN}/up1")
    };
    let file_event = json!({
        "type": "m.room.message", "room_id": room, "sender": OWNER, "event_id": "$user-2",
        "content": { "msgtype": "m.file", "body": "plan.pdf", "filename": "plan.pdf", "url": mxc,
                     "info": { "mimetype": "application/pdf", "size": 9 } }
    });
    call(
        &app,
        "PUT",
        "/_matrix/app/v1/transactions/t4",
        Some(HS_TOKEN),
        json!({ "events": [file_event] }),
    )
    .await;
    let got = tokio::time::timeout(Duration::from_secs(15), user2_rx.recv())
        .await
        .expect("file mail arrives")
        .unwrap();
    assert_eq!(got.mail.attachments.len(), 1);
    assert_eq!(got.mail.attachments[0].name, "plan.pdf");
    assert_eq!(got.mail.attachments[0].data, b"%PDF-fake");
    // It continues the thread of the last mail it answers.
    assert!(got.mail.in_reply_to.len() == 1);

    // --- restart: the new bridge knows the thread and can still reply to old mail ---
    env.bridge.shutdown().await;
    let bridge2 = build(env.store.clone(), &env.hs_url, &env.host);
    bridge2.start().await.unwrap();
    let app2 = self::app(&bridge2);
    until("CONNECTED after restart", || {
        bridge2.state(mailbox()) == Some(most_connector::ConnectionState::Connected)
    })
    .await;
    let again = json!({
        "type": "m.room.message", "room_id": room, "sender": OWNER, "event_id": "$user-3",
        "content": { "msgtype": "m.text", "body": "After the restart.",
                     "m.relates_to": { "m.in_reply_to": { "event_id": text_event } } }
    });
    call(
        &app2,
        "PUT",
        "/_matrix/app/v1/transactions/t5",
        Some(HS_TOKEN),
        json!({ "events": [again] }),
    )
    .await;
    let got = tokio::time::timeout(Duration::from_secs(15), user2_rx.recv())
        .await
        .expect("mail after restart")
        .unwrap();
    assert_eq!(got.mail.text.trim(), "After the restart.");
    assert_eq!(got.mail.in_reply_to, vec![first_id]);

    // --- logout forgets the login ---
    let (st, _) = call(
        &app2,
        "POST",
        &prov(&format!("/logout/{}", mailbox())),
        Some(PROVISION),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (_, who) = call(&app2, "GET", &prov("/whoami"), Some(PROVISION), json!({})).await;
    assert_eq!(who["logins"], json!([]));
    assert!(env.store.login(mailbox()).await.unwrap().is_none());
    let (st, _) = call(
        &app2,
        "POST",
        &prov(&format!("/logout/{}", mailbox())),
        Some(PROVISION),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    bridge2.shutdown().await;
    user2.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bot_joins_when_invited_and_explains() {
    let (hs_url, hs) = start_homeserver().await;
    let bridge = build(Arc::new(MemoryStore::new()), &hs_url, "127.0.0.1");
    let app = app(&bridge);
    let invite = json!({
        "type": "m.room.member", "room_id": "!dm:test.local", "sender": OWNER,
        "state_key": "@emailbot:test.local", "event_id": "$i1",
        "content": { "membership": "invite" }
    });
    let (st, _) = call(
        &app,
        "PUT",
        "/_matrix/app/v1/transactions/i1",
        Some(HS_TOKEN),
        json!({ "events": [invite] }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let g = hs.lock().unwrap();
    assert!(g.calls.iter().any(|c| c.path.contains("/join/") && c.user.as_deref() == Some("@emailbot:test.local")));
    assert!(
        g.calls
            .iter()
            .any(|c| c.path.contains("/send/") && c.body["msgtype"] == "m.notice")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn oauth_flow_is_listed_only_when_configured_and_exchanges_the_code() {
    // A token endpoint that remembers what it was asked.
    let asked: Asked = Arc::default();
    let token_app = Router::new()
        .route(
            "/token",
            axum::routing::post(
                |State(asked): State<Asked>,
                 axum::Form(f): axum::Form<HashMap<String, String>>| async move {
                    asked.lock().unwrap().push(f);
                    axum::Json(
                        json!({ "access_token": "at", "refresh_token": "rt", "expires_in": 3600 }),
                    )
                },
            ),
        )
        .with_state(asked.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let token_url = format!("http://{}/token", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, token_app).await.unwrap();
    });

    let (hs_url, _hs) = start_homeserver().await;
    let bridge = Bridge::new(Parts {
        settings: Settings {
            naming: Naming::new(DOMAIN),
            backlog: 5,
            max_logins_per_user: 3,
            oauth: OAuthSettings {
                public_url: Some("https://chat.example.org".into()),
                google: most_email_bridge::oauth::OAuthClient::from_vars(
                    Some("cid".into()),
                    Some("csecret".into()),
                ),
                microsoft: None,
                token_url_override: Some(token_url),
            },
        },
        store: Arc::new(MemoryStore::new()),
        matrix: Matrix::new(&hs_url, AS_TOKEN, &Naming::new(DOMAIN).bot()),
        secret: SecretBox::new(&[9u8; 32]),
        events: Arc::new(NoopSink),
        resolver: Arc::new(Local("127.0.0.1".into())),
    });
    let app = app(&bridge);

    let (_, flows) = call(
        &app,
        "GET",
        &prov("/login/flows"),
        Some(PROVISION),
        json!({}),
    )
    .await;
    let ids: Vec<_> = flows["flows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["app_password", "oauth_google"]);

    let (st, s1) = call(
        &app,
        "POST",
        &prov("/login/start/oauth_google"),
        Some(PROVISION),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{s1}");
    let login_id = s1["login_id"].as_str().unwrap().to_owned();
    let step_path = |step: &str, kind: &str| prov(&format!("/login/step/{login_id}/{step}/{kind}"));

    // An address of another provider is refused.
    let (st, _) = call(
        &app,
        "POST",
        &step_path("io.most.email.oauth_address", "user_input"),
        Some(PROVISION),
        json!({"address": "ann@yandex.ru"}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let (st, s2) = call(
        &app,
        "POST",
        &step_path("io.most.email.oauth_address", "user_input"),
        Some(PROVISION),
        json!({"address": "ann@gmail.com"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{s2}");
    assert_eq!(s2["type"], "cookies");
    let url = url::Url::parse(s2["cookies"]["url"].as_str().unwrap()).unwrap();
    let q: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(q["client_id"], "cid");
    assert_eq!(
        q["redirect_uri"],
        "https://chat.example.org/_most/email/oauth/callback"
    );
    assert_eq!(q["login_hint"], "ann@gmail.com");
    let state = q["state"].clone();

    // The browser comes back: unknown state and a refusal are both turned away.
    let (st, _) = call(
        &app,
        "GET",
        "/_most/email/oauth/callback?state=nope&code=x",
        None,
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(
        asked.lock().unwrap().is_empty(),
        "no token request for an unknown state"
    );

    let (st, _) = call(
        &app,
        "GET",
        &format!("/_most/email/oauth/callback?state={state}&code=thecode"),
        None,
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0]["grant_type"], "authorization_code");
        assert_eq!(asked[0]["code"], "thecode");
        assert_eq!(asked[0]["client_id"], "cid");
        assert_eq!(asked[0]["client_secret"], "csecret");
        assert_eq!(
            asked[0]["redirect_uri"],
            "https://chat.example.org/_most/email/oauth/callback"
        );
    }
    // The state is single use.
    let (st, _) = call(
        &app,
        "GET",
        &format!("/_most/email/oauth/callback?state={state}&code=thecode"),
        None,
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(asked.lock().unwrap().len(), 1);
}
