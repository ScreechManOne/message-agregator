//! Matrix client: building, login and session persistence.

pub mod api;
pub mod bridge;
pub mod rooms;

use std::path::{Path, PathBuf};

use matrix_sdk::Client;
use matrix_sdk::authentication::matrix::MatrixSession;
use serde::{Deserialize, Serialize};

use crate::api::{CoreError, CoreErrorCode, CoreResult, ServerLogin};

/// Where the core keeps its data and which device name it announces.
#[derive(Debug, Clone)]
pub struct CoreConfig {
    /// Folder for the SDK stores (state, crypto, event cache) and the saved session.
    pub data_dir: PathBuf,
    /// Device name shown in the Most server's device list.
    pub device_name: String,
    /// Size limit of the downloaded media cache in bytes; the oldest files are deleted first.
    pub media_cache_bytes: u64,
    /// Folder where exported chats are written.
    pub export_dir: PathBuf,
}

impl CoreConfig {
    /// Config with the default device name.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        let data_dir = data_dir.into();
        Self {
            export_dir: data_dir.join("exports"),
            data_dir,
            device_name: "Most Desktop".into(),
            media_cache_bytes: 1 << 30,
        }
    }
}

pub use most_types::matrix_username;

/// The saved login, enough to restore the client without a password.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SavedSession {
    pub server_url: String,
    pub display_name: String,
    pub session: MatrixSession,
    /// Session token of the Most API, when the server has one.
    #[serde(default)]
    pub api_token: Option<String>,
}

fn session_path(dir: &Path) -> PathBuf {
    dir.join("session.json")
}

fn store_dir(dir: &Path) -> PathBuf {
    dir.join("matrix-store")
}

/// Builds a client for `server_url` with a SQLite store inside `config.data_dir`.
pub(crate) async fn build_client(config: &CoreConfig, server_url: &str) -> CoreResult<Client> {
    std::fs::create_dir_all(&config.data_dir).map_err(internal)?;
    Client::builder()
        .homeserver_url(server_url)
        .sqlite_store(store_dir(&config.data_dir), None)
        .build()
        .await
        .map_err(|e| CoreError::new(CoreErrorCode::Network, redact(&e.to_string(), server_url)))
}

/// Logs in with the Most account and saves the session.
pub(crate) async fn login(
    config: &CoreConfig,
    login: &ServerLogin,
) -> CoreResult<(Client, SavedSession)> {
    let client = build_client(config, &login.server_url).await?;
    let username = matrix_username(&login.email);
    client
        .matrix_auth()
        .login_username(&username, &login.password)
        .initial_device_display_name(&config.device_name)
        .await
        .map_err(|e| login_error(e, &login.server_url))?;
    let session = client
        .matrix_auth()
        .session()
        .ok_or_else(|| CoreError::new(CoreErrorCode::Internal, "login returned no session"))?;
    let display_name = client
        .account()
        .get_display_name()
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| {
            crate::timeline::map::localpart(session.meta.user_id.as_str()).to_owned()
        });
    let saved = SavedSession {
        server_url: login.server_url.clone(),
        display_name,
        session,
        api_token: None,
    };
    save_session(&config.data_dir, &saved)?;
    Ok((client, saved))
}

/// Restores the saved session, if there is one.
pub(crate) async fn restore(config: &CoreConfig) -> CoreResult<Option<(Client, SavedSession)>> {
    let path = session_path(&config.data_dir);
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(internal(err)),
    };
    let saved: SavedSession = serde_json::from_str(&raw).map_err(internal)?;
    let client = build_client(config, &saved.server_url).await?;
    client
        .restore_session(saved.session.clone())
        .await
        .map_err(|e| CoreError::new(CoreErrorCode::Network, e.to_string()))?;
    Ok(Some((client, saved)))
}

/// Forgets the saved session (logout).
pub(crate) fn forget_session(dir: &Path) {
    let _ = std::fs::remove_file(session_path(dir));
}

/// Saves the Most API token into the saved session.
pub(crate) fn store_api_token(dir: &Path, token: Option<String>) {
    let Ok(raw) = std::fs::read_to_string(session_path(dir)) else {
        return;
    };
    if let Ok(mut saved) = serde_json::from_str::<SavedSession>(&raw) {
        saved.api_token = token;
        let _ = save_session(dir, &saved);
    }
}

fn save_session(dir: &Path, saved: &SavedSession) -> CoreResult<()> {
    let json = serde_json::to_string(saved).map_err(internal)?;
    let path = session_path(dir);
    std::fs::write(&path, json).map_err(internal)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn internal(err: impl std::fmt::Display) -> CoreError {
    CoreError::new(CoreErrorCode::Internal, err.to_string())
}

/// Removes the server address from a message: the interface must never show it.
pub(crate) fn redact(message: &str, server_url: &str) -> String {
    let host = server_url
        .split("://")
        .last()
        .unwrap_or(server_url)
        .trim_end_matches('/');
    let mut out = message.to_owned();
    for secret in [server_url.trim_end_matches('/'), host] {
        if !secret.is_empty() {
            out = out.replace(secret, "сервер");
        }
    }
    out
}

fn login_error(err: matrix_sdk::Error, server_url: &str) -> CoreError {
    use matrix_sdk::ruma::api::error::ErrorKind;
    match err.client_api_error_kind() {
        Some(ErrorKind::Forbidden | ErrorKind::UserDeactivated) => {
            CoreError::new(CoreErrorCode::NotLoggedIn, "Wrong email or password")
        }
        Some(_) => CoreError::new(
            CoreErrorCode::Internal,
            redact(&err.to_string(), server_url),
        ),
        None => CoreError::new(CoreErrorCode::Network, redact(&err.to_string(), server_url)),
    }
}
