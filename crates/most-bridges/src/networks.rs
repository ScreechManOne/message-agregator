//! Per-network data: login flows, capabilities and warning keys.
//!
//! Login flow ids follow the bridgev2 flow names of each bridge. They were checked against the
//! sources of the pinned bridge versions (see `deploy/README.md`) and can be checked against a
//! live bridge by [`crate::BridgeConnector::check_flows`].

use most_connector::{Capabilities, FlowId, LoginFlow};
use most_types::ServiceKind;

/// Discord login modes (concept 3.1): a bot is allowed by Discord's terms, a personal
/// account is not. These ids are Most's own: mautrix-discord has no flow list.
pub mod discord {
    /// Flow id of the bot token mode.
    pub const BOT: &str = "bot";
    /// Flow id of the personal account token mode. Violates Discord's terms of service.
    pub const USER: &str = "user";
    /// Flow id of the QR code login of a personal account. Violates Discord's terms too.
    pub const QR: &str = "qr";
}

/// Localization keys of warnings. The interface resolves them to text in ru and en.
pub mod warning {
    /// WhatsApp: unofficial client, the number can be banned.
    pub const WHATSAPP_UNOFFICIAL: &str = "bridge.warning.whatsapp.unofficial_client";
    /// WhatsApp: the phone must stay online at least once in two weeks.
    pub const WHATSAPP_LINKED_DEVICE: &str = "bridge.warning.whatsapp.linked_device";
    /// Discord personal account: against the terms of service.
    pub const DISCORD_USER_TOS: &str = "bridge.warning.discord.user_account_tos";
    /// Discord bot: only sees servers where the bot was added.
    pub const DISCORD_BOT_SCOPE: &str = "bridge.warning.discord.bot_scope";
    /// Telegram: the session is a full client session, stored by the bridge.
    pub const TELEGRAM_SESSION: &str = "bridge.warning.telegram.full_session";
    /// Slack: login with a user token reads everything the user can read.
    pub const SLACK_USER_TOKEN: &str = "bridge.warning.slack.user_token";
    /// End-to-end encryption of the original service is not preserved: the bridge sees
    /// plain text.
    pub const E2E_BRIDGE_SEES_TEXT: &str = "bridge.warning.e2e.bridge_sees_text";
}

fn flow(id: &str, name: &str, description: &str) -> LoginFlow {
    LoginFlow {
        id: FlowId::new(id),
        name: name.into(),
        description: description.into(),
    }
}

/// Login flows of a network, `None` for services without a bridge.
pub fn login_flows(service: ServiceKind) -> Option<Vec<LoginFlow>> {
    Some(match service {
        ServiceKind::Telegram => vec![
            flow("qr", "QR-код", "Отсканируйте код в приложении Telegram"),
            flow(
                "phone",
                "Номер телефона",
                "Вход по номеру и коду из Telegram",
            ),
        ],
        ServiceKind::WhatsApp => vec![
            flow("qr", "QR-код", "Привязать как связанное устройство"),
            flow("phone", "Номер и код", "Привязка по коду без камеры"),
        ],
        ServiceKind::Discord => vec![
            flow(
                discord::QR,
                "QR-код",
                "Вход личным аккаунтом через приложение Discord, нарушает правила Discord",
            ),
            flow(
                discord::USER,
                "Токен личного аккаунта",
                "Вход личным аккаунтом по токену, нарушает правила Discord",
            ),
            flow(discord::BOT, "Бот", "Токен бота, видны только его серверы"),
        ],
        ServiceKind::Slack => vec![
            flow(
                "token",
                "Вход через браузер",
                "Вход в рабочее пространство в окне Slack",
            ),
            flow(
                "email",
                "Вход по e-mail",
                "Ссылка или код на почту, без браузера",
            ),
        ],
        _ => return None,
    })
}

/// Features of a network as exposed by its bridge.
pub fn capabilities(service: ServiceKind) -> Option<Capabilities> {
    const MIB: u64 = 1024 * 1024;
    Some(match service {
        ServiceKind::Telegram => Capabilities {
            edit: true,
            delete: true,
            reactions: true,
            replies: true,
            threads: true,
            read_receipts: true,
            typing: true,
            voice: true,
            calls: true,
            max_file_size: Some(2048 * MIB),
        },
        ServiceKind::WhatsApp => Capabilities {
            edit: true,
            delete: true,
            reactions: true,
            replies: true,
            threads: false,
            read_receipts: true,
            typing: true,
            voice: true,
            calls: true,
            max_file_size: Some(2048 * MIB),
        },
        ServiceKind::Discord => Capabilities {
            edit: true,
            delete: true,
            reactions: true,
            replies: true,
            threads: true,
            read_receipts: false,
            typing: true,
            voice: false,
            calls: false,
            max_file_size: Some(10 * MIB),
        },
        ServiceKind::Slack => Capabilities {
            edit: true,
            delete: true,
            reactions: true,
            replies: true,
            threads: true,
            read_receipts: false,
            typing: true,
            voice: false,
            calls: false,
            max_file_size: Some(1024 * MIB),
        },
        _ => return None,
    })
}

/// Warning keys to show before a login flow starts, in display order.
///
/// Every bridged network gets the end-to-end warning.
pub fn flow_warnings(service: ServiceKind, flow: &str) -> Vec<&'static str> {
    let mut keys = match (service, flow) {
        (ServiceKind::WhatsApp, _) => vec![
            warning::WHATSAPP_UNOFFICIAL,
            warning::WHATSAPP_LINKED_DEVICE,
        ],
        (ServiceKind::Discord, discord::USER | discord::QR) => vec![warning::DISCORD_USER_TOS],
        (ServiceKind::Discord, discord::BOT) => vec![warning::DISCORD_BOT_SCOPE],
        (ServiceKind::Telegram, _) => vec![warning::TELEGRAM_SESSION],
        (ServiceKind::Slack, _) => vec![warning::SLACK_USER_TOKEN],
        _ => vec![],
    };
    if login_flows(service).is_some() {
        keys.push(warning::E2E_BRIDGE_SEES_TEXT);
    }
    keys
}

/// Whether using this flow violates the terms of service of the network.
pub fn flow_violates_tos(service: ServiceKind, flow: &str) -> bool {
    matches!(
        (service, flow),
        (ServiceKind::Discord, discord::USER | discord::QR)
    )
}

/// Short stable name of a service used in account ids and logs.
pub fn slug(service: ServiceKind) -> Option<&'static str> {
    Some(match service {
        ServiceKind::Telegram => "telegram",
        ServiceKind::WhatsApp => "whatsapp",
        ServiceKind::Discord => "discord",
        ServiceKind::Slack => "slack",
        _ => return None,
    })
}
