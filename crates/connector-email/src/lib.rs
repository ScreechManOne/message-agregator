//! Email connector (IMAP IDLE + SMTP). Stub: describes the contract only; the real implementation comes in its own package.

use async_trait::async_trait;
use most_connector::{
    AccountId, Capabilities, ConnectionState, Connector, ConnectorError, Field, FieldKind, FlowId,
    LoginFlow, LoginId, LoginInput, LoginSession, LoginStep, ServiceKind,
};

/// Connects a personal mailbox over IMAP and SMTP.
#[derive(Debug, Default)]
pub struct EmailConnector;

#[async_trait]
impl Connector for EmailConnector {
    fn service(&self) -> ServiceKind {
        ServiceKind::Email
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            replies: true,
            threads: true,
            max_file_size: Some(25 * 1024 * 1024),
            ..Capabilities::default()
        }
    }

    fn login_flows(&self) -> Vec<LoginFlow> {
        vec![LoginFlow {
            id: FlowId::new("app_password"),
            name: "App password".into(),
            description: "Log in with an address and an app password".into(),
        }]
    }

    async fn start_login(&self, flow: &FlowId) -> Result<LoginSession, ConnectorError> {
        if flow.0 != "app_password" {
            return Err(ConnectorError::UnknownFlow {
                flow: flow.0.clone(),
            });
        }
        Ok(LoginSession {
            login: LoginId::new("email-login"),
            step: LoginStep::UserInput {
                fields: vec![
                    Field {
                        id: "address".into(),
                        label: "Email address".into(),
                        kind: FieldKind::Email,
                        required: true,
                    },
                    Field {
                        id: "app_password".into(),
                        label: "App password".into(),
                        kind: FieldKind::Password,
                        required: true,
                    },
                ],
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
        assert_eq!(EmailConnector.service(), ServiceKind::Email);
        assert_eq!(EmailConnector.login_flows().len(), 1);
    }

    #[tokio::test]
    async fn unknown_flow_is_rejected() {
        let result = EmailConnector.start_login(&FlowId::new("nope")).await;
        assert!(matches!(result, Err(ConnectorError::UnknownFlow { .. })));
    }

    #[tokio::test]
    async fn is_not_connected_by_default() {
        assert_eq!(EmailConnector.state(&AccountId::new("x")).await, None);
    }
}
