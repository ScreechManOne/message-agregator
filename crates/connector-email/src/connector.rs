//! [`EmailConnector`]: the `Connector` implementation for email.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use most_connector::{
    AccountId, Capabilities, ConnectedAccount, ConnectionState, Connector, ConnectorError, Field,
    FieldKind, FlowId, LoginFlow, LoginId, LoginInput, LoginSession, LoginStep, ServiceKind,
};
use most_types::{Message, OutgoingMessage, TimestampMs};

use crate::config::{Auth, MailboxConfig, Security, ServerConfig};
use crate::error::MailError;
use crate::imap;
use crate::mailbox::{Deps, MailboxHandle};
use crate::providers::{self, Provider};
use crate::secret::Secret;
use crate::smtp;

/// Id of the only flow for now: address plus app password.
pub const FLOW_APP_PASSWORD: &str = "app_password";

const VERIFY_TIMEOUT: Duration = Duration::from_secs(40);

#[derive(Debug, Default)]
struct Inner {
    next_login: u64,
    logins: HashMap<LoginId, ()>,
    mailboxes: HashMap<AccountId, Arc<MailboxHandle>>,
}

/// Connects personal and corporate mailboxes over IMAP and SMTP.
#[derive(Debug)]
pub struct EmailConnector {
    deps: Deps,
    inner: Mutex<Inner>,
}

impl Default for EmailConnector {
    fn default() -> Self {
        Self::new(Deps::null())
    }
}

impl EmailConnector {
    /// Creates a connector that reports events to `deps.events` and new mail to `deps.sink`.
    pub fn new(deps: Deps) -> Self {
        Self {
            deps,
            inner: Mutex::new(Inner::default()),
        }
    }

    /// Hint for the login wizard: which server settings and which kind of password the
    /// provider of `address` needs. `None` for a malformed address.
    pub fn provider_hint(address: &str) -> Option<Provider> {
        providers::for_address(address)
    }

    /// The account id used for an address.
    pub fn account_id(address: &str) -> AccountId {
        AccountId::new(address.trim().to_ascii_lowercase())
    }

    /// Starts watching an already known mailbox, for example one restored from storage at
    /// startup. Replaces a running mailbox of the same address.
    pub async fn add_account(
        &self,
        cfg: MailboxConfig,
    ) -> Result<ConnectedAccount, ConnectorError> {
        let id = Self::account_id(&cfg.address);
        let label = cfg.address.clone();
        let handle = Arc::new(MailboxHandle::spawn(id.clone(), cfg, self.deps.clone()));
        let old = self.lock()?.mailboxes.insert(id.clone(), handle.clone());
        if let Some(old) = old {
            old.stop().await;
        }
        Ok(ConnectedAccount {
            id,
            service: ServiceKind::Email,
            label,
            state: handle.state(),
            connected_at: TimestampMs::now(),
        })
    }

    /// Sends a message through the mailbox `account`.
    pub async fn send(
        &self,
        account: &AccountId,
        msg: OutgoingMessage,
    ) -> Result<Message, ConnectorError> {
        let handle = self
            .lock()?
            .mailboxes
            .get(account)
            .cloned()
            .ok_or_else(|| ConnectorError::UnknownAccount {
                account: account.to_string(),
            })?;
        Ok(handle.send(msg).await?)
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Inner>, ConnectorError> {
        self.inner.lock().map_err(|_| ConnectorError::Internal {
            message: "poisoned lock".into(),
        })
    }
}

fn field(id: &str, label: &str, kind: FieldKind, required: bool) -> Field {
    Field {
        id: id.into(),
        label: label.into(),
        kind,
        required,
    }
}

/// Builds the config from the wizard answers.
fn config_from_input(input: &LoginInput) -> Result<MailboxConfig, ConnectorError> {
    let get = |k: &str| input.get(k).map(|v| v.trim()).filter(|v| !v.is_empty());
    let address = get("address").ok_or_else(|| ConnectorError::InvalidInput {
        message: "enter the email address".into(),
    })?;
    let password = input
        .get("app_password")
        .filter(|p| !p.is_empty())
        .ok_or_else(|| ConnectorError::InvalidInput {
            message: "enter the password".into(),
        })?;
    let provider = providers::for_address(address).ok_or_else(|| ConnectorError::InvalidInput {
        message: "the address looks wrong".into(),
    })?;
    let mut imap_server = provider.imap.clone();
    let mut smtp_server = provider.smtp.clone();
    if let Some(host) = get("imap_host") {
        imap_server = ServerConfig::new(host, 993, Security::Tls);
    }
    if let Some(host) = get("smtp_host") {
        smtp_server = ServerConfig::new(host, 465, Security::Tls);
    }
    Ok(MailboxConfig::new(
        address,
        imap_server,
        smtp_server,
        Auth::Password {
            user: address.to_owned(),
            password: Secret::new(password.clone()),
        },
    ))
}

/// Logs in to IMAP and SMTP once, to tell the user about a wrong password right away.
pub async fn verify(cfg: &MailboxConfig) -> Result<(), MailError> {
    let run = async {
        let mut session = imap::connect(cfg).await?;
        let _ = session.logout().await;
        smtp::check(cfg).await
    };
    tokio::time::timeout(VERIFY_TIMEOUT, run)
        .await
        .map_err(|_| MailError::Network("the server did not answer in time".into()))?
}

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
            id: FlowId::new(FLOW_APP_PASSWORD),
            name: "App password".into(),
            description: "Log in with an address and an app password".into(),
        }]
    }

    async fn start_login(&self, flow: &FlowId) -> Result<LoginSession, ConnectorError> {
        if flow.0 != FLOW_APP_PASSWORD {
            return Err(ConnectorError::UnknownFlow {
                flow: flow.0.clone(),
            });
        }
        let mut inner = self.lock()?;
        inner.next_login += 1;
        let login = LoginId::new(format!("email-login-{}", inner.next_login));
        inner.logins.insert(login.clone(), ());
        Ok(LoginSession {
            login,
            step: LoginStep::UserInput {
                fields: vec![
                    field("address", "Email address", FieldKind::Email, true),
                    field("app_password", "App password", FieldKind::Password, true),
                    field(
                        "imap_host",
                        "IMAP server (if not detected)",
                        FieldKind::Text,
                        false,
                    ),
                    field(
                        "smtp_host",
                        "SMTP server (if not detected)",
                        FieldKind::Text,
                        false,
                    ),
                ],
            },
        })
    }

    async fn submit_step(
        &self,
        login: &LoginId,
        input: LoginInput,
    ) -> Result<LoginStep, ConnectorError> {
        if !self.lock()?.logins.contains_key(login) {
            return Err(ConnectorError::UnknownLogin {
                login: login.0.clone(),
            });
        }
        let cfg = config_from_input(&input)?;
        verify(&cfg).await?;
        let account = self.add_account(cfg).await?;
        self.lock()?.logins.remove(login);
        Ok(LoginStep::Complete { account })
    }

    async fn state(&self, account: &AccountId) -> Option<ConnectionState> {
        self.lock().ok()?.mailboxes.get(account).map(|h| h.state())
    }

    async fn disconnect(&self, account: &AccountId) -> Result<(), ConnectorError> {
        let handle = self.lock()?.mailboxes.remove(account);
        match handle {
            Some(h) => {
                h.stop().await;
                Ok(())
            }
            None => Err(ConnectorError::UnknownAccount {
                account: account.to_string(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_its_service() {
        let c = EmailConnector::default();
        assert_eq!(c.service(), ServiceKind::Email);
        assert_eq!(c.login_flows().len(), 1);
        assert!(c.capabilities().threads);
    }

    #[tokio::test]
    async fn unknown_flow_is_rejected() {
        let result = EmailConnector::default()
            .start_login(&FlowId::new("nope"))
            .await;
        assert!(matches!(result, Err(ConnectorError::UnknownFlow { .. })));
    }

    #[tokio::test]
    async fn unknown_account_has_no_state() {
        let c = EmailConnector::default();
        assert_eq!(c.state(&AccountId::new("x")).await, None);
        assert!(matches!(
            c.disconnect(&AccountId::new("x")).await,
            Err(ConnectorError::UnknownAccount { .. })
        ));
    }

    #[tokio::test]
    async fn wizard_validates_input_without_network() {
        let c = EmailConnector::default();
        let s = c
            .start_login(&FlowId::new(FLOW_APP_PASSWORD))
            .await
            .unwrap();
        let LoginStep::UserInput { fields } = &s.step else {
            panic!("expected user input");
        };
        assert!(
            fields
                .iter()
                .any(|f| f.id == "app_password" && f.kind == FieldKind::Password)
        );

        let bad = LoginInput::from([("address".into(), "nonsense".into())]);
        assert!(matches!(
            c.submit_step(&s.login, bad).await,
            Err(ConnectorError::InvalidInput { .. })
        ));
        let missing = c.submit_step(&LoginId::new("zzz"), LoginInput::new()).await;
        assert!(matches!(missing, Err(ConnectorError::UnknownLogin { .. })));
    }

    #[test]
    fn input_maps_to_provider_settings() {
        let input = LoginInput::from([
            ("address".into(), "Anna@yandex.ru".into()),
            ("app_password".into(), "pw".into()),
        ]);
        let cfg = config_from_input(&input).unwrap();
        assert_eq!(cfg.imap.host, "imap.yandex.com");
        assert_eq!(cfg.auth.user(), "Anna@yandex.ru");
        assert!(!format!("{cfg:?}").contains("\"pw\""));
    }
}
