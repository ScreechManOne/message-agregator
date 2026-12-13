//! Scripted connector for tests of other packages.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;

use crate::{
    AccountId, Capabilities, ConnectedAccount, ConnectionState, Connector, ConnectorError,
    DisplayKind, Field, FieldKind, FlowId, LoginFlow, LoginId, LoginInput, LoginSession, LoginStep,
    ServiceKind,
};
use most_types::TimestampMs;

#[derive(Debug)]
enum Progress {
    /// Waiting for password flow input.
    Password,
    /// Waiting for the QR scan to be confirmed.
    Qr,
}

#[derive(Debug, Default)]
struct Inner {
    next: u64,
    logins: HashMap<LoginId, Progress>,
    accounts: HashMap<AccountId, ConnectionState>,
}

/// Connector with two flows and no network.
///
/// * `password`: one `UserInput` step with `login` and `password`; the password `wrong` yields
///   [`ConnectorError::BadCredentials`], anything else completes.
/// * `qr`: a `DisplayAndWait` step with a QR; any `submit_step` completes it.
///
/// Created accounts are `Connected`. [`MockConnector::set_state`] changes a state by hand.
#[derive(Debug)]
pub struct MockConnector {
    service: ServiceKind,
    capabilities: Capabilities,
    inner: Mutex<Inner>,
}

impl MockConnector {
    /// Creates a mock for `service` with default capabilities.
    pub fn new(service: ServiceKind) -> Self {
        Self::with_capabilities(service, Capabilities::default())
    }

    /// Creates a mock with explicit capabilities.
    pub fn with_capabilities(service: ServiceKind, capabilities: Capabilities) -> Self {
        Self {
            service,
            capabilities,
            inner: Mutex::new(Inner::default()),
        }
    }

    /// Forces the state of an existing account, for example to simulate `BadCredentials`.
    pub fn set_state(&self, account: &AccountId, state: ConnectionState) {
        if let Ok(mut inner) = self.inner.lock()
            && let Some(slot) = inner.accounts.get_mut(account)
        {
            *slot = state;
        }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Inner>, ConnectorError> {
        self.inner.lock().map_err(|_| ConnectorError::Internal {
            message: "poisoned lock".into(),
        })
    }

    fn complete(&self, inner: &mut Inner, label: String) -> LoginStep {
        inner.next += 1;
        let id = AccountId::new(format!("mock-{}-{}", self.service_name(), inner.next));
        inner
            .accounts
            .insert(id.clone(), ConnectionState::Connected);
        LoginStep::Complete {
            account: ConnectedAccount {
                id,
                service: self.service,
                label,
                state: ConnectionState::Connected,
                connected_at: TimestampMs::now(),
            },
        }
    }

    fn service_name(&self) -> String {
        format!("{:?}", self.service).to_lowercase()
    }
}

#[async_trait]
impl Connector for MockConnector {
    fn service(&self) -> ServiceKind {
        self.service
    }

    fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    fn login_flows(&self) -> Vec<LoginFlow> {
        vec![
            LoginFlow {
                id: FlowId::new("password"),
                name: "Password".into(),
                description: "Log in with a login and a password".into(),
            },
            LoginFlow {
                id: FlowId::new("qr"),
                name: "QR code".into(),
                description: "Scan a QR code in the official app".into(),
            },
        ]
    }

    async fn start_login(&self, flow: &FlowId) -> Result<LoginSession, ConnectorError> {
        let mut inner = self.lock()?;
        inner.next += 1;
        let login = LoginId::new(format!("login-{}", inner.next));
        let (progress, step) = match flow.0.as_str() {
            "password" => (
                Progress::Password,
                LoginStep::UserInput {
                    fields: vec![
                        Field {
                            id: "login".into(),
                            label: "Login".into(),
                            kind: FieldKind::Text,
                            required: true,
                        },
                        Field {
                            id: "password".into(),
                            label: "Password".into(),
                            kind: FieldKind::Password,
                            required: true,
                        },
                    ],
                },
            ),
            "qr" => (
                Progress::Qr,
                LoginStep::DisplayAndWait {
                    kind: DisplayKind::Qr,
                    data: "mock-qr-payload".into(),
                },
            ),
            other => {
                return Err(ConnectorError::UnknownFlow {
                    flow: other.to_owned(),
                });
            }
        };
        inner.logins.insert(login.clone(), progress);
        Ok(LoginSession { login, step })
    }

    async fn submit_step(
        &self,
        login: &LoginId,
        input: LoginInput,
    ) -> Result<LoginStep, ConnectorError> {
        let mut inner = self.lock()?;
        match inner.logins.get(login) {
            None => {
                return Err(ConnectorError::UnknownLogin {
                    login: login.0.clone(),
                });
            }
            Some(Progress::Password) => {
                let name = input.get("login").filter(|v| !v.is_empty());
                let password = input.get("password").filter(|v| !v.is_empty());
                let (Some(name), Some(password)) = (name, password) else {
                    return Err(ConnectorError::InvalidInput {
                        message: "login and password are required".into(),
                    });
                };
                if password == "wrong" {
                    return Err(ConnectorError::BadCredentials);
                }
                let label = name.clone();
                inner.logins.remove(login);
                Ok(self.complete(&mut inner, label))
            }
            Some(Progress::Qr) => {
                inner.logins.remove(login);
                Ok(self.complete(&mut inner, "QR account".into()))
            }
        }
    }

    async fn state(&self, account: &AccountId) -> Option<ConnectionState> {
        self.inner.lock().ok()?.accounts.get(account).copied()
    }

    async fn disconnect(&self, account: &AccountId) -> Result<(), ConnectorError> {
        let mut inner = self.lock()?;
        inner
            .accounts
            .remove(account)
            .map(|_| ())
            .ok_or_else(|| ConnectorError::UnknownAccount {
                account: account.to_string(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creds(login: &str, password: &str) -> LoginInput {
        LoginInput::from([
            ("login".into(), login.into()),
            ("password".into(), password.into()),
        ])
    }

    #[tokio::test]
    async fn password_flow_completes() {
        let c = MockConnector::new(ServiceKind::Telegram);
        let s = c.start_login(&FlowId::new("password")).await.unwrap();
        assert!(matches!(s.step, LoginStep::UserInput { ref fields } if fields.len() == 2));
        let LoginStep::Complete { account } =
            c.submit_step(&s.login, creds("anna", "pw")).await.unwrap()
        else {
            panic!("expected Complete");
        };
        assert_eq!(account.service, ServiceKind::Telegram);
        assert_eq!(c.state(&account.id).await, Some(ConnectionState::Connected));
        c.set_state(&account.id, ConnectionState::BadCredentials);
        assert_eq!(
            c.state(&account.id).await,
            Some(ConnectionState::BadCredentials)
        );
        c.disconnect(&account.id).await.unwrap();
        assert_eq!(c.state(&account.id).await, None);
        assert!(c.disconnect(&account.id).await.is_err());
    }

    #[tokio::test]
    async fn password_flow_errors() {
        let c = MockConnector::new(ServiceKind::Email);
        let s = c.start_login(&FlowId::new("password")).await.unwrap();
        assert!(matches!(
            c.submit_step(&s.login, LoginInput::new()).await,
            Err(ConnectorError::InvalidInput { .. })
        ));
        assert_eq!(
            c.submit_step(&s.login, creds("a", "wrong")).await,
            Err(ConnectorError::BadCredentials)
        );
        assert!(matches!(
            c.start_login(&FlowId::new("nope")).await,
            Err(ConnectorError::UnknownFlow { .. })
        ));
        assert!(matches!(
            c.submit_step(&LoginId::new("zzz"), LoginInput::new()).await,
            Err(ConnectorError::UnknownLogin { .. })
        ));
    }

    #[tokio::test]
    async fn qr_flow_completes_once() {
        let c = MockConnector::new(ServiceKind::WhatsApp);
        let s = c.start_login(&FlowId::new("qr")).await.unwrap();
        assert!(matches!(
            s.step,
            LoginStep::DisplayAndWait {
                kind: DisplayKind::Qr,
                ..
            }
        ));
        assert!(matches!(
            c.submit_step(&s.login, LoginInput::new()).await.unwrap(),
            LoginStep::Complete { .. }
        ));
        assert!(c.submit_step(&s.login, LoginInput::new()).await.is_err());
    }

    #[test]
    fn steps_roundtrip() {
        let steps = vec![
            LoginStep::WebLogin {
                url: "https://x".into(),
            },
            LoginStep::DisplayAndWait {
                kind: DisplayKind::Code,
                data: "123".into(),
            },
            LoginStep::UserInput { fields: vec![] },
        ];
        for step in steps {
            let json = serde_json::to_string(&step).unwrap();
            assert_eq!(serde_json::from_str::<LoginStep>(&json).unwrap(), step);
        }
        let json = serde_json::to_value(LoginStep::WebLogin { url: "u".into() }).unwrap();
        assert_eq!(json, serde_json::json!({"type": "web_login", "url": "u"}));
    }
}
