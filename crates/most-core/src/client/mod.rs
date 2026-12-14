//! Matrix client: building, login and session persistence.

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
}

impl CoreConfig {
    /// Config with the default device name.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            device_name: "Most Desktop".into(),
            media_cache_bytes: 1 << 30,
        }
    }
}

/// Matrix username of a Most account.
///
/// The Most API creates the Matrix user of an account from its email, lowercased and with the
/// characters Matrix forbids in a localpart escaped as `=xx` (hex), the convention bridges use:
/// `Ann@Example.org` becomes `ann=40example.org`. A value that already is a Matrix id
/// (`@user:server`) is used as it is.
pub fn matrix_username(email: &str) -> String {
    let email = email.trim();
    if email.starts_with('@') && email.contains(':') {
        return email.to_owned();
    }
    let mut out = String::with_capacity(email.len());
    for ch in email.to_lowercase().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '.' | '_' | '-' | '/') {
            out.push(ch);
        } else {
            let mut buf = [0u8; 4];
            for byte in ch.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("={byte:02x}"));
            }
        }
    }
    out
}

/// The saved login, enough to restore the client without a password.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SavedSession {
    pub server_url: String,
    pub display_name: String,
    pub session: MatrixSession,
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
        .map_err(|e| CoreError::new(CoreErrorCode::Network, e.to_string()))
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
        .map_err(login_error)?;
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

fn login_error(err: matrix_sdk::Error) -> CoreError {
    use matrix_sdk::ruma::api::error::ErrorKind;
    match err.client_api_error_kind() {
        Some(ErrorKind::Forbidden | ErrorKind::UserDeactivated) => {
            CoreError::new(CoreErrorCode::NotLoggedIn, "Wrong email or password")
        }
        Some(_) => CoreError::new(CoreErrorCode::Internal, err.to_string()),
        None => CoreError::new(CoreErrorCode::Network, err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_becomes_a_valid_localpart() {
        assert_eq!(matrix_username("Ann@Example.org"), "ann=40example.org");
        assert_eq!(matrix_username(" bob+tag@mail.ru "), "bob=2btag=40mail.ru");
    }

    #[test]
    fn plain_names_stay_and_unicode_is_escaped_bytewise() {
        assert_eq!(matrix_username("alice"), "alice");
        assert_eq!(matrix_username("я"), "=d1=8f");
    }

    #[test]
    fn matrix_ids_are_kept() {
        assert_eq!(matrix_username("@bob:example.org"), "@bob:example.org");
    }
}
