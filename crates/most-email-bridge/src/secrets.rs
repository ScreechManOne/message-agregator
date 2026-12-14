//! Credentials of a login: what is stored encrypted and how it becomes a mailbox config.

use connector_email::config::{Auth, MailboxConfig};
use connector_email::secret::Secret;
use serde::{Deserialize, Serialize};

use crate::crypto::SecretBox;
use crate::error::{BridgeError, Result};
use crate::store::{AuthKind, LoginRecord, ServerSpec};

/// What the user gave us, before encryption.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Credentials {
    /// An app password.
    Password {
        /// The password.
        password: String,
    },
    /// OAuth tokens.
    Oauth {
        /// Short-lived access token.
        access_token: String,
        /// Long-lived refresh token.
        refresh_token: String,
        /// When the access token expires, Unix milliseconds.
        expires_at_ms: i64,
    },
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Credentials(***)")
    }
}

/// A mailbox the user is connecting.
#[derive(Debug, Clone)]
pub struct NewLogin {
    /// The address as the user wrote it.
    pub address: String,
    /// Name for `From`.
    pub display_name: Option<String>,
    /// IMAP server.
    pub imap: ServerSpec,
    /// SMTP server.
    pub smtp: ServerSpec,
    /// Kind of credentials.
    pub auth: AuthKind,
    /// The credentials, encrypted when the login is stored.
    pub credentials: Credentials,
}

/// Builds a login record with the credentials encrypted.
pub fn seal_login(key: &SecretBox, owner: &str, new: &NewLogin) -> Result<LoginRecord> {
    let plain =
        serde_json::to_vec(&new.credentials).map_err(|e| BridgeError::Internal(e.to_string()))?;
    Ok(LoginRecord {
        login_id: new.address.trim().to_ascii_lowercase(),
        owner: owner.to_owned(),
        address: new.address.trim().to_owned(),
        display_name: new.display_name.clone(),
        imap: new.imap.clone(),
        smtp: new.smtp.clone(),
        auth: new.auth,
        secret: key.seal(&plain)?,
    })
}

/// Decrypts the credentials of a login.
pub fn open_credentials(key: &SecretBox, login: &LoginRecord) -> Result<Credentials> {
    let plain = key.open(&login.secret)?;
    serde_json::from_slice(&plain).map_err(|e| BridgeError::Internal(e.to_string()))
}

/// The mailbox config of a stored login.
pub fn mailbox_config(key: &SecretBox, login: &LoginRecord) -> Result<MailboxConfig> {
    let auth = match open_credentials(key, login)? {
        Credentials::Password { password } => Auth::Password {
            user: login.address.clone(),
            password: Secret::new(password),
        },
        Credentials::Oauth { access_token, .. } => Auth::XOAuth2 {
            user: login.address.clone(),
            access_token: Secret::new(access_token),
        },
    };
    let mut cfg = MailboxConfig::new(
        login.address.clone(),
        login.imap.to_config(),
        login.smtp.to_config(),
        auth,
    );
    cfg.display_name = login.display_name.clone();
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_login_hides_the_password_and_rebuilds_the_config() {
        let key = SecretBox::new(&[7u8; 32]);
        let spec = |h: &str| ServerSpec {
            host: h.into(),
            port: 993,
            security: "tls".into(),
        };
        let rec = seal_login(
            &key,
            "@a:x.org",
            &NewLogin {
                address: "Ann@Example.com".into(),
                display_name: None,
                imap: spec("imap.example.com"),
                smtp: spec("smtp.example.com"),
                auth: AuthKind::Password,
                credentials: Credentials::Password {
                    password: "hunter2".into(),
                },
            },
        )
        .unwrap();
        assert_eq!(rec.login_id, "ann@example.com");
        assert!(!format!("{rec:?}").contains("hunter2"));
        assert!(!rec.secret.windows(7).any(|w| w == b"hunter2"));
        let cfg = mailbox_config(&key, &rec).unwrap();
        assert_eq!(cfg.address, "Ann@Example.com");
        assert!(
            matches!(&cfg.auth, Auth::Password { password, .. } if password.expose() == "hunter2")
        );
    }
}
