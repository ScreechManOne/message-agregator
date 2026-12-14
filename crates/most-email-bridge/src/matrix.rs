//! The application service side of the Matrix client-server API.
//!
//! Every call is made with the `as_token` and, to act as the bot or a ghost, with the
//! `user_id` query parameter (identity assertion). Identifiers and event contents are typed
//! with [ruma](https://docs.rs/ruma).

use std::time::Duration;

use reqwest::{Method, StatusCode};
use ruma::events::room::message::RoomMessageEventContent;
use ruma::{OwnedEventId, OwnedMxcUri, OwnedRoomId, OwnedUserId};
use serde_json::{Value, json};

const RETRIES: usize = 4;
const MAX_WAIT: Duration = Duration::from_secs(10);

/// A failed Matrix request.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{errcode} ({status}): {message}")]
pub struct MatrixError {
    /// HTTP status, 0 when the server could not be reached.
    pub status: u16,
    /// Matrix error code, `M_UNKNOWN` when absent.
    pub errcode: String,
    /// Human readable text.
    pub message: String,
}

impl MatrixError {
    fn network(e: reqwest::Error) -> Self {
        Self {
            status: 0,
            errcode: "M_NETWORK".into(),
            message: e.without_url().to_string(),
        }
    }

    /// True for `M_FORBIDDEN`.
    pub fn is_forbidden(&self) -> bool {
        self.errcode == "M_FORBIDDEN" || self.status == 403
    }
}

/// Client of one homeserver for one application service.
#[derive(Clone)]
pub struct Matrix {
    http: reqwest::Client,
    base: String,
    as_token: String,
    bot: String,
}

impl std::fmt::Debug for Matrix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Matrix")
            .field("base", &self.base)
            .field("bot", &self.bot)
            .finish_non_exhaustive()
    }
}

/// Percent-encodes one path segment.
fn seg(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn parse_user(s: &str) -> Result<OwnedUserId, MatrixError> {
    OwnedUserId::try_from(s).map_err(|_| MatrixError {
        status: 0,
        errcode: "M_INVALID_PARAM".into(),
        message: format!("not a Matrix user id: {s}"),
    })
}

impl Matrix {
    /// Creates a client. `base` is the homeserver address, `bot` the bot's user id.
    pub fn new(base: &str, as_token: &str, bot: &str) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(120))
                .build()
                .expect("static client config"),
            base: base.trim_end_matches('/').to_owned(),
            as_token: as_token.to_owned(),
            bot: bot.to_owned(),
        }
    }

    /// The bot's user id.
    pub fn bot(&self) -> &str {
        &self.bot
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        as_user: Option<&str>,
        query: &[(&str, &str)],
        body: Option<Body<'_>>,
    ) -> Result<Value, MatrixError> {
        let url = format!("{}{}", self.base, path);
        let mut attempt = 0;
        loop {
            let mut req = self
                .http
                .request(method.clone(), &url)
                .bearer_auth(&self.as_token);
            if let Some(u) = as_user {
                req = req.query(&[("user_id", u)]);
            }
            if !query.is_empty() {
                req = req.query(query);
            }
            req = match &body {
                Some(Body::Json(v)) => req.json(v),
                Some(Body::Bytes { data, mime }) => {
                    req.header("Content-Type", *mime).body((*data).to_vec())
                }
                None => req,
            };
            let outcome = match req.send().await {
                Ok(resp) => {
                    let status = resp.status();
                    let bytes = resp.bytes().await.unwrap_or_default();
                    if status.is_success() {
                        return Ok(serde_json::from_slice(&bytes).unwrap_or(Value::Null));
                    }
                    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                    let err = MatrixError {
                        status: status.as_u16(),
                        errcode: v["errcode"].as_str().unwrap_or("M_UNKNOWN").to_owned(),
                        message: v["error"].as_str().unwrap_or("").to_owned(),
                    };
                    let wait = (status == StatusCode::TOO_MANY_REQUESTS).then(|| {
                        Duration::from_millis(v["retry_after_ms"].as_u64().unwrap_or(1000))
                    });
                    (err, wait, status.is_server_error())
                }
                Err(e) => (MatrixError::network(e), None, true),
            };
            let (err, wait, retryable) = outcome;
            attempt += 1;
            if attempt >= RETRIES || (wait.is_none() && !retryable) {
                return Err(err);
            }
            let pause = wait.unwrap_or(Duration::from_millis(500 * (1 << attempt)));
            tokio::time::sleep(pause.min(MAX_WAIT)).await;
        }
    }

    /// Registers a ghost user. Succeeds when the user exists.
    pub async fn ensure_user(&self, user: &str) -> Result<(), MatrixError> {
        let user = parse_user(user)?;
        let res = self
            .request(
                Method::POST,
                "/_matrix/client/v3/register",
                None,
                &[],
                Some(Body::Json(json!({
                    "type": "m.login.application_service",
                    "username": user.localpart(),
                }))),
            )
            .await;
        match res {
            Ok(_) => Ok(()),
            Err(e) if e.errcode == "M_USER_IN_USE" => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Sets the display name of a user.
    pub async fn set_display_name(&self, user: &str, name: &str) -> Result<(), MatrixError> {
        let user = parse_user(user)?;
        self.request(
            Method::PUT,
            &format!(
                "/_matrix/client/v3/profile/{}/displayname",
                seg(user.as_str())
            ),
            Some(user.as_str()),
            &[],
            Some(Body::Json(json!({ "displayname": name }))),
        )
        .await
        .map(|_| ())
    }

    /// Creates a private room as the bot and invites `invite`.
    pub async fn create_room(
        &self,
        name: &str,
        topic: Option<&str>,
        invite: &[&str],
        extra_state: Vec<Value>,
    ) -> Result<OwnedRoomId, MatrixError> {
        let mut body = json!({
            "name": name,
            "preset": "private_chat",
            "visibility": "private",
            "is_direct": false,
            "invite": invite,
            "initial_state": extra_state,
        });
        if let Some(t) = topic {
            body["topic"] = json!(t);
        }
        let v = self
            .request(
                Method::POST,
                "/_matrix/client/v3/createRoom",
                Some(&self.bot),
                &[],
                Some(Body::Json(body)),
            )
            .await?;
        v["room_id"]
            .as_str()
            .and_then(|s| OwnedRoomId::try_from(s).ok())
            .ok_or_else(|| MatrixError {
                status: 200,
                errcode: "M_BAD_RESPONSE".into(),
                message: "createRoom answered without room_id".into(),
            })
    }

    /// Invites a user to a room as the bot.
    pub async fn invite(&self, room: &str, user: &str) -> Result<(), MatrixError> {
        self.request(
            Method::POST,
            &format!("/_matrix/client/v3/rooms/{}/invite", seg(room)),
            Some(&self.bot),
            &[],
            Some(Body::Json(json!({ "user_id": user }))),
        )
        .await
        .map(|_| ())
    }

    /// Makes `user` join a room.
    pub async fn join(&self, room: &str, user: &str) -> Result<(), MatrixError> {
        self.request(
            Method::POST,
            &format!("/_matrix/client/v3/join/{}", seg(room)),
            Some(user),
            &[],
            Some(Body::Json(json!({}))),
        )
        .await
        .map(|_| ())
    }

    /// Puts a ghost in a room: joins it, and when that is refused, invites it first.
    pub async fn ensure_member(&self, room: &str, user: &str) -> Result<(), MatrixError> {
        match self.join(room, user).await {
            Ok(()) => Ok(()),
            Err(e) if e.is_forbidden() => {
                match self.invite(room, user).await {
                    Ok(()) => {}
                    // Already invited or joined.
                    Err(i) if i.is_forbidden() => {}
                    Err(i) => return Err(i),
                }
                self.join(room, user).await
            }
            Err(e) => Err(e),
        }
    }

    /// Sends a room event as `user`. `txn` makes retries idempotent.
    pub async fn send_event(
        &self,
        room: &str,
        user: &str,
        event_type: &str,
        txn: &str,
        content: &Value,
    ) -> Result<OwnedEventId, MatrixError> {
        let v = self
            .request(
                Method::PUT,
                &format!(
                    "/_matrix/client/v3/rooms/{}/send/{}/{}",
                    seg(room),
                    seg(event_type),
                    seg(txn)
                ),
                Some(user),
                &[],
                Some(Body::Json(content.clone())),
            )
            .await?;
        v["event_id"]
            .as_str()
            .and_then(|s| OwnedEventId::try_from(s).ok())
            .ok_or_else(|| MatrixError {
                status: 200,
                errcode: "M_BAD_RESPONSE".into(),
                message: "send answered without event_id".into(),
            })
    }

    /// Sends a plain text message.
    pub async fn send_text(
        &self,
        room: &str,
        user: &str,
        txn: &str,
        text: &str,
        extra: Option<(&str, Value)>,
    ) -> Result<OwnedEventId, MatrixError> {
        let mut content = serde_json::to_value(RoomMessageEventContent::text_plain(text))
            .unwrap_or_else(|_| json!({"msgtype": "m.text", "body": text}));
        if let Some((key, value)) = extra {
            content[key] = value;
        }
        self.send_event(room, user, "m.room.message", txn, &content)
            .await
    }

    /// Posts a notice as the bot (status and errors for the user).
    pub async fn notice(
        &self,
        room: &str,
        txn: &str,
        text: &str,
    ) -> Result<OwnedEventId, MatrixError> {
        let content = serde_json::to_value(RoomMessageEventContent::notice_plain(text))
            .unwrap_or_else(|_| json!({"msgtype": "m.notice", "body": text}));
        let bot = self.bot.clone();
        self.send_event(room, &bot, "m.room.message", txn, &content)
            .await
    }

    /// Uploads media as `user` and returns its `mxc://` address.
    pub async fn upload(
        &self,
        user: &str,
        data: &[u8],
        mime: &str,
        filename: &str,
    ) -> Result<OwnedMxcUri, MatrixError> {
        let v = self
            .request(
                Method::POST,
                "/_matrix/media/v3/upload",
                Some(user),
                &[("filename", filename)],
                Some(Body::Bytes { data, mime }),
            )
            .await?;
        v["content_uri"]
            .as_str()
            .map(|s| OwnedMxcUri::from(s.to_owned()))
            .ok_or_else(|| MatrixError {
                status: 200,
                errcode: "M_BAD_RESPONSE".into(),
                message: "upload answered without content_uri".into(),
            })
    }

    /// Downloads media given by an `mxc://server/id` address.
    pub async fn download(&self, mxc: &str) -> Result<Vec<u8>, MatrixError> {
        let rest = mxc.strip_prefix("mxc://").unwrap_or_default();
        let Some((server, id)) = rest.split_once('/') else {
            return Err(MatrixError {
                status: 0,
                errcode: "M_INVALID_PARAM".into(),
                message: "not an mxc address".into(),
            });
        };
        // Newer homeservers serve media only on the authenticated endpoint.
        for path in [
            format!(
                "/_matrix/client/v1/media/download/{}/{}",
                seg(server),
                seg(id)
            ),
            format!("/_matrix/media/v3/download/{}/{}", seg(server), seg(id)),
        ] {
            let resp = self
                .http
                .get(format!("{}{}", self.base, path))
                .bearer_auth(&self.as_token)
                .send()
                .await
                .map_err(MatrixError::network)?;
            if resp.status().is_success() {
                return resp
                    .bytes()
                    .await
                    .map(|b| b.to_vec())
                    .map_err(MatrixError::network);
            }
            if resp.status() != StatusCode::NOT_FOUND && resp.status() != StatusCode::UNAUTHORIZED {
                return Err(MatrixError {
                    status: resp.status().as_u16(),
                    errcode: "M_UNKNOWN".into(),
                    message: "media download failed".into(),
                });
            }
        }
        Err(MatrixError {
            status: 404,
            errcode: "M_NOT_FOUND".into(),
            message: "media not found".into(),
        })
    }
}

enum Body<'a> {
    Json(Value),
    Bytes { data: &'a [u8], mime: &'a str },
}
