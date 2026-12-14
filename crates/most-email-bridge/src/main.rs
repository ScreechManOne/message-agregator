//! The `most-email-bridge` service. Settings come from the environment, see
//! [`most_email_bridge::config::Config::from_env`].

use std::sync::Arc;

use most_analytics::pg::PgEventSink;
use most_analytics::{EventSink, NoopSink};
use most_email_bridge::bridge::{Bridge, Parts, Settings};
use most_email_bridge::config::Config;
use most_email_bridge::discover::NetResolver;
use most_email_bridge::http::{App, router};
use most_email_bridge::matrix::Matrix;
use most_email_bridge::store::PgStore;
use sqlx::postgres::PgPoolOptions;

#[tokio::main]
async fn main() {
    if std::env::args().any(|a| a == "--healthcheck") {
        std::process::exit(healthcheck().await);
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,most_email_bridge=debug".into()),
        )
        .init();
    if let Err(e) = run().await {
        tracing::error!("fatal: {e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cfg = Config::from_env()?;

    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect(&cfg.database_url)
        .await?;
    let store = PgStore::new(pool);
    store.migrate().await?;

    let events: Arc<dyn EventSink> = match &cfg.analytics_database_url {
        Some(url) => {
            let pool = PgPoolOptions::new().max_connections(2).connect(url).await?;
            Arc::new(PgEventSink::spawn(pool))
        }
        None => Arc::new(NoopSink),
    };

    let bridge = Bridge::new(Parts {
        settings: Settings {
            naming: cfg.naming.clone(),
            backlog: cfg.backlog,
            max_logins_per_user: cfg.max_logins_per_user,
            oauth: cfg.oauth.clone(),
        },
        store: Arc::new(store),
        matrix: Matrix::new(&cfg.homeserver, &cfg.as_token, &cfg.naming.bot()),
        secret: cfg.secret_key.clone(),
        events,
        resolver: Arc::new(NetResolver::default()),
    });
    bridge.start().await?;

    let app = router(App::new(
        bridge.clone(),
        cfg.hs_token.clone(),
        cfg.provisioning_secret.clone(),
    ));
    let listener = tokio::net::TcpListener::bind(cfg.listen).await?;
    tracing::info!(listen = %cfg.listen, "email bridge is up");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown())
        .await?;
    bridge.shutdown().await;
    Ok(())
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = term => {}
    }
}

/// Used by the container health check: asks the running service on this machine.
async fn healthcheck() -> i32 {
    let listen = std::env::var("MOST_EMAIL_LISTEN").unwrap_or_else(|_| "0.0.0.0:29336".into());
    let port = listen.rsplit(':').next().unwrap_or("29336");
    let url = format!("http://127.0.0.1:{port}/_matrix/mau/live");
    match reqwest::get(url).await {
        Ok(r) if r.status().is_success() => 0,
        _ => 1,
    }
}
