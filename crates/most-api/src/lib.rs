//! Most API server: accounts, connection wizard, rules and push.
//!
//! For now only the HTTP skeleton and the plan checks exist.

pub mod entitlements;

use std::sync::Arc;

use axum::{Router, routing::get};
use most_analytics::EventSink;

/// Shared state of the API server.
#[derive(Clone)]
pub struct AppState {
    pub events: Arc<dyn EventSink>,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState").finish_non_exhaustive()
    }
}

/// Builds the HTTP router.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .with_state(state)
}

async fn health() -> &'static str {
    "ok"
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use most_analytics::MemoryEventSink;
    use tower::ServiceExt;

    #[tokio::test]
    async fn health_returns_ok() {
        let state = AppState {
            events: Arc::new(MemoryEventSink::default()),
        };
        let response = router(state)
            .oneshot(Request::get("/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
}
