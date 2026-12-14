//! PostgreSQL [`Store`].

use async_trait::async_trait;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};

use super::{AuthKind, LoginRecord, MailMeta, MessageRecord, RoomRecord, ServerSpec, Store};
use crate::error::{BridgeError, Result};

/// A [`Store`] in PostgreSQL. The schema is created by [`PgStore::migrate`].
#[derive(Debug, Clone)]
pub struct PgStore {
    pool: PgPool,
}

impl PgStore {
    /// Wraps a pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Applies the migrations of this crate.
    pub async fn migrate(&self) -> Result<()> {
        sqlx::migrate!("./migrations")
            .run(&self.pool)
            .await
            .map_err(|e| BridgeError::Store(e.to_string()))
    }
}

fn json<T: serde::de::DeserializeOwned>(row: &PgRow, col: &str) -> Result<T> {
    let v: sqlx::types::Json<T> = row.try_get(col)?;
    Ok(v.0)
}

fn login_of(row: &PgRow) -> Result<LoginRecord> {
    let kind: String = row.try_get("auth_kind")?;
    Ok(LoginRecord {
        login_id: row.try_get("login_id")?,
        owner: row.try_get("owner")?,
        address: row.try_get("address")?,
        display_name: row.try_get("display_name")?,
        imap: json::<ServerSpec>(row, "imap")?,
        smtp: json::<ServerSpec>(row, "smtp")?,
        auth: AuthKind::parse(&kind)
            .ok_or_else(|| BridgeError::Store(format!("unknown auth kind {kind}")))?,
        secret: row.try_get("secret")?,
    })
}

fn room_of(row: &PgRow) -> Result<RoomRecord> {
    Ok(RoomRecord {
        login_id: row.try_get("login_id")?,
        conv_key: row.try_get("conv_key")?,
        room_id: row.try_get("room_id")?,
        subject: row.try_get("subject")?,
    })
}

fn message_of(row: &PgRow) -> Result<MessageRecord> {
    Ok(MessageRecord {
        login_id: row.try_get("login_id")?,
        message_id: row.try_get("message_id")?,
        room_id: row.try_get("room_id")?,
        event_id: row.try_get("event_id")?,
        meta: json::<MailMeta>(row, "meta")?,
    })
}

#[async_trait]
impl Store for PgStore {
    async fn put_login(&self, l: &LoginRecord) -> Result<()> {
        sqlx::query(
            "INSERT INTO logins (login_id, owner, address, display_name, imap, smtp, auth_kind, secret)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (login_id) DO UPDATE SET owner = $2, address = $3, display_name = $4,
               imap = $5, smtp = $6, auth_kind = $7, secret = $8",
        )
        .bind(&l.login_id)
        .bind(&l.owner)
        .bind(&l.address)
        .bind(&l.display_name)
        .bind(sqlx::types::Json(&l.imap))
        .bind(sqlx::types::Json(&l.smtp))
        .bind(l.auth.as_str())
        .bind(&l.secret)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn login(&self, login_id: &str) -> Result<Option<LoginRecord>> {
        let row = sqlx::query("SELECT * FROM logins WHERE login_id = $1")
            .bind(login_id)
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(login_of).transpose()
    }

    async fn logins(&self) -> Result<Vec<LoginRecord>> {
        let rows = sqlx::query("SELECT * FROM logins ORDER BY login_id")
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(login_of).collect()
    }

    async fn delete_login(&self, login_id: &str) -> Result<()> {
        sqlx::query("DELETE FROM logins WHERE login_id = $1")
            .bind(login_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn room(&self, login_id: &str, conv_key: &str) -> Result<Option<RoomRecord>> {
        let row = sqlx::query("SELECT * FROM rooms WHERE login_id = $1 AND conv_key = $2")
            .bind(login_id)
            .bind(conv_key)
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(room_of).transpose()
    }

    async fn room_by_id(&self, room_id: &str) -> Result<Option<RoomRecord>> {
        let row = sqlx::query("SELECT * FROM rooms WHERE room_id = $1 LIMIT 1")
            .bind(room_id)
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(room_of).transpose()
    }

    async fn put_room(&self, r: &RoomRecord) -> Result<()> {
        sqlx::query(
            "INSERT INTO rooms (login_id, conv_key, room_id, subject) VALUES ($1, $2, $3, $4)
             ON CONFLICT (login_id, conv_key) DO UPDATE SET room_id = $3, subject = $4",
        )
        .bind(&r.login_id)
        .bind(&r.conv_key)
        .bind(&r.room_id)
        .bind(&r.subject)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn room_of_messages(
        &self,
        login_id: &str,
        message_ids: &[String],
    ) -> Result<Option<String>> {
        if message_ids.is_empty() {
            return Ok(None);
        }
        let row = sqlx::query(
            "SELECT room_id FROM messages WHERE login_id = $1 AND message_id = ANY($2)
             ORDER BY seq DESC LIMIT 1",
        )
        .bind(login_id)
        .bind(message_ids)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| r.try_get("room_id")).transpose()?)
    }

    async fn put_message(&self, m: &MessageRecord) -> Result<bool> {
        let done = sqlx::query(
            "INSERT INTO messages (login_id, message_id, room_id, event_id, incoming, meta)
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (login_id, message_id) DO NOTHING",
        )
        .bind(&m.login_id)
        .bind(&m.message_id)
        .bind(&m.room_id)
        .bind(&m.event_id)
        .bind(m.meta.incoming)
        .bind(sqlx::types::Json(&m.meta))
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    async fn message(&self, login_id: &str, message_id: &str) -> Result<Option<MessageRecord>> {
        let row = sqlx::query("SELECT * FROM messages WHERE login_id = $1 AND message_id = $2")
            .bind(login_id)
            .bind(message_id)
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(message_of).transpose()
    }

    async fn message_by_event(
        &self,
        room_id: &str,
        event_id: &str,
    ) -> Result<Option<MessageRecord>> {
        let row =
            sqlx::query("SELECT * FROM messages WHERE room_id = $1 AND event_id = $2 LIMIT 1")
                .bind(room_id)
                .bind(event_id)
                .fetch_optional(&self.pool)
                .await?;
        row.as_ref().map(message_of).transpose()
    }

    async fn last_incoming(&self, room_id: &str) -> Result<Option<MessageRecord>> {
        let row = sqlx::query(
            "SELECT * FROM messages WHERE room_id = $1 AND incoming ORDER BY seq DESC LIMIT 1",
        )
        .bind(room_id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(message_of).transpose()
    }

    async fn claim_event(&self, event_id: &str) -> Result<bool> {
        let done =
            sqlx::query("INSERT INTO handled_events (event_id) VALUES ($1) ON CONFLICT DO NOTHING")
                .bind(event_id)
                .execute(&self.pool)
                .await?;
        Ok(done.rows_affected() > 0)
    }
}
