//! HTTP handlers. Every route lives under `/v1` except `/health`.
//!
//! | Method and path | Purpose |
//! |---|---|
//! | `POST /v1/auth/register` | create a Most account, returns the first device token |
//! | `POST /v1/auth/login` | sign in on a device, returns a device token |
//! | `POST /v1/auth/logout` | end the current device session |
//! | `GET /v1/me` | the current user and plan |
//! | `GET /v1/sessions` | signed-in devices |
//! | `DELETE /v1/sessions/{id}` | sign a device out |
//! | `GET /v1/services` | services with their login flows, capabilities and plan access |
//! | `GET /v1/connections` | connected accounts with fresh states |
//! | `POST /v1/connections/logins` | start the connection wizard for a service |
//! | `POST /v1/connections/logins/{login}/steps` | answer the current wizard step |
//! | `DELETE /v1/connections/{id}?history=keep\|delete` | disconnect an account |
//!
//! Authenticated routes need `Authorization: Bearer <token>`. Errors are JSON,
//! `{"error": {"code": "...", "message": "..."}}`, see [`crate::ApiError`].

use std::time::Instant;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use most_analytics::{Event, EventKind};
use most_connector::{
    AccountId, Capabilities, ConnectedAccount, FlowId, LoginFlow, LoginId, LoginInput, LoginStep,
    ServiceKind,
};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::auth::{
    AuthUser, check_password, clean_device_name, create_session, hash_password, normalize_email,
    verify_password,
};
use crate::connections;
use crate::entitlements::{Feature, Plan, is_allowed};
use crate::error::ApiError;
use crate::state::{AppState, LOGIN_TTL, PendingLogin};
use crate::util::{enum_from_str, enum_to_str, new_id, now_ms};

/// Builds the HTTP router.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/auth/register", post(register))
        .route("/v1/auth/login", post(login))
        .route("/v1/auth/logout", post(logout))
        .route("/v1/me", get(me))
        .route("/v1/sessions", get(list_sessions))
        .route("/v1/sessions/{id}", delete(end_session))
        .route("/v1/services", get(list_services))
        .route("/v1/connections", get(list_connections))
        .route("/v1/connections/logins", post(start_login))
        .route("/v1/connections/logins/{login}/steps", post(submit_step))
        .route("/v1/connections/{id}", delete(disconnect))
        .with_state(state)
}

async fn health() -> &'static str {
    "ok"
}

// ---- accounts and sessions -------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct Credentials {
    email: String,
    password: String,
    #[serde(default)]
    device_name: Option<String>,
}

/// Public data of a user.
#[derive(Debug, Serialize)]
struct UserInfo {
    id: String,
    email: String,
    plan: Plan,
}

#[derive(Debug, Serialize)]
struct Grant {
    /// Bearer token of the new device session. Shown once, only its hash is stored.
    token: String,
    session_id: String,
    user: UserInfo,
}

async fn register(
    State(state): State<AppState>,
    Json(body): Json<Credentials>,
) -> Result<(StatusCode, Json<Grant>), ApiError> {
    let email = normalize_email(&body.email)?;
    check_password(&body.password)?;
    let hash = hash_password(state.hasher.clone(), body.password.clone()).await?;
    let id = new_id("usr")?;
    let inserted = sqlx::query(
        "insert into users (id, email, password_hash, created_at_ms) values ($1, $2, $3, $4)",
    )
    .bind(&id)
    .bind(&email)
    .bind(hash)
    .bind(now_ms())
    .execute(&state.db)
    .await;
    match inserted {
        Ok(_) => {}
        Err(sqlx::Error::Database(e)) if e.code().as_deref() == Some("23505") => {
            return Err(ApiError::EmailTaken);
        }
        Err(e) => return Err(e.into()),
    }
    // The Matrix user is made after the row, so a taken email never leaves a Matrix user
    // behind; if Matrix refuses, the row goes away again.
    if let Some(matrix) = &state.matrix
        && let Err(error) = matrix.ensure_user(&email, &body.password).await
    {
        let _ = sqlx::query("delete from users where id = $1")
            .bind(&id)
            .execute(&state.db)
            .await;
        return Err(error);
    }
    let user = most_types::UserId::new(&id);
    let (session_id, token) =
        create_session(&state, &user, &clean_device_name(body.device_name)).await?;
    Ok((
        StatusCode::CREATED,
        Json(Grant {
            token,
            session_id,
            user: UserInfo {
                id,
                email,
                plan: Plan::Free,
            },
        }),
    ))
}

/// Address of the client: Caddy puts it into `X-Forwarded-For`.
fn client_ip(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next_back())
        .map_or_else(|| "unknown".to_owned(), |v| v.trim().to_owned())
}

async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Credentials>,
) -> Result<Json<Grant>, ApiError> {
    let email = body.email.trim().to_lowercase();
    let keys = [
        format!("email:{email}"),
        format!("ip:{}", client_ip(&headers)),
    ];
    if let Some(wait) = keys.iter().find_map(|k| state.limiter.blocked(k)) {
        return Err(ApiError::TooManyRequests(wait));
    }
    let row = sqlx::query("select id, password_hash, plan from users where email = $1")
        .bind(&email)
        .fetch_optional(&state.db)
        .await?;
    let stored = row.as_ref().map(|r| r.get::<String, _>("password_hash"));
    if !verify_password(state.hasher.clone(), stored, body.password).await? {
        for key in &keys {
            state.limiter.fail(key);
        }
        return Err(ApiError::InvalidCredentials);
    }
    state.limiter.clear(&keys[0]);
    let row = row.ok_or(ApiError::InvalidCredentials)?;
    let id: String = row.get("id");
    let user = most_types::UserId::new(&id);
    let (session_id, token) =
        create_session(&state, &user, &clean_device_name(body.device_name)).await?;
    Ok(Json(Grant {
        token,
        session_id,
        user: UserInfo {
            id,
            email,
            plan: enum_from_str(&row.get::<String, _>("plan")).unwrap_or(Plan::Free),
        },
    }))
}

async fn logout(State(state): State<AppState>, auth: AuthUser) -> Result<StatusCode, ApiError> {
    revoke_session(&state, &auth, &auth.session_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn me(State(state): State<AppState>, auth: AuthUser) -> Result<Json<UserInfo>, ApiError> {
    let email: String = sqlx::query("select email from users where id = $1")
        .bind(auth.user.as_str())
        .fetch_one(&state.db)
        .await?
        .get("email");
    Ok(Json(UserInfo {
        id: auth.user.to_string(),
        email,
        plan: auth.plan,
    }))
}

#[derive(Debug, Serialize)]
struct SessionInfo {
    id: String,
    device_name: String,
    created_at: i64,
    last_seen_at: i64,
    current: bool,
}

async fn list_sessions(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<Vec<SessionInfo>>, ApiError> {
    let rows = sqlx::query(
        "select id, device_name, created_at_ms, last_seen_at_ms from sessions \
         where user_id = $1 and revoked_at_ms is null and expires_at_ms > $2 \
         order by created_at_ms, id",
    )
    .bind(auth.user.as_str())
    .bind(now_ms())
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.iter()
            .map(|r| {
                let id: String = r.get("id");
                SessionInfo {
                    current: id == auth.session_id,
                    id,
                    device_name: r.get("device_name"),
                    created_at: r.get("created_at_ms"),
                    last_seen_at: r.get("last_seen_at_ms"),
                }
            })
            .collect(),
    ))
}

async fn end_session(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    revoke_session(&state, &auth, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn revoke_session(state: &AppState, auth: &AuthUser, id: &str) -> Result<(), ApiError> {
    let done = sqlx::query(
        "update sessions set revoked_at_ms = $3 \
         where id = $1 and user_id = $2 and revoked_at_ms is null",
    )
    .bind(id)
    .bind(auth.user.as_str())
    .bind(now_ms())
    .execute(&state.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(())
}

// ---- services and connections ----------------------------------------------------------

#[derive(Debug, Serialize)]
struct ServiceInfo {
    service: ServiceKind,
    /// Whether the user's plan includes this service.
    allowed: bool,
    capabilities: Capabilities,
    login_flows: Vec<LoginFlow>,
}

async fn list_services(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<Vec<ServiceInfo>>, ApiError> {
    Ok(Json(
        state
            .connectors_for(&auth.user)
            .await?
            .iter()
            .map(|c| ServiceInfo {
                service: c.service(),
                allowed: is_allowed(auth.plan, Feature::Service(c.service())),
                capabilities: c.capabilities(),
                login_flows: c.login_flows(),
            })
            .collect(),
    ))
}

/// Accounts with the live state from their connector when it knows the account.
async fn list_connections(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<Vec<ConnectedAccount>>, ApiError> {
    let mut accounts = connections::list(&state.db, &auth.user).await?;
    for account in &mut accounts {
        let Some(connector) = state.connector_for(&auth.user, account.service).await? else {
            continue;
        };
        if let Some(live) = connector.state(&account.id).await
            && live != account.state
        {
            connections::set_state(&state.db, &account.id, live).await?;
            account.state = live;
        }
    }
    Ok(Json(accounts))
}

#[derive(Debug, Deserialize)]
struct StartLogin {
    service: ServiceKind,
    flow: String,
}

#[derive(Debug, Serialize)]
struct LoginProgress {
    login: LoginId,
    step: LoginStep,
}

async fn start_login(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(body): Json<StartLogin>,
) -> Result<Json<LoginProgress>, ApiError> {
    if !is_allowed(auth.plan, Feature::Service(body.service)) {
        return Err(ApiError::PlanRequired);
    }
    let connector = state
        .connector_for(&auth.user, body.service)
        .await?
        .ok_or(ApiError::NotFound)?;
    let session = connector.start_login(&FlowId::new(body.flow)).await?;
    {
        let mut logins = state
            .logins
            .lock()
            .map_err(|_| ApiError::internal("poisoned lock"))?;
        logins.retain(|_, l| l.started.elapsed() < LOGIN_TTL);
        logins.insert(
            session.login.0.clone(),
            PendingLogin {
                user: auth.user.clone(),
                service: body.service,
                started: Instant::now(),
            },
        );
    }
    finish_if_complete(&state, &auth, body.service, &session.login, &session.step).await?;
    Ok(Json(LoginProgress {
        login: session.login,
        step: session.step,
    }))
}

#[derive(Debug, Deserialize)]
struct SubmitStep {
    #[serde(default)]
    input: LoginInput,
}

async fn submit_step(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(login): Path<String>,
    Json(body): Json<SubmitStep>,
) -> Result<Json<LoginStep>, ApiError> {
    let pending = {
        let logins = state
            .logins
            .lock()
            .map_err(|_| ApiError::internal("poisoned lock"))?;
        logins
            .get(&login)
            .filter(|l| l.user == auth.user && l.started.elapsed() < LOGIN_TTL)
            .cloned()
    }
    // A login of another user looks exactly like an unknown one.
    .ok_or(ApiError::Connector(
        most_connector::ConnectorError::UnknownLogin {
            login: login.clone(),
        },
    ))?;
    let connector = state
        .connector_for(&auth.user, pending.service)
        .await?
        .ok_or(ApiError::NotFound)?;
    let login_id = LoginId::new(login.clone());
    let result = connector.submit_step(&login_id, body.input).await;
    // A wrong value can be corrected on the same login; every other outcome ends it.
    let keep = matches!(
        &result,
        Ok(step) if !matches!(step, LoginStep::Complete { .. })
    ) || matches!(
        &result,
        Err(most_connector::ConnectorError::InvalidInput { .. })
    );
    if !keep && let Ok(mut logins) = state.logins.lock() {
        logins.remove(&login);
    }
    let step = result?;
    finish_if_complete(&state, &auth, pending.service, &login_id, &step).await?;
    Ok(Json(step))
}

/// Saves the account and writes `account.connected` when a login step is `Complete`.
async fn finish_if_complete(
    state: &AppState,
    auth: &AuthUser,
    service: ServiceKind,
    login: &LoginId,
    step: &LoginStep,
) -> Result<(), ApiError> {
    let LoginStep::Complete { account } = step else {
        return Ok(());
    };
    if let Ok(mut logins) = state.logins.lock() {
        logins.remove(&login.0);
    }
    if account.service != service {
        return Err(ApiError::internal(
            "connector returned an account of another service",
        ));
    }
    connections::upsert(&state.db, &auth.user, account).await?;
    state.record(
        Event::now(EventKind::AccountConnected)
            .with_service(account.service)
            .with_account(account.id.clone())
            .with_actor(auth.user.clone()),
    );
    Ok(())
}

/// What to do with the stored message history of a disconnected account.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum History {
    #[default]
    Keep,
    Delete,
}

#[derive(Debug, Deserialize)]
struct DisconnectParams {
    #[serde(default)]
    history: History,
}

async fn disconnect(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<String>,
    Query(params): Query<DisconnectParams>,
) -> Result<StatusCode, ApiError> {
    let account_id = AccountId::new(id);
    let account = connections::get(&state.db, &auth.user, &account_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if let Some(connector) = state.connector_for(&auth.user, account.service).await? {
        match connector.disconnect(&account_id).await {
            // The connector already forgot it: still remove our side.
            Ok(()) | Err(most_connector::ConnectorError::UnknownAccount { .. }) => {}
            Err(e) => return Err(e.into()),
        }
    }
    // Deleting the row also deletes the encrypted token: access is revoked.
    connections::delete(&state.db, &auth.user, &account_id).await?;
    if params.history == History::Delete {
        connections::request_history_purge(&state.db, &auth.user, &account_id, account.service)
            .await?;
    }
    state.record(
        Event::now(EventKind::AccountDisconnected)
            .with_service(account.service)
            .with_account(account_id)
            .with_actor(auth.user.clone())
            .with_meta("history", enum_to_str(&params.history)),
    );
    Ok(StatusCode::NO_CONTENT)
}
