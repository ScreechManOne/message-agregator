//! Accounts, passwords and device sessions.

use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use most_types::UserId;
use sqlx::Row;

use crate::entitlements::Plan;
use crate::error::ApiError;
use crate::state::AppState;
use crate::util::{enum_from_str, new_id, now_ms, random_bytes, token_hash};

/// A session lives this long after its last use.
pub(crate) const SESSION_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;

pub(crate) const MIN_PASSWORD_CHARS: usize = 8;
pub(crate) const MAX_PASSWORD_CHARS: usize = 256;

/// The signed-in user and device of a request. Handlers take it as an argument to require
/// authentication.
#[derive(Debug, Clone)]
pub struct AuthUser {
    /// The user.
    pub user: UserId,
    /// The current device session.
    pub session_id: String,
    /// The user's plan, read fresh on every request.
    pub plan: Plan,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| {
                let (scheme, token) = v.split_once(' ')?;
                scheme
                    .eq_ignore_ascii_case("bearer")
                    .then_some(token.trim())
            })
            .filter(|t| !t.is_empty())
            .ok_or(ApiError::Unauthorized)?;
        let now = now_ms();
        let row = sqlx::query(
            "update sessions s set last_seen_at_ms = $2, expires_at_ms = $3 \
             from users u \
             where u.id = s.user_id and s.token_hash = $1 \
               and s.revoked_at_ms is null and s.expires_at_ms > $2 \
             returning s.id, s.user_id, u.plan",
        )
        .bind(token_hash(token))
        .bind(now)
        .bind(now + SESSION_TTL_MS)
        .fetch_optional(&state.db)
        .await?
        .ok_or(ApiError::Unauthorized)?;
        let plan: String = row.get("plan");
        Ok(Self {
            user: UserId::new(row.get::<String, _>("user_id")),
            session_id: row.get("id"),
            plan: enum_from_str(&plan).unwrap_or(Plan::Free),
        })
    }
}

/// Lower-cases and validates an email address (shape only; no mail is sent).
pub(crate) fn normalize_email(email: &str) -> Result<String, ApiError> {
    let email = email.trim().to_lowercase();
    let valid = email.len() <= 254
        && email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !email.chars().any(|c| c.is_whitespace() || c.is_control())
                && email.matches('@').count() == 1
        });
    if valid {
        Ok(email)
    } else {
        Err(ApiError::Validation("email address is not valid".into()))
    }
}

pub(crate) fn check_password(password: &str) -> Result<(), ApiError> {
    let chars = password.chars().count();
    if !(MIN_PASSWORD_CHARS..=MAX_PASSWORD_CHARS).contains(&chars) {
        return Err(ApiError::Validation(format!(
            "password must be {MIN_PASSWORD_CHARS} to {MAX_PASSWORD_CHARS} characters"
        )));
    }
    Ok(())
}

/// Hashes a password with Argon2id on a blocking thread.
pub(crate) async fn hash_password(
    hasher: std::sync::Arc<Argon2<'static>>,
    password: String,
) -> Result<String, ApiError> {
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::encode_b64(&random_bytes::<16>()?)
            .map_err(|e| ApiError::internal(format!("salt: {e}")))?;
        hasher
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(|e| ApiError::internal(format!("hash: {e}")))
    })
    .await
    .map_err(ApiError::internal)?
}

/// Checks a password against a stored hash on a blocking thread.
///
/// When `stored` is `None` (unknown email) a dummy hash is checked instead, so the response
/// time does not reveal whether the email exists.
pub(crate) async fn verify_password(
    hasher: std::sync::Arc<Argon2<'static>>,
    stored: Option<String>,
    password: String,
) -> Result<bool, ApiError> {
    tokio::task::spawn_blocking(move || {
        let known = stored.is_some();
        let hash = match stored {
            Some(hash) => hash,
            None => dummy_hash(&hasher)?,
        };
        let parsed = PasswordHash::new(&hash).map_err(|e| ApiError::internal(format!("{e}")))?;
        let ok = Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok();
        Ok(ok && known)
    })
    .await
    .map_err(ApiError::internal)?
}

fn dummy_hash(hasher: &Argon2<'static>) -> Result<String, ApiError> {
    let salt =
        SaltString::encode_b64(&[0u8; 16]).map_err(|e| ApiError::internal(format!("salt: {e}")))?;
    hasher
        .hash_password(b"dummy password for timing", &salt)
        .map(|h| h.to_string())
        .map_err(|e| ApiError::internal(format!("hash: {e}")))
}

/// Creates a session for `user` and returns `(session_id, bearer_token)`.
pub(crate) async fn create_session(
    state: &AppState,
    user: &UserId,
    device_name: &str,
) -> Result<(String, String), ApiError> {
    let token = {
        use base64::Engine;
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes::<32>()?)
    };
    let id = new_id("ses")?;
    let now = now_ms();
    sqlx::query(
        "insert into sessions (id, user_id, token_hash, device_name, created_at_ms, \
         last_seen_at_ms, expires_at_ms) values ($1, $2, $3, $4, $5, $5, $6)",
    )
    .bind(&id)
    .bind(user.as_str())
    .bind(token_hash(&token))
    .bind(device_name)
    .bind(now)
    .bind(now + SESSION_TTL_MS)
    .execute(&state.db)
    .await?;
    Ok((id, token))
}

pub(crate) fn clean_device_name(name: Option<String>) -> String {
    let name = name.unwrap_or_default();
    let name: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    if name.is_empty() {
        "unknown device".to_owned()
    } else {
        name
    }
}
