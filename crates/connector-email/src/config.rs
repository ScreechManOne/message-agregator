//! Mailbox settings: servers, security and credentials.

use crate::secret::Secret;

/// How the connection to a server is protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// TLS from the first byte (IMAPS 993, SMTPS 465).
    Tls,
    /// Plain connection upgraded with STARTTLS (SMTP 587).
    StartTls,
    /// No encryption. Only for local test servers; the login wizard never offers it.
    Plain,
}

/// Address and security of one server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// Host name.
    pub host: String,
    /// TCP port.
    pub port: u16,
    /// Transport security.
    pub security: Security,
}

impl ServerConfig {
    /// Creates a server config.
    pub fn new(host: impl Into<String>, port: u16, security: Security) -> Self {
        Self {
            host: host.into(),
            port,
            security,
        }
    }
}

/// Credentials of a mailbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Auth {
    /// Login and password (an app password for Gmail, Yandex and Mail.ru).
    Password {
        /// Login, usually the full address.
        user: String,
        /// Password or app password.
        password: Secret,
    },
    /// OAuth 2.0 access token used with SASL XOAUTH2 (Gmail, Outlook).
    XOAuth2 {
        /// Login, the full address.
        user: String,
        /// Short-lived access token.
        access_token: Secret,
    },
}

impl Auth {
    /// The login name.
    pub fn user(&self) -> &str {
        match self {
            Auth::Password { user, .. } | Auth::XOAuth2 { user, .. } => user,
        }
    }
}

/// Everything needed to read and send mail for one address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailboxConfig {
    /// The mailbox address, also the `From` of outgoing mail.
    pub address: String,
    /// Display name for `From`.
    pub display_name: Option<String>,
    /// IMAP server.
    pub imap: ServerConfig,
    /// SMTP server.
    pub smtp: ServerConfig,
    /// Credentials, shared by both servers.
    pub auth: Auth,
    /// Folder to watch, `INBOX` by default.
    pub folder: String,
}

impl MailboxConfig {
    /// Config with the `INBOX` folder and no display name.
    pub fn new(
        address: impl Into<String>,
        imap: ServerConfig,
        smtp: ServerConfig,
        auth: Auth,
    ) -> Self {
        Self {
            address: address.into(),
            display_name: None,
            imap,
            smtp,
            auth,
            folder: "INBOX".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_password() {
        let cfg = MailboxConfig::new(
            "a@b.c",
            ServerConfig::new("imap.b.c", 993, Security::Tls),
            ServerConfig::new("smtp.b.c", 465, Security::Tls),
            Auth::Password {
                user: "a@b.c".into(),
                password: Secret::new("topsecret"),
            },
        );
        assert!(!format!("{cfg:?}").contains("topsecret"));
    }
}
