//! Storage of connected accounts and their encrypted service tokens.

use most_connector::{AccountId, ConnectedAccount, ConnectionState, ServiceKind};
use most_types::{TimestampMs, UserId};
use sqlx::{PgPool, Row, postgres::PgRow};

use crate::crypto::TokenCipher;
use crate::error::ApiError;
use crate::util::{enum_to_str, now_ms, service_from_db, state_from_db};

fn account_from_row(row: &PgRow) -> Result<ConnectedAccount, ApiError> {
    Ok(ConnectedAccount {
        id: AccountId::new(row.get::<String, _>("id")),
        service: service_from_db(&row.get::<String, _>("service"))?,
        label: row.get("label"),
        state: state_from_db(&row.get::<String, _>("state")),
        connected_at: TimestampMs(row.get("connected_at_ms")),
    })
}

/// Accounts of a user, oldest connection first.
pub async fn list(db: &PgPool, user: &UserId) -> Result<Vec<ConnectedAccount>, ApiError> {
    let rows = sqlx::query(
        "select id, service, label, state, connected_at_ms from connections \
         where user_id = $1 order by connected_at_ms, id",
    )
    .bind(user.as_str())
    .fetch_all(db)
    .await?;
    rows.iter().map(account_from_row).collect()
}

/// One account of a user, `None` when it does not exist or belongs to someone else.
pub async fn get(
    db: &PgPool,
    user: &UserId,
    account: &AccountId,
) -> Result<Option<ConnectedAccount>, ApiError> {
    let row = sqlx::query(
        "select id, service, label, state, connected_at_ms from connections \
         where user_id = $1 and id = $2",
    )
    .bind(user.as_str())
    .bind(account.as_str())
    .fetch_optional(db)
    .await?;
    row.as_ref().map(account_from_row).transpose()
}

/// Saves a finished login. Logging in again to the same account refreshes it.
///
/// Fails with a conflict when the account id already belongs to another user.
pub(crate) async fn upsert(
    db: &PgPool,
    user: &UserId,
    account: &ConnectedAccount,
) -> Result<(), ApiError> {
    let now = now_ms();
    let done = sqlx::query(
        "insert into connections (id, user_id, service, label, state, connected_at_ms, updated_at_ms) \
         values ($1, $2, $3, $4, $5, $6, $6) \
         on conflict (id) do update set label = excluded.label, state = excluded.state, \
             updated_at_ms = excluded.updated_at_ms \
             where connections.user_id = excluded.user_id",
    )
    .bind(account.id.as_str())
    .bind(user.as_str())
    .bind(enum_to_str(&account.service))
    .bind(&account.label)
    .bind(enum_to_str(&account.state))
    .bind(now)
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::Conflict(
            "this account is already connected by another user".into(),
        ));
    }
    Ok(())
}

pub(crate) async fn set_state(
    db: &PgPool,
    account: &AccountId,
    state: ConnectionState,
) -> Result<(), ApiError> {
    sqlx::query("update connections set state = $2, updated_at_ms = $3 where id = $1")
        .bind(account.as_str())
        .bind(enum_to_str(&state))
        .bind(now_ms())
        .execute(db)
        .await?;
    Ok(())
}

/// Removes an account and its stored token. Returns whether it existed.
pub(crate) async fn delete(
    db: &PgPool,
    user: &UserId,
    account: &AccountId,
) -> Result<Option<ServiceKind>, ApiError> {
    let row =
        sqlx::query("delete from connections where user_id = $1 and id = $2 returning service")
            .bind(user.as_str())
            .bind(account.as_str())
            .fetch_optional(db)
            .await?;
    row.map(|r| service_from_db(&r.get::<String, _>("service")))
        .transpose()
}

pub(crate) async fn request_history_purge(
    db: &PgPool,
    user: &UserId,
    account: &AccountId,
    service: ServiceKind,
) -> Result<(), ApiError> {
    sqlx::query(
        "insert into history_purge_requests (user_id, account_id, service, requested_at_ms) \
         values ($1, $2, $3, $4)",
    )
    .bind(user.as_str())
    .bind(account.as_str())
    .bind(enum_to_str(&service))
    .bind(now_ms())
    .execute(db)
    .await?;
    Ok(())
}

/// Stores the service token of an account, encrypted. Used by the code that finishes a login
/// for connectors that hand a token to the API server.
pub async fn set_secret(
    db: &PgPool,
    cipher: &TokenCipher,
    account: &AccountId,
    secret: &[u8],
) -> Result<(), ApiError> {
    let sealed = cipher.encrypt(account.as_str(), secret)?;
    let done =
        sqlx::query("update connections set secret_enc = $2, updated_at_ms = $3 where id = $1")
            .bind(account.as_str())
            .bind(sealed)
            .bind(now_ms())
            .execute(db)
            .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(())
}

/// Reads and decrypts the service token of an account.
pub async fn get_secret(
    db: &PgPool,
    cipher: &TokenCipher,
    account: &AccountId,
) -> Result<Option<Vec<u8>>, ApiError> {
    let row = sqlx::query("select secret_enc from connections where id = $1")
        .bind(account.as_str())
        .fetch_optional(db)
        .await?;
    let Some(row) = row else {
        return Err(ApiError::NotFound);
    };
    let sealed: Option<Vec<u8>> = row.get("secret_enc");
    sealed
        .map(|bytes| cipher.decrypt(account.as_str(), &bytes))
        .transpose()
}
