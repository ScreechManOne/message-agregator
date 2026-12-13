//! Connector errors.

use serde::{Deserialize, Serialize};
use specta::Type;

/// Error returned by connector operations.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ConnectorError {
    /// The login flow id is not offered by this connector.
    #[error("unknown login flow: {flow}")]
    UnknownFlow {
        /// The requested flow.
        flow: String,
    },
    /// The login id is unknown or the login already finished.
    #[error("unknown login session: {login}")]
    UnknownLogin {
        /// The login id.
        login: String,
    },
    /// The user input is missing a field or has a wrong value.
    #[error("invalid input: {message}")]
    InvalidInput {
        /// What is wrong, safe to show to the user.
        message: String,
    },
    /// The service rejected the credentials.
    #[error("bad credentials")]
    BadCredentials,
    /// The account is unknown to this connector.
    #[error("unknown account: {account}")]
    UnknownAccount {
        /// The account id.
        account: String,
    },
    /// The service is unreachable.
    #[error("network error: {message}")]
    Network {
        /// Details for logs.
        message: String,
    },
    /// Any other failure.
    #[error("internal error: {message}")]
    Internal {
        /// Details for logs.
        message: String,
    },
}
