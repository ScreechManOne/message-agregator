//! MAX connector over the official HTTP API. Stub: describes the contract only; the real implementation comes in its own package.

use async_trait::async_trait;
use most_connector::{
    AccountId, Capabilities, ConnectionState, Connector, ConnectorError, Field, FieldKind, FlowId,
    LoginFlow, LoginId, LoginInput, LoginSession, LoginStep, ServiceKind,
};

/// Connects a personal MAX account by phone number.
#[derive(Debug, Default)]
pub struct MaxConnector;

#[async_trait]
impl Connector for MaxConnector {
    fn service(&self) -> ServiceKind {
        ServiceKind::Max
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn login_flows(&self) -> Vec<LoginFlow> {
        vec![LoginFlow {
            id: FlowId::new("phone"),
            name: "Phone number".into(),
            description: "Log in with a phone number and a code".into(),
        }]
    }

    async fn start_login(&self, flow: &FlowId) -> Result<LoginSession, ConnectorError> {
        if flow.0 != "phone" {
            return Err(ConnectorError::UnknownFlow {
                flow: flow.0.clone(),
            });
        }
        Ok(LoginSession {
            login: LoginId::new("max-login"),
            step: LoginStep::UserInput {
                fields: vec![Field {
                    id: "phone".into(),
                    label: "Phone number".into(),
                    kind: FieldKind::Phone,
                    required: true,
                }],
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
        assert_eq!(MaxConnector.service(), ServiceKind::Max);
        assert_eq!(MaxConnector.login_flows().len(), 1);
    }

    #[tokio::test]
    async fn unknown_flow_is_rejected() {
        let result = MaxConnector.start_login(&FlowId::new("nope")).await;
        assert!(matches!(result, Err(ConnectorError::UnknownFlow { .. })));
    }

    #[tokio::test]
    async fn is_not_connected_by_default() {
        assert_eq!(MaxConnector.state(&AccountId::new("x")).await, None);
    }
}
