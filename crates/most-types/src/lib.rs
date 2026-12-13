//! Shared types used by the Most client, server and connectors.
//!
//! Keep this crate free of heavy dependencies: it is compiled into every
//! other crate, including future web (WASM) and mobile builds.

use serde::{Deserialize, Serialize};

/// A messaging service that Most can connect to.
///
/// Business channels (see [`ServiceKind::is_business`]) are only available
/// on the paid "Business" plan; the check itself lives in `most-api`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ServiceKind {
    // Personal services (free plan).
    Email,
    Telegram,
    WhatsApp,
    Instagram,
    Discord,
    Vk,
    Signal,
    Max,
    GoogleMessages,
    // Business channels (paid plan).
    WhatsAppBusiness,
    MetaBusiness,
    Slack,
    MicrosoftTeams,
    SharedInbox,
    MaxBusiness,
}

impl ServiceKind {
    /// Every known service, in display order.
    pub const ALL: [Self; 15] = [
        Self::Email,
        Self::Telegram,
        Self::WhatsApp,
        Self::Instagram,
        Self::Discord,
        Self::Vk,
        Self::Signal,
        Self::Max,
        Self::GoogleMessages,
        Self::WhatsAppBusiness,
        Self::MetaBusiness,
        Self::Slack,
        Self::MicrosoftTeams,
        Self::SharedInbox,
        Self::MaxBusiness,
    ];

    /// Whether this is a channel companies use, which belongs to the paid plan.
    pub const fn is_business(self) -> bool {
        matches!(
            self,
            Self::WhatsAppBusiness
                | Self::MetaBusiness
                | Self::Slack
                | Self::MicrosoftTeams
                | Self::SharedInbox
                | Self::MaxBusiness
        )
    }
}

/// Standard connection states shared by every connector (concept, section 4.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConnectionState {
    Connected,
    Connecting,
    TransientDisconnect,
    BadCredentials,
    UnknownError,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_state_uses_contract_names() {
        let json = serde_json::to_string(&ConnectionState::TransientDisconnect).unwrap();
        assert_eq!(json, "\"TRANSIENT_DISCONNECT\"");
    }

    #[test]
    fn personal_services_are_not_business() {
        for service in [
            ServiceKind::Telegram,
            ServiceKind::WhatsApp,
            ServiceKind::Email,
        ] {
            assert!(!service.is_business(), "{service:?}");
        }
        assert!(ServiceKind::Slack.is_business());
    }
}
