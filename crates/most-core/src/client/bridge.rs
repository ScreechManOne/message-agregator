//! Detection of the service behind a room from the `m.bridge` state event.
//!
//! Bridges (mautrix bridgev2) announce themselves in every portal room with a state event of
//! type `m.bridge` (older ones use `uk.half-shot.bridge`) whose content names the protocol.

use most_types::ServiceKind;
use serde_json::Value;

/// State event types that carry bridge information, newest first.
pub const BRIDGE_EVENT_TYPES: [&str; 2] = ["m.bridge", "uk.half-shot.bridge"];

/// The service and protocol id of a bridged room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeInfo {
    /// Service of the room.
    pub service: ServiceKind,
    /// Protocol id as the bridge reports it (`telegram`, `whatsapp`...).
    pub protocol: String,
}

/// Reads the content of an `m.bridge` event.
///
/// Looks at `protocol.id`, then `protocol.displayname`, then at the localpart of `bridgebot`
/// (`@telegrambot:example.org`). Returns `None` when nothing identifies a protocol.
pub fn bridge_info(content: &Value) -> Option<BridgeInfo> {
    let protocol = content.get("protocol");
    let field = |key: &str| {
        protocol
            .and_then(|p| p.get(key))
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .map(str::to_lowercase)
    };
    let from_bot = || {
        let bot = content.get("bridgebot")?.as_str()?;
        let local = crate::timeline::map::localpart(bot).to_lowercase();
        let local = local.strip_suffix("bot").unwrap_or(&local).to_owned();
        (!local.is_empty()).then_some(local)
    };
    let protocol = field("id")
        .or_else(|| field("displayname"))
        .or_else(from_bot)?;
    Some(BridgeInfo {
        service: service_of_protocol(&protocol),
        protocol,
    })
}

/// Maps a bridge protocol id to a service; unknown protocols are plain Matrix.
pub fn service_of_protocol(protocol: &str) -> ServiceKind {
    match protocol {
        "telegram" => ServiceKind::Telegram,
        "whatsapp" => ServiceKind::WhatsApp,
        "discord" => ServiceKind::Discord,
        "slack" => ServiceKind::Slack,
        "signal" => ServiceKind::Signal,
        "instagram" | "meta" | "facebook" | "messenger" => ServiceKind::Instagram,
        "gmessages" | "googlemessages" | "google messages" => ServiceKind::GoogleMessages,
        "vk" | "vkontakte" => ServiceKind::Vk,
        "max" => ServiceKind::Max,
        "teams" | "msteams" | "microsoftteams" | "microsoft teams" => ServiceKind::MicrosoftTeams,
        "email" | "imap" | "mail" => ServiceKind::Email,
        _ => ServiceKind::Matrix,
    }
}

/// Whether `inviter` is the email bridge of the user's own server: the bot `@emailbot` or one
/// of its ghosts `@email_<address>`. Both live in the exclusive namespace of the bridge, so a
/// person cannot take such a name. Used to join mail rooms without asking the user.
pub fn is_email_bridge_user(inviter: &str, own_user: &str) -> bool {
    let split = |id: &str| -> Option<(String, String)> {
        let (local, server) = id.strip_prefix('@')?.split_once(':')?;
        Some((local.to_owned(), server.to_lowercase()))
    };
    let (Some((local, server)), Some((_, own_server))) = (split(inviter), split(own_user)) else {
        return false;
    };
    server == own_server && (local == "emailbot" || local.starts_with("email_"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn protocol_id_wins() {
        let info = bridge_info(&json!({
            "bridgebot": "@whatsappbot:example.org",
            "protocol": {"id": "telegram", "displayname": "Telegram"}
        }))
        .unwrap();
        assert_eq!(info.service, ServiceKind::Telegram);
        assert_eq!(info.protocol, "telegram");
    }

    #[test]
    fn display_name_and_bot_are_fallbacks() {
        let by_name = bridge_info(&json!({"protocol": {"displayname": "Discord"}})).unwrap();
        assert_eq!(by_name.service, ServiceKind::Discord);

        let by_bot = bridge_info(&json!({"bridgebot": "@slackbot:example.org"})).unwrap();
        assert_eq!(by_bot.service, ServiceKind::Slack);
    }

    #[test]
    fn every_mvp_protocol_maps() {
        for (id, service) in [
            ("telegram", ServiceKind::Telegram),
            ("whatsapp", ServiceKind::WhatsApp),
            ("discord", ServiceKind::Discord),
            ("slack", ServiceKind::Slack),
            ("email", ServiceKind::Email),
        ] {
            assert_eq!(service_of_protocol(id), service);
        }
    }

    #[test]
    fn unknown_protocol_is_matrix_and_empty_content_is_none() {
        assert_eq!(service_of_protocol("irc"), ServiceKind::Matrix);
        assert_eq!(bridge_info(&json!({})), None);
        assert_eq!(bridge_info(&json!({"protocol": {"id": ""}})), None);
    }

    #[test]
    fn email_bridge_users_are_recognised_on_our_server_only() {
        let me = "@ann=40x.org:chat.example";
        assert!(is_email_bridge_user("@emailbot:chat.example", me));
        assert!(is_email_bridge_user("@email_bob=40y.org:chat.example", me));
        assert!(!is_email_bridge_user("@emailbot:evil.example", me));
        assert!(!is_email_bridge_user("@telegrambot:chat.example", me));
        assert!(!is_email_bridge_user("@emailer:chat.example", me));
        assert!(!is_email_bridge_user("garbage", me));
    }
}
