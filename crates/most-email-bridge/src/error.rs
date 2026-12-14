//! Errors of the bridge.

/// Anything that can go wrong while bridging.
#[derive(Debug, thiserror::Error)]
pub enum BridgeError {
    /// The homeserver refused or failed a request.
    #[error("matrix: {0}")]
    Matrix(#[from] crate::matrix::MatrixError),
    /// The database failed.
    #[error("storage: {0}")]
    Store(String),
    /// A mailbox operation failed.
    #[error("mail: {0}")]
    Mail(#[from] connector_email::error::MailError),
    /// The input of the user is wrong.
    #[error("{0}")]
    Invalid(String),
    /// Something that should not happen.
    #[error("internal: {0}")]
    Internal(String),
}

impl From<sqlx::Error> for BridgeError {
    fn from(e: sqlx::Error) -> Self {
        BridgeError::Store(e.to_string())
    }
}

/// Result alias.
pub type Result<T, E = BridgeError> = std::result::Result<T, E>;
