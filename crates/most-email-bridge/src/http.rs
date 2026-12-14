//! HTTP surface: the appservice API for the homeserver, the provisioning API for Most, the
//! OAuth redirect for the user's browser and the health probe.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, body::Bytes};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::bridge::Bridge;
use crate::oauth::CALLBACK_PATH;
use crate::wizard::{ApiError, Wizard};

const SEEN_TRANSACTIONS: usize = 1000;

/// Shared state of all routes.
#[derive(Clone)]
pub struct App {
    bridge: Arc<Bridge>,
    wizard: Arc<Wizard>,
    hs_token: Arc<String>,
    provisioning_secret: Arc<String>,
    seen: Arc<Mutex<VecDeque<String>>>,
}

impl App {
    /// Creates the state.
    pub fn new(bridge: Arc<Bridge>, hs_token: String, provisioning_secret: String) -> Self {
        Self {
            bridge,
            wizard: Arc::new(Wizard::new()),
            hs_token: Arc::new(hs_token),
            provisioning_secret: Arc::new(provisioning_secret),
            seen: Arc::default(),
        }
    }
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App").finish_non_exhaustive()
    }
}

/// Compares secrets without leaking where they differ.
fn same(a: &str, b: &str) -> bool {
    let (ha, hb) = (Sha256::digest(a.as_bytes()), Sha256::digest(b.as_bytes()));
    ha.iter()
        .zip(hb.iter())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

fn matrix_error(status: StatusCode, errcode: &str, error: &str) -> Response {
    (status, Json(json!({ "errcode": errcode, "error": error }))).into_response()
}

impl App {
    /// The homeserver proves itself with the `hs_token`, in the header or the query.
    fn homeserver_ok(&self, headers: &HeaderMap, query: &HashMap<String, String>) -> bool {
        let token = bearer(headers).or_else(|| query.get("access_token").map(String::as_str));
        token.is_some_and(|t| same(t, &self.hs_token))
    }

    fn provisioning_ok(&self, headers: &HeaderMap) -> bool {
        bearer(headers).is_some_and(|t| same(t, &self.provisioning_secret))
    }

    /// The Matrix user a provisioning call acts for: required and on our server.
    fn provisioning_user(&self, query: &HashMap<String, String>) -> Result<String, Response> {
        let user = query.get("user_id").cloned().unwrap_or_default();
        let ours =
            crate::ids::Naming::domain_of(&user) == Some(self.bridge.naming().domain.as_str());
        if !ours || self.bridge.naming().is_ours(&user) {
            return Err(matrix_error(
                StatusCode::BAD_REQUEST,
                "M_INVALID_PARAM",
                "user_id must be a user of this server",
            ));
        }
        Ok(user)
    }
}

/// All routes.
pub fn router(app: App) -> Router {
    Router::new()
        // Health probes.
        .route("/_matrix/mau/live", get(live))
        .route("/_matrix/mau/ready", get(live))
        // Application service API (current and legacy paths).
        .route("/_matrix/app/v1/transactions/{txn}", put(transaction))
        .route("/transactions/{txn}", put(transaction))
        .route("/_matrix/app/v1/users/{user}", get(query_user))
        .route("/users/{user}", get(query_user))
        .route("/_matrix/app/v1/rooms/{alias}", get(query_room))
        .route("/rooms/{alias}", get(query_room))
        .route("/_matrix/app/v1/ping", post(ping))
        // Provisioning API in the shape of mautrix bridgev2.
        .route("/_matrix/provision/v3/login/flows", get(flows))
        .route("/_matrix/provision/v3/login/start/{flow}", post(start))
        .route(
            "/_matrix/provision/v3/login/step/{login}/{step}/{kind}",
            post(step),
        )
        .route("/_matrix/provision/v3/logout/{login}", post(logout))
        .route("/_matrix/provision/v3/whoami", get(whoami))
        // OAuth redirect, opened by the user's browser.
        .route(CALLBACK_PATH, get(oauth_callback))
        .with_state(app)
}

async fn live() -> Json<Value> {
    Json(json!({ "live": true, "ready": true }))
}

async fn ping(
    State(app): State<App>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !app.homeserver_ok(&headers, &q) {
        return matrix_error(StatusCode::UNAUTHORIZED, "M_UNKNOWN_TOKEN", "bad token");
    }
    Json(json!({})).into_response()
}

async fn query_room(
    State(app): State<App>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !app.homeserver_ok(&headers, &q) {
        return matrix_error(StatusCode::UNAUTHORIZED, "M_UNKNOWN_TOKEN", "bad token");
    }
    matrix_error(StatusCode::NOT_FOUND, "M_NOT_FOUND", "no such room alias")
}

async fn query_user(
    State(app): State<App>,
    headers: HeaderMap,
    Path(user): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !app.homeserver_ok(&headers, &q) {
        return matrix_error(StatusCode::UNAUTHORIZED, "M_UNKNOWN_TOKEN", "bad token");
    }
    // Ghosts are registered when a mail arrives; the server never has to create them.
    matrix_error(
        StatusCode::NOT_FOUND,
        "M_NOT_FOUND",
        "ghosts are created by the bridge",
    )
    .into_response_if(!app.bridge.naming().is_ours(&user))
    .unwrap_or_else(|| matrix_error(StatusCode::NOT_FOUND, "M_NOT_FOUND", "not created yet"))
}

trait IntoResponseIf {
    fn into_response_if(self, cond: bool) -> Option<Response>;
}

impl IntoResponseIf for Response {
    fn into_response_if(self, cond: bool) -> Option<Response> {
        cond.then_some(self)
    }
}

async fn transaction(
    State(app): State<App>,
    headers: HeaderMap,
    Path(txn): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    if !app.homeserver_ok(&headers, &q) {
        return matrix_error(StatusCode::UNAUTHORIZED, "M_UNKNOWN_TOKEN", "bad token");
    }
    {
        let mut seen = app.seen.lock().unwrap_or_else(|e| e.into_inner());
        if seen.contains(&txn) {
            return Json(json!({})).into_response();
        }
        seen.push_back(txn);
        if seen.len() > SEEN_TRANSACTIONS {
            seen.pop_front();
        }
    }
    let Ok(parsed) = serde_json::from_slice::<Value>(&body) else {
        return matrix_error(StatusCode::BAD_REQUEST, "M_BAD_JSON", "not json");
    };
    let bot = app.bridge.naming().bot();
    for event in parsed["events"].as_array().into_iter().flatten() {
        match event["type"].as_str() {
            Some("m.room.message") => {
                if let Err(e) = app.bridge.on_room_message(event).await {
                    tracing::warn!(error = %e, "failed to handle a room message");
                }
            }
            Some("m.room.member")
                if event["state_key"] == bot.as_str()
                    && event["content"]["membership"] == "invite" =>
            {
                if let Some(room) = event["room_id"].as_str() {
                    app.bridge.on_bot_invited(room).await;
                }
            }
            _ => {}
        }
    }
    Json(json!({})).into_response()
}

fn api(e: ApiError) -> Response {
    (e.status, Json(e.body())).into_response()
}

fn guard(app: &App, headers: &HeaderMap, q: &HashMap<String, String>) -> Result<String, Response> {
    if !app.provisioning_ok(headers) {
        return Err(matrix_error(
            StatusCode::UNAUTHORIZED,
            "M_UNKNOWN_TOKEN",
            "bad provisioning secret",
        ));
    }
    app.provisioning_user(q)
}

async fn flows(
    State(app): State<App>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !app.provisioning_ok(&headers) {
        return matrix_error(
            StatusCode::UNAUTHORIZED,
            "M_UNKNOWN_TOKEN",
            "bad provisioning secret",
        );
    }
    let _ = q;
    Json(Wizard::flows(&app.bridge)).into_response()
}

async fn start(
    State(app): State<App>,
    headers: HeaderMap,
    Path(flow): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let user = match guard(&app, &headers, &q) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match app.wizard.start(&app.bridge, &user, &flow) {
        Ok(step) => Json(step).into_response(),
        Err(e) => api(e),
    }
}

async fn step(
    State(app): State<App>,
    headers: HeaderMap,
    Path((login, step, _kind)): Path<(String, String, String)>,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let user = match guard(&app, &headers, &q) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let body: Value = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(_) => return matrix_error(StatusCode::BAD_REQUEST, "M_BAD_JSON", "not json"),
        }
    };
    match app
        .wizard
        .step(&app.bridge, &user, &login, &step, &body)
        .await
    {
        Ok(next) => Json(next).into_response(),
        Err(e) => api(e),
    }
}

async fn logout(
    State(app): State<App>,
    headers: HeaderMap,
    Path(login): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let user = match guard(&app, &headers, &q) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match app.bridge.disconnect(&user, &login).await {
        Ok(true) => Json(json!({})).into_response(),
        Ok(false) => matrix_error(StatusCode::NOT_FOUND, "M_NOT_FOUND", "no such login"),
        Err(e) => api(e.into()),
    }
}

fn state_name(s: most_connector::ConnectionState) -> &'static str {
    use most_connector::ConnectionState::*;
    match s {
        Connected => "CONNECTED",
        Connecting => "CONNECTING",
        Backfilling => "BACKFILLING",
        TransientDisconnect => "TRANSIENT_DISCONNECT",
        BadCredentials => "BAD_CREDENTIALS",
        UnknownError => "UNKNOWN_ERROR",
    }
}

async fn whoami(
    State(app): State<App>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let user = match guard(&app, &headers, &q) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let logins = match app.bridge.logins_of(&user).await {
        Ok(l) => l,
        Err(e) => return api(e.into()),
    };
    let now = most_types::TimestampMs::now().0;
    let logins: Vec<Value> = logins
        .iter()
        .map(|l| {
            let state = app
                .bridge
                .state(&l.login_id)
                .unwrap_or(most_connector::ConnectionState::UnknownError);
            json!({
                "id": l.login_id,
                "name": l.address,
                "profile": { "email": l.address, "name": l.address },
                "state": { "state_event": state_name(state), "timestamp": now },
            })
        })
        .collect();
    Json(json!({
        "network": { "displayname": "Email", "networkurl": "", "networkicon": "", "networkid": "email" },
        "login_flows": Wizard::flows(&app.bridge)["flows"],
        "homeserver": app.bridge.naming().domain,
        "bridge_bot": app.bridge.naming().bot(),
        "command_prefix": "",
        "management_room": "",
        "logins": logins,
    }))
    .into_response()
}

async fn oauth_callback(
    State(app): State<App>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let state = q.get("state").map(String::as_str).unwrap_or_default();
    let denied = q.contains_key("error");
    let result = app
        .wizard
        .oauth_callback(
            &app.bridge,
            state,
            q.get("code").map(String::as_str),
            denied,
        )
        .await;
    let (status, text) = match result {
        Ok(()) => (
            StatusCode::OK,
            "Done. You can close this tab and return to the app.".to_owned(),
        ),
        Err(text) => (StatusCode::BAD_REQUEST, text),
    };
    (
        status,
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        text,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_comparison() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "abcd"));
    }
}
