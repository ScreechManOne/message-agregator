//! Most API server: accounts, device sessions, connections, plan checks and events.
//!
//! * [`router`] builds the HTTP API, documented in [`routes`].
//! * [`entitlements`] is the only place that decides what a plan includes.
//! * [`connections`] stores connected accounts; service tokens are encrypted by [`crypto`]
//!   with a key from the environment, never from the database.
//! * Events go through `most_analytics::EventSink`; production uses `PgEventSink` writing to
//!   the append-only `events` table.
//!
//! The database schema lives in `migrations/` and is applied with [`migrate`].

pub mod bridge_hub;
pub mod connections;
pub mod crypto;
pub mod entitlements;
pub mod error;
pub mod matrix;
pub mod routes;
pub mod state;

mod auth;
mod ratelimit;
mod util;

pub use auth::AuthUser;
pub use error::ApiError;
pub use routes::router;
pub use state::{AppState, Connectors};

/// Applies the database migrations.
pub async fn migrate(db: &sqlx::PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(db).await
}
