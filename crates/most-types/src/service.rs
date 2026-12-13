//! Services (messengers and mail) that Most can aggregate.

use serde::{Deserialize, Serialize};
use specta::Type;

/// Source messenger or mail system of an account, conversation or identity.
///
/// Which plan includes which service is decided only by the entitlements module of
/// `most-api`; [`ServiceKind::is_business`] is just the classification it builds on.
/// Slack is treated as a business channel for now.
///
/// Variants marked "reserved" are named so the wire format stays stable, but are not
/// implemented in the MVP (see [`ServiceKind::in_mvp`]).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Type,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ServiceKind {
    // Personal services (free plan).
    /// Email over IMAP/SMTP.
    Email,
    /// Telegram.
    Telegram,
    /// Personal WhatsApp.
    #[serde(rename = "whatsapp")]
    WhatsApp,
    /// Instagram (reserved).
    Instagram,
    /// Discord.
    Discord,
    /// VK (reserved).
    Vk,
    /// Signal (reserved).
    Signal,
    /// MAX messenger (reserved).
    Max,
    /// Google Messages (reserved).
    GoogleMessages,
    /// Native Matrix rooms (reserved).
    Matrix,
    // Business channels (paid plan).
    /// WhatsApp Business (reserved).
    #[serde(rename = "whatsapp_business")]
    WhatsAppBusiness,
    /// Meta business inbox: Facebook and Instagram pages (reserved).
    MetaBusiness,
    /// Slack.
    Slack,
    /// Microsoft Teams (reserved).
    MicrosoftTeams,
    /// Shared mailbox of a team (reserved).
    SharedInbox,
    /// MAX for business (reserved).
    MaxBusiness,
}

impl ServiceKind {
    /// Every known service, in display order.
    pub const ALL: [Self; 16] = [
        Self::Email,
        Self::Telegram,
        Self::WhatsApp,
        Self::Instagram,
        Self::Discord,
        Self::Vk,
        Self::Signal,
        Self::Max,
        Self::GoogleMessages,
        Self::Matrix,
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

    /// Whether the service is implemented in the MVP; the rest are reserved names.
    pub const fn in_mvp(self) -> bool {
        matches!(
            self,
            Self::Email | Self::Telegram | Self::WhatsApp | Self::Discord | Self::Slack
        )
    }
}
