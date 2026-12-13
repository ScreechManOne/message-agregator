//! VK connector over the official HTTP API. Stub: describes the contract only.

use most_connector::{Capabilities, ConnectionState, Connector, LoginStep, ServiceKind};

/// Connects a personal VK account through VK ID.
#[derive(Debug, Default)]
pub struct VkConnector;

impl Connector for VkConnector {
    fn service(&self) -> ServiceKind {
        ServiceKind::Vk
    }

    fn login_steps(&self) -> Vec<LoginStep> {
        vec![LoginStep::WebLogin {
            url: "https://id.vk.com/authorize".into(),
        }]
    }

    /// Filled in when the connector is implemented.
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn state(&self) -> Option<ConnectionState> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_not_connected_by_default() {
        assert_eq!(VkConnector.service(), ServiceKind::Vk);
        assert_eq!(VkConnector.state(), None);
    }
}
