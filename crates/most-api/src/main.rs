use std::net::SocketAddr;
use std::sync::Arc;

use most_analytics::pg::PgEventSink;
use most_api::crypto::TokenCipher;
use most_api::{AppState, Connectors, migrate, router};
use most_connector::{MockConnector, ServiceKind};
use sqlx::postgres::PgPoolOptions;

const DEFAULT_ADDR: &str = "127.0.0.1:8080";

fn required(name: &str) -> std::io::Result<String> {
    std::env::var(name).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("environment variable {name} is required"),
        )
    })
}

fn invalid(error: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, error.to_string())
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let addr: SocketAddr = std::env::var("MOST_API_ADDR")
        .unwrap_or_else(|_| DEFAULT_ADDR.to_owned())
        .parse()
        .map_err(invalid)?;
    let database_url = required("DATABASE_URL")?;
    // Generate once with `openssl rand -base64 32` and keep it OUT of the database and the repo.
    let cipher = TokenCipher::from_base64(&required("MOST_API_SECRET_KEY")?).map_err(invalid)?;

    let db = PgPoolOptions::new()
        .max_connections(10)
        .connect(&database_url)
        .await
        .map_err(invalid)?;
    migrate(&db).await.map_err(invalid)?;

    // Real connectors (email, bridges) are registered here when they are integrated.
    // `MOST_API_DEV_MOCKS=1` registers scripted mocks so clients can be developed without them.
    let mut connectors = Connectors::new();
    if std::env::var("MOST_API_DEV_MOCKS").is_ok_and(|v| v == "1") {
        tracing::warn!("development mock connectors are enabled");
        for service in [
            ServiceKind::Email,
            ServiceKind::Telegram,
            ServiceKind::Slack,
        ] {
            connectors.register(Arc::new(MockConnector::new(service)));
        }
    }

    let state = AppState::new(
        db.clone(),
        Arc::new(PgEventSink::spawn(db)),
        connectors,
        cipher,
    );

    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("most-api listening on http://{addr}");
    axum::serve(listener, router(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
}
