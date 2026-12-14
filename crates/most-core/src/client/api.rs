//! Client of the Most API (`most-api`): accounts and messenger connections.
//!
//! The API lives next to the Matrix homeserver, behind the same address under `/api`
//! (see `deploy/config/caddy`). Messenger logins go through it because the bridges' secrets
//! stay on the server. The session token is kept by the core next to the Matrix session.

use std::sync::RwLock;
use std::time::Duration;

use most_connector::{FlowId, LoginId, LoginInput, LoginSession, LoginStep};
use most_types::{AccountId, ConnectedAccount, ServiceKind};
use serde::Deserialize;
use serde_json::json;

use crate::api::{CoreError, CoreErrorCode, CoreResult};

const TIMEOUT: Duration = Duration::from_secs(30);

/// HTTP client of the Most API of one server.
#[derive(Debug)]
pub struct ApiClient {
    http: reqwest::Client,
    base: String,
    token: RwLock<Option<String>>,
}

#[derive(Deserialize)]
struct Grant {
    token: String,
}

#[derive(Deserialize)]
struct ErrorBody {
    error: ErrorDetail,
}

#[derive(Deserialize)]
struct ErrorDetail {
    code: String,
    message: String,
}

/// Maps an API error code to a core error.
fn map_error(status: reqwest::StatusCode, body: &str) -> CoreError {
    let detail = serde_json::from_str::<ErrorBody>(body)
        .ok()
        .map(|b| b.error);
    let (code, message) = match detail {
        Some(d) => (d.code, d.message),
        None => (String::new(), format!("the Most server answered {status}")),
    };
    let kind = match code.as_str() {
        "unauthorized" | "invalid_credentials" => CoreErrorCode::NotLoggedIn,
        "not_found" | "unknown_flow" | "unknown_login" | "unknown_account" => {
            CoreErrorCode::NotFound
        }
        "invalid_request" | "invalid_input" | "email_taken" | "conflict" => {
            CoreErrorCode::InvalidInput
        }
        "plan_required" => CoreErrorCode::Unsupported,
        "bad_service_credentials" | "connector_error" => CoreErrorCode::Connector,
        "service_unreachable" => CoreErrorCode::Network,
        _ if status.is_server_error() => CoreErrorCode::Network,
        _ => CoreErrorCode::Internal,
    };
    CoreError::new(kind, message)
}

impl ApiClient {
    /// Client for the API under `server_url`, with an optional saved token.
    pub fn new(server_url: &str, token: Option<String>) -> CoreResult<Self> {
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .build()
            .map_err(|e| CoreError::new(CoreErrorCode::Internal, e.to_string()))?;
        Ok(Self {
            http,
            base: format!("{}/api", server_url.trim_end_matches('/')),
            token: RwLock::new(token),
        })
    }

    /// The current session token, to save it.
    pub fn token(&self) -> Option<String> {
        self.token.read().ok().and_then(|t| t.clone())
    }

    async fn send<T: serde::de::DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
    ) -> CoreResult<T> {
        let response = request
            .send()
            .await
            .map_err(|e| CoreError::new(CoreErrorCode::Network, e.without_url().to_string()))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|e| CoreError::new(CoreErrorCode::Network, e.without_url().to_string()))?;
        if !status.is_success() {
            return Err(map_error(status, &body));
        }
        // An empty body (204) reads as JSON `null`.
        let body = if body.trim().is_empty() {
            "null"
        } else {
            &body
        };
        serde_json::from_str(body)
            .map_err(|e| CoreError::new(CoreErrorCode::Internal, e.to_string()))
    }

    fn authed(&self, request: reqwest::RequestBuilder) -> CoreResult<reqwest::RequestBuilder> {
        let token = self.token().ok_or_else(|| {
            CoreError::new(CoreErrorCode::NotLoggedIn, "Not logged in to the Most API")
        })?;
        Ok(request.bearer_auth(token))
    }

    /// Logs in to the API and keeps the token.
    pub async fn login(&self, email: &str, password: &str, device: &str) -> CoreResult<()> {
        self.grant("auth/login", email, password, device).await
    }

    /// Creates an account (and its Matrix user on the server) and keeps the token.
    pub async fn register(&self, email: &str, password: &str, device: &str) -> CoreResult<()> {
        self.grant("auth/register", email, password, device).await
    }

    async fn grant(&self, path: &str, email: &str, password: &str, device: &str) -> CoreResult<()> {
        let request = self
            .http
            .post(format!("{}/v1/{path}", self.base))
            .json(&json!({ "email": email, "password": password, "device_name": device }));
        let grant: Grant = self.send(request).await?;
        if let Ok(mut token) = self.token.write() {
            *token = Some(grant.token);
        }
        Ok(())
    }

    /// Ends the API session.
    pub async fn logout(&self) {
        if let Ok(request) = self.authed(self.http.post(format!("{}/v1/auth/logout", self.base))) {
            let _ = request.send().await;
        }
        if let Ok(mut token) = self.token.write() {
            *token = None;
        }
    }

    /// Messengers of the server with their login flows.
    pub async fn services(&self) -> CoreResult<Vec<crate::api::ServiceOffer>> {
        let request = self.authed(self.http.get(format!("{}/v1/services", self.base)))?;
        self.send(request).await
    }

    /// Connected messenger accounts.
    pub async fn connections(&self) -> CoreResult<Vec<ConnectedAccount>> {
        let request = self.authed(self.http.get(format!("{}/v1/connections", self.base)))?;
        self.send(request).await
    }

    /// Starts connecting a messenger.
    pub async fn start_login(
        &self,
        service: ServiceKind,
        flow: &FlowId,
    ) -> CoreResult<LoginSession> {
        let request = self
            .authed(
                self.http
                    .post(format!("{}/v1/connections/logins", self.base)),
            )?
            .json(&json!({ "service": service, "flow": flow.0 }));
        self.send(request).await
    }

    /// Sends the user's input to a running login.
    pub async fn submit_step(&self, login: &LoginId, input: &LoginInput) -> CoreResult<LoginStep> {
        let request = self
            .authed(self.http.post(format!(
                "{}/v1/connections/logins/{}/steps",
                self.base, login.0
            )))?
            .json(&json!({ "input": input }));
        self.send(request).await
    }

    /// Disconnects a messenger account.
    pub async fn disconnect(&self, account: &AccountId) -> CoreResult<()> {
        let request = self.authed(self.http.delete(format!(
            "{}/v1/connections/{}",
            self.base,
            account.as_str()
        )))?;
        self.send::<serde_json::Value>(request).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::{delete, get, post};
    use axum::{Json, Router};
    use serde_json::{Value, json};

    use super::*;

    async fn serve() -> String {
        let app = Router::new()
            .route(
                "/api/v1/auth/login",
                post(|Json(body): Json<Value>| async move {
                    if body["password"] == "pw" {
                        (StatusCode::OK, Json(json!({"token": "tok"})))
                    } else {
                        (
                            StatusCode::UNAUTHORIZED,
                            Json(
                                json!({"error": {"code": "invalid_credentials", "message": "no"}}),
                            ),
                        )
                    }
                }),
            )
            .route(
                "/api/v1/connections",
                get(|headers: HeaderMap| async move {
                    if headers.get("authorization").and_then(|v| v.to_str().ok())
                        == Some("Bearer tok")
                    {
                        (StatusCode::OK, Json(json!([])))
                    } else {
                        (
                            StatusCode::UNAUTHORIZED,
                            Json(json!({"error": {"code": "unauthorized", "message": "no"}})),
                        )
                    }
                }),
            )
            .route(
                "/api/v1/connections/{id}",
                delete(|| async { StatusCode::NO_CONTENT }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}/")
    }

    #[tokio::test]
    async fn login_keeps_the_token_and_errors_are_mapped() {
        let url = serve().await;
        let api = ApiClient::new(&url, None).unwrap();
        assert_eq!(
            api.connections().await.unwrap_err().code,
            CoreErrorCode::NotLoggedIn
        );
        let bad = api.login("a@b.c", "wrong", "pc").await.unwrap_err();
        assert_eq!(bad.code, CoreErrorCode::NotLoggedIn);
        assert!(api.token().is_none());
        api.login("a@b.c", "pw", "pc").await.unwrap();
        assert_eq!(api.token().as_deref(), Some("tok"));
        assert!(api.connections().await.unwrap().is_empty());
        api.disconnect(&AccountId::new("telegram:1")).await.unwrap();
    }

    #[tokio::test]
    async fn an_unreachable_server_is_a_network_error() {
        let api = ApiClient::new("http://127.0.0.1:1", Some("t".into())).unwrap();
        assert_eq!(
            api.connections().await.unwrap_err().code,
            CoreErrorCode::Network
        );
    }
}
