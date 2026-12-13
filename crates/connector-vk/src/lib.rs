//! VK connector over the official HTTP API. Stub: describes the contract only; the real implementation comes in its own package.

use async_trait::async_trait;
use most_connector::{
    AccountId, Capabilities, ConnectionState, Connector, ConnectorError, FlowId, LoginFlow,
    LoginId, LoginInput, LoginSession, LoginStep, ServiceKind,
};

/// Connects a personal VK account through VK ID.
#[derive(Debug, Default)]
pub struct VkConnector;

#[async_trait]
impl Connector for VkConnector {
    fn service(&self) -> ServiceKind {
        ServiceKind::Vk
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn login_flows(&self) -> Vec<LoginFlow> {
        vec![LoginFlow {
            id: FlowId::new("vk_id"),
            name: "VK ID".into(),
            description: "Log in through the VK ID web page".into(),
        }]
    }

    async fn start_login(&self, flow: &FlowId) -> Result<LoginSession, ConnectorError> {
        if flow.0 != "vk_id" {
            return Err(ConnectorError::UnknownFlow {
                flow: flow.0.clone(),
            });
        }
        Ok(LoginSession {
            login: LoginId::new("vk-login"),
            step: LoginStep::WebLogin {
                url: "https://id.vk.com/authorize".into(),
            },
        })
    }

    async fn submit_step(
        &self,
        login: &LoginId,
        _input: LoginInput,
    ) -> Result<LoginStep, ConnectorError> {
        Err(ConnectorError::UnknownLogin {
            login: login.0.clone(),
        })
    }

    async fn state(&self, _account: &AccountId) -> Option<ConnectionState> {
        None
    }

    async fn disconnect(&self, account: &AccountId) -> Result<(), ConnectorError> {
        Err(ConnectorError::UnknownAccount {
            account: account.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_its_service() {
        assert_eq!(VkConnector.service(), ServiceKind::Vk);
        assert_eq!(VkConnector.login_flows().len(), 1);
    }

    #[tokio::test]
    async fn unknown_flow_is_rejected() {
        let result = VkConnector.start_login(&FlowId::new("nope")).await;
        assert!(matches!(result, Err(ConnectorError::UnknownFlow { .. })));
    }

    #[tokio::test]
    async fn is_not_connected_by_default() {
        assert_eq!(VkConnector.state(&AccountId::new("x")).await, None);
    }
}
