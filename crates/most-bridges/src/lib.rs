//! mautrix bridges (Telegram, WhatsApp, Discord, Slack) as Most connectors.
//!
//! A [`BridgeConnector`] talks to one bridge over its bridgev2 provisioning HTTP API and
//! implements [`most_connector::Connector`], so the connection wizard drives a bridge exactly
//! like the email connector. Nothing of mautrix is linked or copied; only the documented HTTP
//! contract is used (concept section 4.9, plan package 4).
//!
//! * Login steps `user_input`, `cookies`, `display_and_wait` and `complete` are translated to
//!   [`most_connector::LoginStep`] in [`wire`].
//! * Bridge state events are translated to [`most_connector::ConnectionState`].
//! * [`networks`] holds login flows, capabilities and warning keys of each network.
//!
//! One connector instance acts on behalf of one Matrix user (`matrix_user_id`), so the server
//! creates one per Most user and service. Account ids are `<service>:<bridge login id>`.

pub mod client;
pub mod networks;
pub mod wire;

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use serde_json::{Value, json};

use most_connector::{
    AccountId, Capabilities, ConnectedAccount, ConnectionState, Connector, ConnectorError, FlowId,
    LoginFlow, LoginId, LoginInput, LoginSession, LoginStep,
};
use most_types::{ImportedContact, ServiceKind, TimestampMs};

pub use client::ProvisioningClient;
pub use wire::{TranslateError, Translated};

/// Settings of one bridge.
#[derive(Clone)]
pub struct BridgeConfig {
    /// Network the bridge serves.
    pub service: ServiceKind,
    /// Address of the bridge inside the server network, for example
    /// `http://mautrix-telegram:29317`.
    pub base_url: String,
    /// The bridge's `provisioning.shared_secret`.
    pub provisioning_secret: String,
    /// Matrix user the logins belong to, for example `@alice:example.org`.
    pub matrix_user_id: String,
}

impl std::fmt::Debug for BridgeConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BridgeConfig")
            .field("service", &self.service)
            .field("base_url", &self.base_url)
            .field("provisioning_secret", &"<redacted>")
            .field("matrix_user_id", &self.matrix_user_id)
            .finish()
    }
}

/// The service has no mautrix bridge in Most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("no mautrix bridge for service {0:?}")]
pub struct UnsupportedService(pub ServiceKind);

/// A mautrix bridge exposed as a [`Connector`].
#[derive(Debug)]
pub struct BridgeConnector {
    service: ServiceKind,
    slug: &'static str,
    client: ProvisioningClient,
    /// Pending logins: Most login id to the step the bridge waits for.
    pending: Mutex<HashMap<LoginId, wire::StepRef>>,
}

impl BridgeConnector {
    /// Creates a connector for one bridge.
    pub fn new(config: BridgeConfig) -> Result<Self, UnsupportedService> {
        let slug = networks::slug(config.service).ok_or(UnsupportedService(config.service))?;
        let client = ProvisioningClient::new(
            &config.base_url,
            &config.provisioning_secret,
            &config.matrix_user_id,
        );
        Ok(Self {
            service: config.service,
            slug,
            client,
            pending: Mutex::new(HashMap::new()),
        })
    }

    /// Localization keys of warnings to show before the given flow starts.
    pub fn flow_warnings(&self, flow: &FlowId) -> Vec<&'static str> {
        networks::flow_warnings(self.service, &flow.0)
    }

    /// Whether the flow violates the terms of service of the network (Discord personal mode).
    pub fn flow_violates_tos(&self, flow: &FlowId) -> bool {
        networks::flow_violates_tos(self.service, &flow.0)
    }

    /// Ids of flows offered by Most but missing in the running bridge. An empty list means the
    /// bridge version matches. For manual checks and the health probe of the server.
    pub async fn check_flows(&self) -> Result<Vec<FlowId>, ConnectorError> {
        let live = self.client.flows().await?;
        Ok(self
            .login_flows()
            .into_iter()
            .map(|f| f.id)
            .filter(|id| !live.flows.iter().any(|l| l.id == id.0))
            .collect())
    }

    /// Reads the contact list of one login from the remote network (WhatsApp address book,
    /// Telegram contacts). `Ok(None)` means this network cannot list contacts.
    pub async fn contacts(
        &self,
        account: &AccountId,
    ) -> Result<Option<Vec<ImportedContact>>, ConnectorError> {
        let id = self
            .bridge_login_id(account)
            .ok_or_else(|| ConnectorError::UnknownAccount {
                account: account.0.clone(),
            })?;
        let Some(list) = self.client.contacts(id).await? else {
            return Ok(None);
        };
        Ok(Some(
            list.contacts
                .iter()
                .filter_map(wire::imported_contact)
                .collect(),
        ))
    }

    fn account_id(&self, login_id: &str) -> AccountId {
        AccountId::new(format!("{}:{login_id}", self.slug))
    }

    /// Extracts the bridge login id from an account id of this connector.
    fn bridge_login_id<'a>(&self, account: &'a AccountId) -> Option<&'a str> {
        account
            .as_str()
            .strip_prefix(self.slug)?
            .strip_prefix(':')
            .filter(|id| !id.is_empty())
    }

    fn pending(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, HashMap<LoginId, wire::StepRef>>, ConnectorError> {
        self.pending.lock().map_err(|_| ConnectorError::Internal {
            message: "poisoned lock".into(),
        })
    }

    /// Records the step the bridge waits for and returns the Most step.
    fn accept(&self, login: &LoginId, step: &wire::WireStep) -> Result<LoginStep, ConnectorError> {
        let translated = wire::translate_step(step).map_err(|e| ConnectorError::Internal {
            message: e.to_string(),
        })?;
        match translated {
            Translated::Step(step, step_ref) => {
                self.pending()?.insert(login.clone(), step_ref);
                Ok(step)
            }
            Translated::Complete { login_id, label } => {
                self.pending()?.remove(login);
                Ok(LoginStep::Complete {
                    account: ConnectedAccount {
                        id: self.account_id(&login_id),
                        service: self.service,
                        label,
                        state: ConnectionState::Connected,
                        connected_at: TimestampMs::now(),
                    },
                })
            }
        }
    }
}

#[async_trait]
impl Connector for BridgeConnector {
    fn service(&self) -> ServiceKind {
        self.service
    }

    fn capabilities(&self) -> Capabilities {
        networks::capabilities(self.service).unwrap_or_default()
    }

    fn login_flows(&self) -> Vec<LoginFlow> {
        networks::login_flows(self.service).unwrap_or_default()
    }

    async fn start_login(&self, flow: &FlowId) -> Result<LoginSession, ConnectorError> {
        if !self.login_flows().iter().any(|f| &f.id == flow) {
            return Err(ConnectorError::UnknownFlow {
                flow: flow.0.clone(),
            });
        }
        let step = self.client.start(&flow.0).await?;
        let login = LoginId::new(step.login_id.clone());
        let step = self.accept(&login, &step)?;
        Ok(LoginSession { login, step })
    }

    async fn submit_step(
        &self,
        login: &LoginId,
        input: LoginInput,
    ) -> Result<LoginStep, ConnectorError> {
        let step_ref =
            self.pending()?
                .get(login)
                .cloned()
                .ok_or_else(|| ConnectorError::UnknownLogin {
                    login: login.0.clone(),
                })?;
        let body: Value = match step_ref.step_type.as_str() {
            "display_and_wait" => json!({}),
            "cookies" if input.is_empty() => {
                return Err(ConnectorError::InvalidInput {
                    message: "no cookies were passed".into(),
                });
            }
            _ => wire::cookies_body(&input),
        };
        let next = self
            .client
            .step(&login.0, &step_ref.step_id, &step_ref.step_type, &body)
            .await
            .inspect_err(|e| {
                // The bridge forgot this login: nothing left to retry.
                if matches!(e, ConnectorError::UnknownLogin { .. })
                    && let Ok(mut pending) = self.pending()
                {
                    pending.remove(login);
                }
            })?;
        self.accept(login, &next)
    }

    async fn state(&self, account: &AccountId) -> Option<ConnectionState> {
        let id = self.bridge_login_id(account)?;
        let who = self.client.whoami().await.ok()?;
        let login = who.logins.iter().find(|l| l.id == id)?;
        Some(wire::connection_state(&login.state.state_event))
    }

    async fn disconnect(&self, account: &AccountId) -> Result<(), ConnectorError> {
        let id = self
            .bridge_login_id(account)
            .ok_or_else(|| ConnectorError::UnknownAccount {
                account: account.0.clone(),
            })?;
        self.client.logout(id).await
    }
}
