//! Errors of the email connector. Messages never contain credentials.

use most_connector::ConnectorError;

/// Failure of an IMAP or SMTP operation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MailError {
    /// The server rejected the login or the app password is missing.
    #[error("bad credentials")]
    BadCredentials,
    /// The server could not be reached or the connection dropped.
    #[error("network error: {0}")]
    Network(String),
    /// The server answered something unexpected.
    #[error("protocol error: {0}")]
    Protocol(String),
    /// The request is wrong (missing recipient, unreadable attachment...).
    #[error("invalid input: {0}")]
    InvalidInput(String),
    /// The account is not known.
    #[error("unknown account: {0}")]
    UnknownAccount(String),
}

impl From<MailError> for ConnectorError {
    fn from(e: MailError) -> Self {
        match e {
            MailError::BadCredentials => ConnectorError::BadCredentials,
            MailError::Network(message) => ConnectorError::Network { message },
            MailError::Protocol(message) => ConnectorError::Internal { message },
            MailError::InvalidInput(message) => ConnectorError::InvalidInput { message },
            MailError::UnknownAccount(account) => ConnectorError::UnknownAccount { account },
        }
    }
}
