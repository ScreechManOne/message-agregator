//! Thin HTTP client for the bridgev2 provisioning API.

use std::time::Duration;

use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::Value;

use most_connector::ConnectorError;

use crate::wire::{WireContacts, WireError, WireFlows, WireStep, WireWhoami};

const API_PATH: &str = "/_matrix/provision/v3";
const SHORT_TIMEOUT: Duration = Duration::from_secs(30);
/// Steps such as a QR scan are answered by the bridge only when the user acts.
/// A big contact list is read from the remote network and can take a while.
const CONTACTS_TIMEOUT: Duration = Duration::from_secs(90);
const WAIT_TIMEOUT: Duration = Duration::from_secs(150);

/// Client of one bridge for one Matrix user.
#[derive(Clone)]
pub struct ProvisioningClient {
    http: reqwest::Client,
    base_url: String,
    secret: String,
    matrix_user_id: String,
}

impl std::fmt::Debug for ProvisioningClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProvisioningClient")
            .field("base_url", &self.base_url)
            .field("matrix_user_id", &self.matrix_user_id)
            .field("secret", &"<redacted>")
            .finish()
    }
}

impl ProvisioningClient {
    /// Creates a client. `base_url` is the bridge address, for example
    /// `http://mautrix-telegram:29317`.
    pub fn new(base_url: &str, secret: &str, matrix_user_id: &str) -> Self {
        Self {
            http: reqwest::Client::new(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            secret: secret.to_owned(),
            matrix_user_id: matrix_user_id.to_owned(),
        }
    }

    /// Sends a request and returns the status with the raw body.
    async fn send(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<(StatusCode, Vec<u8>), ConnectorError> {
        let url = format!("{}{}{}", self.base_url, API_PATH, path);
        let mut req = self
            .http
            .request(method, url)
            .bearer_auth(&self.secret)
            .query(&[("user_id", self.matrix_user_id.as_str())])
            .query(query)
            .timeout(timeout);
        if let Some(body) = body {
            req = req.json(body);
        }
        let resp = req.send().await.map_err(|e| ConnectorError::Network {
            // reqwest errors never contain the bearer token, only the URL.
            message: e.without_url().to_string(),
        })?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(|e| ConnectorError::Network {
            message: e.without_url().to_string(),
        })?;
        Ok((status, bytes.to_vec()))
    }

    fn parse<T: DeserializeOwned>(status: StatusCode, bytes: Vec<u8>) -> Result<T, ConnectorError> {
        if status.is_success() {
            // Some endpoints (logout) answer with an empty or "{}" body.
            let bytes = if bytes.is_empty() {
                b"{}".to_vec()
            } else {
                bytes
            };
            return serde_json::from_slice(&bytes).map_err(|e| ConnectorError::Internal {
                message: format!("bad bridge response: {e}"),
            });
        }
        let err: WireError = serde_json::from_slice(&bytes).unwrap_or_default();
        Err(map_error(status, &err))
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<T, ConnectorError> {
        let (status, bytes) = self.send(method, path, &[], body, timeout).await?;
        Self::parse(status, bytes)
    }

    /// `GET /login/flows`.
    pub async fn flows(&self) -> Result<WireFlows, ConnectorError> {
        self.call(Method::GET, "/login/flows", None, SHORT_TIMEOUT)
            .await
    }

    /// `POST /login/start/{flow}`.
    pub async fn start(&self, flow: &str) -> Result<WireStep, ConnectorError> {
        let path = format!("/login/start/{flow}");
        self.call(Method::POST, &path, None, SHORT_TIMEOUT).await
    }

    /// `POST /login/step/{login}/{step}/{type}`.
    pub async fn step(
        &self,
        login_id: &str,
        step_id: &str,
        step_type: &str,
        body: &Value,
    ) -> Result<WireStep, ConnectorError> {
        let path = format!("/login/step/{login_id}/{step_id}/{step_type}");
        let timeout = if step_type == "display_and_wait" {
            WAIT_TIMEOUT
        } else {
            SHORT_TIMEOUT
        };
        self.call(Method::POST, &path, Some(body), timeout).await
    }

    /// `POST /logout/{login}`.
    pub async fn logout(&self, login_id: &str) -> Result<(), ConnectorError> {
        let path = format!("/logout/{login_id}");
        let _: Value = self.call(Method::POST, &path, None, SHORT_TIMEOUT).await?;
        Ok(())
    }

    /// `GET /contacts?login_id=...`: the contact list of one login.
    ///
    /// `Ok(None)` means the network connector of the bridge cannot list contacts (the bridge
    /// answers `M_UNRECOGNIZED`); that is normal for some networks, not a failure.
    pub async fn contacts(&self, login_id: &str) -> Result<Option<WireContacts>, ConnectorError> {
        let (status, bytes) = self
            .send(
                Method::GET,
                "/contacts",
                &[("login_id", login_id)],
                None,
                CONTACTS_TIMEOUT,
            )
            .await?;
        if !status.is_success() {
            let err: WireError = serde_json::from_slice(&bytes).unwrap_or_default();
            if err.errcode.eq_ignore_ascii_case("M_UNRECOGNIZED") {
                return Ok(None);
            }
        }
        Self::parse(status, bytes).map(Some)
    }

    /// `GET /whoami`: bridge info and the logins of this user with their states.
    pub async fn whoami(&self) -> Result<WireWhoami, ConnectorError> {
        self.call(Method::GET, "/whoami", None, SHORT_TIMEOUT).await
    }
}

/// Translates a bridge error answer to a [`ConnectorError`].
pub fn map_error(status: StatusCode, err: &WireError) -> ConnectorError {
    let message = if err.error.is_empty() {
        format!("bridge answered {status}")
    } else {
        err.error.clone()
    };
    let code = err.errcode.to_ascii_uppercase();
    if code.contains("BAD_CREDENTIALS") || code.contains("INVALID_CREDENTIALS") {
        return ConnectorError::BadCredentials;
    }
    match status {
        StatusCode::NOT_FOUND => ConnectorError::UnknownLogin { login: message },
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => {
            ConnectorError::InvalidInput { message }
        }
        StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT => {
            ConnectorError::Network { message }
        }
        // 401 and 403 mean the provisioning secret is wrong: a deployment fault, not a
        // fault of the user's credentials.
        _ => ConnectorError::Internal { message },
    }
}
