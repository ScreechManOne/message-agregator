//! API errors and their JSON form: `{"error": {"code": "...", "message": "..."}}`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use most_connector::ConnectorError;
use serde::Serialize;

/// Error returned by every handler.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// The request body or a parameter is invalid.
    #[error("{0}")]
    Validation(String),
    /// No valid session token.
    #[error("authentication required")]
    Unauthorized,
    /// Wrong email or password. Deliberately does not say which.
    #[error("wrong email or password")]
    InvalidCredentials,
    /// The email is already registered.
    #[error("this email is already registered")]
    EmailTaken,
    /// The object does not exist or belongs to another user.
    #[error("not found")]
    NotFound,
    /// The object conflicts with an existing one.
    #[error("{0}")]
    Conflict(String),
    /// The user's plan does not include the requested feature.
    #[error("your plan does not include this feature")]
    PlanRequired,
    /// A connector refused or failed.
    #[error(transparent)]
    Connector(#[from] ConnectorError),
    /// Too many wrong passwords; try again after the given number of seconds.
    #[error("too many attempts, try again later")]
    TooManyRequests(u64),
    /// Unexpected failure. The details go to the log, never to the client.
    #[error("internal error")]
    Internal(String),
}

impl ApiError {
    /// Builds an [`ApiError::Internal`] from any displayable cause.
    pub fn internal(cause: impl std::fmt::Display) -> Self {
        Self::Internal(cause.to_string())
    }

    fn parts(&self) -> (StatusCode, &'static str, String) {
        use ConnectorError as C;
        match self {
            Self::Validation(m) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_request",
                m.clone(),
            ),
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized", self.to_string()),
            Self::InvalidCredentials => (
                StatusCode::UNAUTHORIZED,
                "invalid_credentials",
                self.to_string(),
            ),
            Self::TooManyRequests(_) => (
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_requests",
                self.to_string(),
            ),
            Self::EmailTaken => (StatusCode::CONFLICT, "email_taken", self.to_string()),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found", self.to_string()),
            Self::Conflict(m) => (StatusCode::CONFLICT, "conflict", m.clone()),
            Self::PlanRequired => (StatusCode::FORBIDDEN, "plan_required", self.to_string()),
            Self::Connector(e) => match e {
                C::UnknownFlow { .. } => (StatusCode::NOT_FOUND, "unknown_flow", e.to_string()),
                C::UnknownLogin { .. } => (StatusCode::NOT_FOUND, "unknown_login", e.to_string()),
                C::UnknownAccount { .. } => {
                    (StatusCode::NOT_FOUND, "unknown_account", e.to_string())
                }
                C::InvalidInput { .. } => (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "invalid_input",
                    e.to_string(),
                ),
                C::BadCredentials => (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "bad_service_credentials",
                    e.to_string(),
                ),
                C::Network { .. } => (
                    StatusCode::BAD_GATEWAY,
                    "service_unreachable",
                    "the service is unreachable".to_owned(),
                ),
                C::Internal { .. } => (
                    StatusCode::BAD_GATEWAY,
                    "connector_error",
                    "the connector failed".to_owned(),
                ),
            },
            Self::Internal(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                self.to_string(),
            ),
        }
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        Self::Internal(format!("database: {error}"))
    }
}

#[derive(Serialize)]
struct Body {
    error: Detail,
}

#[derive(Serialize)]
struct Detail {
    code: &'static str,
    message: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match &self {
            Self::Internal(cause) => tracing::error!(%cause, "internal error"),
            Self::Connector(
                e @ (ConnectorError::Internal { .. } | ConnectorError::Network { .. }),
            ) => {
                tracing::warn!(error = %e, "connector failure")
            }
            _ => {}
        }
        let retry_after = match &self {
            Self::TooManyRequests(seconds) => Some(*seconds),
            _ => None,
        };
        let (status, code, message) = self.parts();
        let mut response = (
            status,
            Json(Body {
                error: Detail { code, message },
            }),
        )
            .into_response();
        if let Some(seconds) = retry_after
            && let Ok(value) = axum::http::HeaderValue::from_str(&seconds.to_string())
        {
            response
                .headers_mut()
                .insert(axum::http::header::RETRY_AFTER, value);
        }
        response
    }
}
