//! The contract every Most connector implements (concept, section 4.9).
//!
//! A connector describes:
//! * how the user logs in, as a list of universal [`LoginStep`]s, so the
//!   connection wizard can draw any service without a custom screen;
//! * what the network supports, as [`Capabilities`], so the UI hides
//!   actions that are not available instead of showing errors;
//! * its current [`ConnectionState`], one of the standard states.

use serde::{Deserialize, Serialize};

pub use most_types::{ConnectionState, ServiceKind};

/// Kind of value a login field expects, used to pick an input widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    Email,
    Phone,
    Code,
    Password,
}

/// One universal step of a login flow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LoginStep {
    /// Ask the user to enter a value (phone, code, app password...).
    Input {
        id: String,
        label: String,
        kind: FieldKind,
    },
    /// Open the service's own web login page.
    WebLogin { url: String },
    /// Show a QR code and wait until the user scans it.
    QrCode,
}

/// What a network supports. Everything is off by default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub edit: bool,
    pub delete: bool,
    pub reactions: bool,
    pub replies: bool,
    pub threads: bool,
    pub read_receipts: bool,
    pub typing: bool,
    pub voice_messages: bool,
    pub calls: bool,
    /// Largest attachment in bytes, `None` when attachments are not supported.
    pub max_file_size: Option<u64>,
}

/// A source of conversations: a mautrix bridge or a native Rust connector.
pub trait Connector: Send + Sync {
    /// The service this connector talks to.
    fn service(&self) -> ServiceKind;

    /// Steps of the login flow, in order.
    fn login_steps(&self) -> Vec<LoginStep>;

    /// Features this network supports.
    fn capabilities(&self) -> Capabilities;

    /// Current state, or `None` when the service is not connected yet.
    fn state(&self) -> Option<ConnectionState>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_default_to_nothing() {
        let caps = Capabilities::default();
        assert!(!caps.edit && !caps.calls);
        assert_eq!(caps.max_file_size, None);
    }
}
