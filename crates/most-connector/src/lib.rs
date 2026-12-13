//! The contract every Most connector implements (concept, section 4.9).
//!
//! The model follows mautrix bridgev2. A connector describes:
//!
//! * how the user logs in, as universal [`LoginStep`]s grouped into [`LoginFlow`]s, so the
//!   connection wizard can draw any service without a custom screen;
//! * what the network supports, as [`Capabilities`], so the UI hides actions that are not
//!   available instead of showing errors;
//! * the [`ConnectionState`] of each connected account, one of the standard states.
//!
//! Connectors contain no UI and no plan checks: entitlements are decided in `most-api`.
//! Every successful login or disconnect should be reported through an
//! `most_analytics::EventSink` by the caller that owns the connector.
//!
//! [`MockConnector`] is a scripted implementation for tests of other packages.

mod error;
mod login;
mod mock;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use specta::Type;

pub use error::ConnectorError;
pub use login::{
    DisplayKind, Field, FieldKind, FlowId, LoginFlow, LoginId, LoginInput, LoginSession, LoginStep,
};
pub use mock::MockConnector;
pub use most_types::{AccountId, ConnectedAccount, ConnectionState, ServiceKind};

/// What a network supports. Everything is off by default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Capabilities {
    /// Messages can be edited.
    pub edit: bool,
    /// Messages can be deleted.
    pub delete: bool,
    /// Reactions are supported.
    pub reactions: bool,
    /// Replies to a specific message are supported.
    pub replies: bool,
    /// Threads are supported.
    pub threads: bool,
    /// Read receipts are supported.
    pub read_receipts: bool,
    /// Typing indicators are supported.
    pub typing: bool,
    /// Voice messages are supported.
    pub voice: bool,
    /// Calls are supported (at least a notice about an incoming call).
    pub calls: bool,
    /// Largest attachment in bytes, `None` when attachments are not supported.
    #[specta(type = Option<u32>)]
    pub max_file_size: Option<u64>,
}

/// A source of conversations: a mautrix bridge or a native Rust connector.
///
/// One connector instance serves all accounts of one service.
#[async_trait]
pub trait Connector: Send + Sync {
    /// The service this connector talks to.
    fn service(&self) -> ServiceKind;

    /// Features this network supports.
    fn capabilities(&self) -> Capabilities;

    /// Ways to log in, for example "phone number" and "QR code".
    fn login_flows(&self) -> Vec<LoginFlow>;

    /// Starts a login flow and returns its first step.
    async fn start_login(&self, flow: &FlowId) -> Result<LoginSession, ConnectorError>;

    /// Submits the user's answer for the current step and returns the next one.
    ///
    /// For [`LoginStep::DisplayAndWait`] and [`LoginStep::WebLogin`] the input is empty and
    /// the call completes the wait.
    async fn submit_step(
        &self,
        login: &LoginId,
        input: LoginInput,
    ) -> Result<LoginStep, ConnectorError>;

    /// Current state of an account, `None` when the account is unknown to this connector.
    async fn state(&self, account: &AccountId) -> Option<ConnectionState>;

    /// Logs the account out and forgets its session.
    async fn disconnect(&self, account: &AccountId) -> Result<(), ConnectorError>;
}

/// Registers every public type of this crate in a specta collection.
pub fn register_types(types: specta::Types) -> specta::Types {
    types
        .register::<Capabilities>()
        .register::<ConnectorError>()
        .register::<FlowId>()
        .register::<LoginId>()
        .register::<LoginFlow>()
        .register::<FieldKind>()
        .register::<Field>()
        .register::<DisplayKind>()
        .register::<LoginStep>()
        .register::<LoginSession>()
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

    #[test]
    fn capabilities_roundtrip() {
        let caps = Capabilities {
            edit: true,
            max_file_size: Some(5_000_000_000),
            ..Default::default()
        };
        let json = serde_json::to_string(&caps).unwrap();
        assert_eq!(serde_json::from_str::<Capabilities>(&json).unwrap(), caps);
    }

    #[test]
    fn connector_is_object_safe() {
        fn _assert(_: &dyn Connector) {}
    }
}
