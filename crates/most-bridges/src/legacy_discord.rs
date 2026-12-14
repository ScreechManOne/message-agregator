//! Client of the legacy provisioning API of mautrix-discord (`/_matrix/provision/v1`).
//!
//! mautrix-discord is not a bridgev2 bridge (checked at v0.7.7), so the shared v3 client does
//! not fit it. Its documented HTTP contract:
//!
//! * `GET  /v1/ping` answers `{"discord": {"id", "logged_in", "connected"}, ...}`.
//! * `POST /v1/login/token` takes `{"token": "..."}` and uses the token exactly as given, so a
//!   bot token needs the `Bot ` prefix added by the caller.
//! * `GET  /v1/login/qr` is a WebSocket. The bridge sends `{"code", "timeout"}` for every
//!   fresh QR code and ends with `{"success": true, "id", "username", "discriminator"}` or an
//!   error object. Closing the socket cancels the login.
//! * `POST /v1/logout` forgets the Discord session.
//!
//! Errors are `{"success": false, "error", "errcode"}`. Only the HTTP contract is used.

use std::time::Duration;

use futures_util::StreamExt;
use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest, http::HeaderValue};

use most_connector::ConnectorError;
use most_types::ConnectionState;

const API_PATH: &str = "/_matrix/provision/v1";
const SHORT_TIMEOUT: Duration = Duration::from_secs(60);
/// Connecting to Discord after the token is accepted can take a few retries in the bridge.
const TOKEN_LOGIN_TIMEOUT: Duration = Duration::from_secs(90);
/// How long the QR flow waits for the next message of the bridge.
pub const QR_WAIT_TIMEOUT: Duration = Duration::from_secs(150);

/// Error body of the legacy API.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LegacyError {
    /// Machine readable code such as `FI.MAU.DISCORD.LOGIN_FAILED`.
    #[serde(default)]
    pub errcode: String,
    /// Human readable text.
    #[serde(default)]
    pub error: String,
}

/// Successful login answer.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct LegacyLogin {
    /// Discord user id.
    #[serde(default)]
    pub id: String,
    /// Discord user name.
    #[serde(default)]
    pub username: String,
    /// Old style discriminator, `"0"` or empty for accounts with the new user names.
    #[serde(default)]
    pub discriminator: String,
}

impl LegacyLogin {
    /// Label of the account for the interface: `name` or `name#1234`.
    pub fn label(&self) -> String {
        let name = if self.username.is_empty() {
            self.id.clone()
        } else {
            self.username.clone()
        };
        match self.discriminator.as_str() {
            "" | "0" | "0000" => name,
            d => format!("{name}#{d}"),
        }
    }
}

/// `discord` object of the `ping` answer.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PingDiscord {
    /// Discord user id, empty when nobody is logged in.
    #[serde(default)]
    pub id: String,
    /// The bridge holds a Discord token.
    #[serde(default)]
    pub logged_in: bool,
    /// The gateway connection is up.
    #[serde(default)]
    pub connected: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Ping {
    #[serde(default)]
    discord: PingDiscord,
}

/// One message of the QR login WebSocket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrEvent {
    /// A QR code to show. Codes are renewed every `timeout` seconds.
    Code {
        /// Content of the QR code.
        code: String,
        /// Seconds the code stays valid.
        timeout: u64,
    },
    /// The user scanned and approved the code.
    Done(LegacyLogin),
    /// The bridge reported an error.
    Failed(ConnectorError),
    /// The connection closed without a result.
    Closed,
}

/// Parses a text frame of the QR WebSocket.
pub fn parse_qr_message(text: &str) -> Option<QrEvent> {
    let v: Value = serde_json::from_str(text).ok()?;
    if let Some(code) = v.get("code").and_then(Value::as_str) {
        let timeout = v.get("timeout").and_then(Value::as_u64).unwrap_or(120);
        return Some(QrEvent::Code {
            code: code.to_owned(),
            timeout,
        });
    }
    if v.get("success").and_then(Value::as_bool) == Some(true) {
        let login: LegacyLogin = serde_json::from_value(v).ok()?;
        return Some(QrEvent::Done(login));
    }
    let err: LegacyError = serde_json::from_value(v).ok()?;
    Some(QrEvent::Failed(map_error(None, &err)))
}

/// Translates an error answer of the legacy API to a [`ConnectorError`].
pub fn map_error(status: Option<StatusCode>, err: &LegacyError) -> ConnectorError {
    let message = if err.error.is_empty() {
        match status {
            Some(s) => format!("bridge answered {s}"),
            None => "bridge reported an error".to_owned(),
        }
    } else {
        err.error.clone()
    };
    match err.errcode.as_str() {
        // Discord refused the token or the QR approval.
        "FI.MAU.DISCORD.LOGIN_FAILED" | "FI.MAU.DISCORD.POST_LOGIN_CONNECTION_FAILED" => {
            ConnectorError::BadCredentials
        }
        "FI.MAU.DISCORD.ALREADY_LOGGED_IN" | "FI.MAU.DISCORD.ALREADY_CONNECTED" => {
            ConnectorError::InvalidInput { message }
        }
        "FI.MAU.DISCORD.LOGIN_PREPARE_FAILED" | "FI.MAU.DISCORD.LOGIN_CONN_FAILED" => {
            ConnectorError::Network { message }
        }
        "M_BAD_JSON" => ConnectorError::InvalidInput { message },
        _ => match status {
            Some(StatusCode::BAD_GATEWAY)
            | Some(StatusCode::SERVICE_UNAVAILABLE)
            | Some(StatusCode::GATEWAY_TIMEOUT) => ConnectorError::Network { message },
            // 401 means a wrong provisioning secret: a deployment fault.
            _ => ConnectorError::Internal { message },
        },
    }
}

/// Maps the `ping` answer of the bridge to a connection state.
pub fn connection_state(ping: &PingDiscord) -> ConnectionState {
    match (ping.logged_in, ping.connected) {
        (true, true) => ConnectionState::Connected,
        (true, false) => ConnectionState::TransientDisconnect,
        (false, _) => ConnectionState::BadCredentials,
    }
}

/// Client of one mautrix-discord bridge for one Matrix user.
#[derive(Clone)]
pub struct LegacyDiscordClient {
    http: reqwest::Client,
    base_url: String,
    secret: String,
    matrix_user_id: String,
}

impl std::fmt::Debug for LegacyDiscordClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LegacyDiscordClient")
            .field("base_url", &self.base_url)
            .field("matrix_user_id", &self.matrix_user_id)
            .field("secret", &"<redacted>")
            .finish()
    }
}

impl LegacyDiscordClient {
    /// Creates a client for the bridge at `base_url`, for example
    /// `http://mautrix-discord:29334`.
    pub fn new(base_url: &str, secret: &str, matrix_user_id: &str) -> Self {
        Self {
            http: reqwest::Client::new(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            secret: secret.to_owned(),
            matrix_user_id: matrix_user_id.to_owned(),
        }
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<T, ConnectorError> {
        let url = format!("{}{}{}", self.base_url, API_PATH, path);
        let mut req = self
            .http
            .request(method, url)
            .bearer_auth(&self.secret)
            .query(&[("user_id", self.matrix_user_id.as_str())])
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
        if status.is_success() {
            return serde_json::from_slice(&bytes).map_err(|e| ConnectorError::Internal {
                message: format!("bad bridge response: {e}"),
            });
        }
        let err: LegacyError = serde_json::from_slice(&bytes).unwrap_or_default();
        Err(map_error(Some(status), &err))
    }

    /// `GET /v1/ping`: login and gateway state of this user.
    pub async fn ping(&self) -> Result<PingDiscord, ConnectorError> {
        let ping: Ping = self.call(Method::GET, "/ping", None, SHORT_TIMEOUT).await?;
        Ok(ping.discord)
    }

    /// `POST /v1/login/token`. The token is sent as given, including a `Bot ` prefix.
    pub async fn token_login(&self, token: &str) -> Result<LegacyLogin, ConnectorError> {
        let body = json!({ "token": token });
        self.call(
            Method::POST,
            "/login/token",
            Some(&body),
            TOKEN_LOGIN_TIMEOUT,
        )
        .await
    }

    /// `POST /v1/logout`.
    pub async fn logout(&self) -> Result<(), ConnectorError> {
        let _: Value = self
            .call(Method::POST, "/logout", None, SHORT_TIMEOUT)
            .await?;
        Ok(())
    }

    /// Opens the QR login WebSocket and returns a stream of its events. Dropping the returned
    /// receiver closes the socket, which cancels the login in the bridge.
    pub async fn qr_login(&self) -> Result<mpsc::Receiver<QrEvent>, ConnectorError> {
        let ws_base = if let Some(rest) = self.base_url.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = self.base_url.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            self.base_url.clone()
        };
        let user: String = url_encode(&self.matrix_user_id);
        let url = format!("{ws_base}{API_PATH}/login/qr?user_id={user}");
        let mut request = url
            .into_client_request()
            .map_err(|e| ConnectorError::Internal {
                message: format!("bad bridge address: {e}"),
            })?;
        let auth = HeaderValue::from_str(&format!("Bearer {}", self.secret)).map_err(|_| {
            ConnectorError::Internal {
                message: "provisioning secret is not a valid header value".into(),
            }
        })?;
        request.headers_mut().insert("Authorization", auth);

        let (mut socket, _) =
            tokio::time::timeout(SHORT_TIMEOUT, tokio_tungstenite::connect_async(request))
                .await
                .map_err(|_| ConnectorError::Network {
                    message: "timeout connecting to the bridge".into(),
                })?
                .map_err(ws_error)?;

        let (tx, rx) = mpsc::channel(8);
        tokio::spawn(async move {
            loop {
                let next = tokio::select! {
                    msg = socket.next() => msg,
                    // The receiver is gone: the user cancelled. Dropping the socket closes it.
                    () = tx.closed() => return,
                };
                let event = match next {
                    Some(Ok(Message::Text(text))) => parse_qr_message(text.as_str()),
                    Some(Ok(Message::Close(_))) | None => Some(QrEvent::Closed),
                    Some(Ok(_)) => None,
                    Some(Err(e)) => Some(QrEvent::Failed(ws_error(e))),
                };
                let Some(event) = event else { continue };
                let last = matches!(
                    event,
                    QrEvent::Done(_) | QrEvent::Failed(_) | QrEvent::Closed
                );
                if tx.send(event).await.is_err() || last {
                    return;
                }
            }
        });
        Ok(rx)
    }
}

fn ws_error(e: tokio_tungstenite::tungstenite::Error) -> ConnectorError {
    use tokio_tungstenite::tungstenite::Error;
    match e {
        // The handshake was answered with a plain HTTP error, for example a wrong secret.
        Error::Http(resp) if resp.status() == StatusCode::UNAUTHORIZED => {
            ConnectorError::Internal {
                message: "bridge rejected the provisioning secret".into(),
            }
        }
        other => ConnectorError::Network {
            message: other.to_string(),
        },
    }
}

/// Percent-encodes a query value (Matrix ids contain `@` and `:`).
fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_messages_are_parsed() {
        assert_eq!(
            parse_qr_message(r#"{"code":"https://discord.com/ra/abc","timeout":120}"#),
            Some(QrEvent::Code {
                code: "https://discord.com/ra/abc".into(),
                timeout: 120
            })
        );
        assert_eq!(
            parse_qr_message(r#"{"success":true,"id":"1","username":"ivan","discriminator":"0"}"#),
            Some(QrEvent::Done(LegacyLogin {
                id: "1".into(),
                username: "ivan".into(),
                discriminator: "0".into()
            }))
        );
        assert_eq!(
            parse_qr_message(
                r#"{"success":false,"error":"Failed to log in","errcode":"FI.MAU.DISCORD.LOGIN_FAILED"}"#
            ),
            Some(QrEvent::Failed(ConnectorError::BadCredentials))
        );
        assert_eq!(parse_qr_message("not json"), None);
    }

    #[test]
    fn labels_hide_the_zero_discriminator() {
        let mut l = LegacyLogin {
            id: "7".into(),
            username: "ivan".into(),
            discriminator: "0".into(),
        };
        assert_eq!(l.label(), "ivan");
        l.discriminator = "1234".into();
        assert_eq!(l.label(), "ivan#1234");
        l.username.clear();
        l.discriminator.clear();
        assert_eq!(l.label(), "7");
    }

    #[test]
    fn query_values_are_encoded() {
        assert_eq!(url_encode("@a:example.org"), "%40a%3Aexample.org");
    }

    #[test]
    fn ping_maps_to_states() {
        let p = |logged_in, connected| PingDiscord {
            id: String::new(),
            logged_in,
            connected,
        };
        assert_eq!(connection_state(&p(true, true)), ConnectionState::Connected);
        assert_eq!(
            connection_state(&p(true, false)),
            ConnectionState::TransientDisconnect
        );
        assert_eq!(
            connection_state(&p(false, false)),
            ConnectionState::BadCredentials
        );
    }
}
