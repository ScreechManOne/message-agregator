use std::net::SocketAddr;
use std::sync::Arc;

use most_analytics::MemoryEventSink;
use most_api::{AppState, router};

const DEFAULT_ADDR: &str = "127.0.0.1:8080";

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let addr: SocketAddr = std::env::var("MOST_API_ADDR")
        .unwrap_or_else(|_| DEFAULT_ADDR.to_owned())
        .parse()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;

    // Stub sink until the PostgreSQL `events` table exists.
    let state = AppState {
        events: Arc::new(MemoryEventSink::default()),
    };

    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("most-api listening on http://{addr}");
    axum::serve(listener, router(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
}
