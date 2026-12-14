//! The Matrix side of an account: every Most account has a Matrix user on the same server.
//!
//! The user is created through the standard registration endpoint with the server's
//! registration token, which only this API knows. The username follows
//! [`most_types::matrix_username`], the same rule the desktop app uses to log in.

use std::sync::Arc;
use std::time::Duration;

use most_connector::Connector;
use most_types::ServiceKind;
use serde_json::{Value, json};

use crate::error::ApiError;

/// Creates and checks Matrix users on the homeserver.
#[derive(Debug, Clone)]
pub struct MatrixAdmin {
    http: reqwest::Client,
    homeserver: String,
    domain: String,
    registration_token: String,
}

impl MatrixAdmin {
    /// `homeserver` is the internal address (`http://tuwunel:6167`), `domain` the server name
    /// that ends Matrix ids, `registration_token` the server's registration token.
    pub fn new(
        homeserver: impl Into<String>,
        domain: impl Into<String>,
        registration_token: impl Into<String>,
    ) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_default();
        Self {
            http,
            homeserver: homeserver.into().trim_end_matches('/').to_owned(),
            domain: domain.into(),
            registration_token: registration_token.into(),
        }
    }

    /// Matrix user id of an email address, for example `@ann=40example.org:chat.example.org`.
    pub fn user_id(&self, email: &str) -> String {
        format!("@{}:{}", most_types::matrix_username(email), self.domain)
    }

    fn url(&self, path: &str) -> String {
        format!("{}/_matrix/client/v3/{path}", self.homeserver)
    }

    /// Creates the Matrix user of an account. A user that already exists is accepted only
    /// when `password` logs in to it, which adopts accounts made before the API existed.
    pub async fn ensure_user(&self, email: &str, password: &str) -> Result<(), ApiError> {
        let username = most_types::matrix_username(email);
        let body = |session: Option<&str>| {
            let mut auth = json!({
                "type": "m.login.registration_token",
                "token": self.registration_token,
            });
            if let Some(session) = session {
                auth["session"] = json!(session);
            }
            json!({
                "username": username,
                "password": password,
                "inhibit_login": true,
                "initial_device_display_name": "Most API",
                "auth": auth,
            })
        };
        let mut session: Option<String> = None;
        for _ in 0..2 {
            let response = self
                .http
                .post(self.url("register"))
                .json(&body(session.as_deref()))
                .send()
                .await
                .map_err(|e| ApiError::internal(format!("matrix register: {e}")))?;
            let status = response.status();
            let value: Value = response.json().await.unwrap_or(Value::Null);
            if status.is_success() {
                return Ok(());
            }
            if value.get("errcode").and_then(Value::as_str) == Some("M_USER_IN_USE") {
                return self.adopt(&username, password).await;
            }
            // Servers that insist on the two-step flow answer 401 with a session id.
            if status == reqwest::StatusCode::UNAUTHORIZED
                && session.is_none()
                && let Some(next) = value.get("session").and_then(Value::as_str)
            {
                session = Some(next.to_owned());
                continue;
            }
            return Err(ApiError::internal(format!(
                "matrix register failed: {status} {}",
                value.get("errcode").and_then(Value::as_str).unwrap_or("")
            )));
        }
        Err(ApiError::internal("matrix register did not finish"))
    }

    /// The user exists: the password must open it, otherwise the email is someone else's.
    async fn adopt(&self, username: &str, password: &str) -> Result<(), ApiError> {
        let response = self
            .http
            .post(self.url("login"))
            .json(&json!({
                "type": "m.login.password",
                "identifier": { "type": "m.id.user", "user": username },
                "password": password,
                "initial_device_display_name": "Most API check",
            }))
            .send()
            .await
            .map_err(|e| ApiError::internal(format!("matrix login: {e}")))?;
        if response.status().is_success() {
            // The check created a device that nobody uses: log it out again.
            if let Ok(value) = response.json::<Value>().await
                && let Some(token) = value.get("access_token").and_then(Value::as_str)
            {
                let _ = self
                    .http
                    .post(self.url("logout"))
                    .bearer_auth(token)
                    .send()
                    .await;
            }
            Ok(())
        } else {
            Err(ApiError::EmailTaken)
        }
    }
}

/// Connectors that act on behalf of one Matrix user, such as the bridges: the registry keeps
/// one instance per user and service.
pub trait UserConnectors: Send + Sync + std::fmt::Debug {
    /// Services this source offers.
    fn services(&self) -> Vec<ServiceKind>;
    /// The connector of `service` for the account with this email address.
    fn connector(&self, email: &str, service: ServiceKind) -> Option<Arc<dyn Connector>>;
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::routing::post;
    use axum::{Json, Router};
    use serde_json::{Value, json};

    use super::*;

    type Calls = Arc<Mutex<Vec<String>>>;

    /// A fake homeserver: `register` answers like the given script, `login` accepts one password.
    async fn serve(user_exists: bool) -> (String, Calls) {
        let calls = Calls::default();
        let app = Router::new()
            .route(
                "/_matrix/client/v3/register",
                post(
                    move |State(calls): State<Calls>, Json(body): Json<Value>| async move {
                        let session = body["auth"]["session"].as_str().map(str::to_owned);
                        calls.lock().unwrap().push(format!(
                            "register {} {}",
                            body["username"].as_str().unwrap_or(""),
                            body["auth"]["token"].as_str().unwrap_or("")
                        ));
                        if user_exists {
                            return (
                                StatusCode::BAD_REQUEST,
                                Json(json!({"errcode": "M_USER_IN_USE"})),
                            );
                        }
                        match session {
                            None => (
                                StatusCode::UNAUTHORIZED,
                                Json(json!({"session": "s1", "flows": []})),
                            ),
                            Some(_) => (StatusCode::OK, Json(json!({"user_id": "@x:test"}))),
                        }
                    },
                ),
            )
            .route(
                "/_matrix/client/v3/login",
                post(
                    |State(calls): State<Calls>, Json(body): Json<Value>| async move {
                        calls.lock().unwrap().push("login".into());
                        if body["password"] == "right" {
                            (StatusCode::OK, Json(json!({"access_token": "t"})))
                        } else {
                            (
                                StatusCode::FORBIDDEN,
                                Json(json!({"errcode": "M_FORBIDDEN"})),
                            )
                        }
                    },
                ),
            )
            .route(
                "/_matrix/client/v3/logout",
                post(|State(calls): State<Calls>| async move {
                    calls.lock().unwrap().push("logout".into());
                    Json(json!({}))
                }),
            )
            .with_state(calls.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), calls)
    }

    #[tokio::test]
    async fn new_user_registers_with_the_token_in_two_steps() {
        let (url, calls) = serve(false).await;
        let admin = MatrixAdmin::new(url, "chat.test", "tok");
        admin.ensure_user("Ann@Example.org", "pw").await.unwrap();
        assert_eq!(
            *calls.lock().unwrap(),
            [
                "register ann=40example.org tok",
                "register ann=40example.org tok"
            ]
        );
        assert_eq!(
            admin.user_id("Ann@Example.org"),
            "@ann=40example.org:chat.test"
        );
    }

    #[tokio::test]
    async fn existing_user_is_adopted_only_with_the_right_password() {
        let (url, calls) = serve(true).await;
        let admin = MatrixAdmin::new(url, "chat.test", "tok");
        admin.ensure_user("a@b.test", "right").await.unwrap();
        assert!(calls.lock().unwrap().contains(&"logout".to_owned()));
        let denied = admin.ensure_user("a@b.test", "wrong").await;
        assert!(matches!(denied, Err(ApiError::EmailTaken)));
    }
}
