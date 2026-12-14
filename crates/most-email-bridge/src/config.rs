//! Settings of the service, read from the environment.

use std::net::SocketAddr;

use crate::crypto::SecretBox;
use crate::error::{BridgeError, Result};
use crate::ids::Naming;
use crate::oauth::{OAuthClient, OAuthSettings};

/// Everything the service needs to run.
#[derive(Debug, Clone)]
pub struct Config {
    /// Address to listen on.
    pub listen: SocketAddr,
    /// Homeserver base URL inside the server network.
    pub homeserver: String,
    /// Matrix server name.
    pub domain: String,
    /// `as_token` of the registration.
    pub as_token: String,
    /// `hs_token` of the registration.
    pub hs_token: String,
    /// Secret of the provisioning API.
    pub provisioning_secret: String,
    /// Key that encrypts stored passwords.
    pub secret_key: SecretBox,
    /// PostgreSQL of the bridge.
    pub database_url: String,
    /// PostgreSQL with the `events` table of Most (optional).
    pub analytics_database_url: Option<String>,
    /// Newest mails loaded on the first connection of a mailbox.
    pub backlog: usize,
    /// Mailboxes one Matrix user may connect.
    pub max_logins_per_user: usize,
    /// OAuth settings, disabled until client ids are given.
    pub oauth: OAuthSettings,
    /// Names of the bot and ghosts.
    pub naming: Naming,
}

fn var(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

fn need(name: &str) -> Result<String> {
    var(name).ok_or_else(|| BridgeError::Invalid(format!("{name} is not set")))
}

impl Config {
    /// Reads the settings. Names: `MOST_EMAIL_LISTEN`, `MATRIX_HOMESERVER`, `MATRIX_DOMAIN`,
    /// `EMAIL_AS_TOKEN`, `EMAIL_HS_TOKEN`, `EMAIL_PROVISIONING_SECRET`, `EMAIL_SECRET_KEY`,
    /// `DATABASE_URL`, `ANALYTICS_DATABASE_URL`, `EMAIL_BACKLOG`, `EMAIL_MAX_LOGINS_PER_USER`,
    /// and the OAuth group described in [`OAuthSettings::from_env`].
    pub fn from_env() -> Result<Self> {
        let domain = need("MATRIX_DOMAIN")?;
        Ok(Self {
            listen: var("MOST_EMAIL_LISTEN")
                .unwrap_or_else(|| "0.0.0.0:29336".into())
                .parse()
                .map_err(|_| BridgeError::Invalid("MOST_EMAIL_LISTEN is not an address".into()))?,
            homeserver: need("MATRIX_HOMESERVER")?,
            as_token: need("EMAIL_AS_TOKEN")?,
            hs_token: need("EMAIL_HS_TOKEN")?,
            provisioning_secret: need("EMAIL_PROVISIONING_SECRET")?,
            secret_key: SecretBox::from_hex(&need("EMAIL_SECRET_KEY")?)?,
            database_url: need("DATABASE_URL")?,
            analytics_database_url: var("ANALYTICS_DATABASE_URL"),
            backlog: var("EMAIL_BACKLOG")
                .and_then(|v| v.parse().ok())
                .unwrap_or(20),
            max_logins_per_user: var("EMAIL_MAX_LOGINS_PER_USER")
                .and_then(|v| v.parse().ok())
                .unwrap_or(10),
            oauth: OAuthSettings::from_env(&var),
            naming: Naming::new(domain.clone()),
            domain,
        })
    }
}

impl OAuthClient {
    /// A client from its two settings, `None` unless both are present.
    pub fn from_vars(id: Option<String>, secret: Option<String>) -> Option<Self> {
        Some(Self {
            client_id: id?,
            client_secret: secret?,
        })
    }
}
