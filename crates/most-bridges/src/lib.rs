//! mautrix bridges (Telegram, WhatsApp, Discord, Slack) and the Most email bridge as connectors.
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
//! * Discord is the exception: mautrix-discord is not a bridgev2 bridge and has its own
//!   provisioning API (`/_matrix/provision/v1`, QR login over WebSocket), see
//!   [`legacy_discord`].
//!
//! One connector instance acts on behalf of one Matrix user (`matrix_user_id`), so the server
//! creates one per Most user and service. Account ids are `<service>:<bridge login id>`.

pub mod client;
pub mod legacy_discord;
pub mod networks;
pub mod wire;

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use serde_json::{Value, json};

use most_connector::{
    AccountId, Capabilities, ConnectedAccount, ConnectionState, Connector, ConnectorError,
    DisplayKind, Field, FieldKind, FlowId, LoginFlow, LoginId, LoginInput, LoginSession, LoginStep,
};
use most_types::{ImportedContact, ServiceKind, TimestampMs};

pub use client::ProvisioningClient;
pub use legacy_discord::LegacyDiscordClient;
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
    backend: Backend,
    /// Pending logins: Most login id to the step the bridge waits for.
    pending: Mutex<HashMap<LoginId, wire::StepRef>>,
    /// Pending Discord logins (the legacy bridge has no login ids of its own).
    discord_pending: Mutex<HashMap<LoginId, DiscordPending>>,
    login_counter: AtomicU64,
}

/// Which provisioning API a bridge speaks.
#[derive(Debug)]
enum Backend {
    /// bridgev2: Telegram, WhatsApp, Slack and the Most email bridge (same API shape).
    V2(ProvisioningClient),
    /// mautrix-discord.
    Discord(LegacyDiscordClient),
}

/// State of a Discord login between two steps.
#[derive(Debug)]
enum DiscordPending {
    /// Waits for a token. `bot` adds the `Bot ` prefix the bridge expects.
    Token { bot: bool },
    /// The QR WebSocket of the bridge.
    Qr(tokio::sync::mpsc::Receiver<legacy_discord::QrEvent>),
}

impl BridgeConnector {
    /// Creates a connector for one bridge.
    pub fn new(config: BridgeConfig) -> Result<Self, UnsupportedService> {
        let slug = networks::slug(config.service).ok_or(UnsupportedService(config.service))?;
        let backend = if config.service == ServiceKind::Discord {
            Backend::Discord(LegacyDiscordClient::new(
                &config.base_url,
                &config.provisioning_secret,
                &config.matrix_user_id,
            ))
        } else {
            Backend::V2(ProvisioningClient::new(
                &config.base_url,
                &config.provisioning_secret,
                &config.matrix_user_id,
            ))
        };
        Ok(Self {
            service: config.service,
            slug,
            backend,
            pending: Mutex::new(HashMap::new()),
            discord_pending: Mutex::new(HashMap::new()),
            login_counter: AtomicU64::new(0),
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
        let client = match &self.backend {
            Backend::V2(client) => client,
            // The legacy API has no flow list: a working `ping` proves the paths exist.
            Backend::Discord(client) => return client.ping().await.map(|_| Vec::new()),
        };
        let live = client.flows().await?;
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
        let client = match &self.backend {
            Backend::V2(client) => client,
            // The legacy Discord bridge has no contact list.
            Backend::Discord(_) => return Ok(None),
        };
        let Some(list) = client.contacts(id).await? else {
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

/// Field of the Discord token step.
fn discord_token_field() -> Field {
    Field {
        id: "token".into(),
        label: "Токен".into(),
        kind: FieldKind::Password,
        required: true,
    }
}

impl BridgeConnector {
    fn discord_pending(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, HashMap<LoginId, DiscordPending>>, ConnectorError> {
        self.discord_pending
            .lock()
            .map_err(|_| ConnectorError::Internal {
                message: "poisoned lock".into(),
            })
    }

    fn discord_complete(&self, login: &legacy_discord::LegacyLogin) -> LoginStep {
        LoginStep::Complete {
            account: ConnectedAccount {
                id: self.account_id(&login.id),
                service: self.service,
                label: login.label(),
                state: ConnectionState::Connected,
                connected_at: TimestampMs::now(),
            },
        }
    }

    /// Shows a QR code or finishes/fails the login, depending on the bridge event.
    fn discord_qr_step(
        &self,
        login: &LoginId,
        event: legacy_discord::QrEvent,
        rx: tokio::sync::mpsc::Receiver<legacy_discord::QrEvent>,
    ) -> Result<LoginStep, ConnectorError> {
        use legacy_discord::QrEvent;
        match event {
            QrEvent::Code { code, .. } => {
                self.discord_pending()?
                    .insert(login.clone(), DiscordPending::Qr(rx));
                Ok(LoginStep::DisplayAndWait {
                    kind: DisplayKind::Qr,
                    data: code,
                })
            }
            QrEvent::Done(done) => Ok(self.discord_complete(&done)),
            QrEvent::Failed(e) => Err(e),
            QrEvent::Closed => Err(ConnectorError::Network {
                message: "the bridge closed the login connection".into(),
            }),
        }
    }

    async fn discord_start(
        &self,
        client: &LegacyDiscordClient,
        flow: &FlowId,
    ) -> Result<LoginSession, ConnectorError> {
        let n = self.login_counter.fetch_add(1, Ordering::Relaxed);
        let login = LoginId::new(format!("discord-{}-{n}", TimestampMs::now().0));
        match flow.0.as_str() {
            networks::discord::QR => {
                let mut rx = client.qr_login().await?;
                let first = tokio::time::timeout(legacy_discord::QR_WAIT_TIMEOUT, rx.recv())
                    .await
                    .map_err(|_| ConnectorError::Network {
                        message: "the bridge did not send a QR code".into(),
                    })?
                    .unwrap_or(legacy_discord::QrEvent::Closed);
                let step = self.discord_qr_step(&login, first, rx)?;
                Ok(LoginSession { login, step })
            }
            networks::discord::USER | networks::discord::BOT => {
                let bot = flow.0 == networks::discord::BOT;
                self.discord_pending()?
                    .insert(login.clone(), DiscordPending::Token { bot });
                Ok(LoginSession {
                    login,
                    step: LoginStep::UserInput {
                        fields: vec![discord_token_field()],
                    },
                })
            }
            other => Err(ConnectorError::UnknownFlow {
                flow: other.to_owned(),
            }),
        }
    }

    async fn discord_submit(
        &self,
        client: &LegacyDiscordClient,
        login: &LoginId,
        input: LoginInput,
    ) -> Result<LoginStep, ConnectorError> {
        let pending =
            self.discord_pending()?
                .remove(login)
                .ok_or_else(|| ConnectorError::UnknownLogin {
                    login: login.0.clone(),
                })?;
        match pending {
            DiscordPending::Token { bot } => {
                let raw = input.get("token").map(|t| t.trim()).unwrap_or_default();
                // Users paste tokens with the prefix the bridge command uses.
                let raw = raw.strip_prefix("Bot ").unwrap_or(raw).trim();
                if raw.is_empty() || raw.contains(char::is_whitespace) {
                    self.discord_pending()?
                        .insert(login.clone(), DiscordPending::Token { bot });
                    return Err(ConnectorError::InvalidInput {
                        message: "the token is empty or contains spaces".into(),
                    });
                }
                let token = if bot {
                    format!("Bot {raw}")
                } else {
                    raw.to_owned()
                };
                match client.token_login(&token).await {
                    Ok(done) => Ok(self.discord_complete(&done)),
                    Err(e) => {
                        // A wrong token or a network fault can be retried in the same wizard.
                        if matches!(
                            e,
                            ConnectorError::BadCredentials
                                | ConnectorError::InvalidInput { .. }
                                | ConnectorError::Network { .. }
                        ) {
                            self.discord_pending()?
                                .insert(login.clone(), DiscordPending::Token { bot });
                        }
                        Err(e)
                    }
                }
            }
            DiscordPending::Qr(mut rx) => {
                let event = tokio::time::timeout(legacy_discord::QR_WAIT_TIMEOUT, rx.recv())
                    .await
                    .map_err(|_| ConnectorError::Network {
                        message: "timeout waiting for the QR scan".into(),
                    })?
                    .unwrap_or(legacy_discord::QrEvent::Closed);
                self.discord_qr_step(login, event, rx)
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
        let client = match &self.backend {
            Backend::V2(client) => client,
            Backend::Discord(client) => return self.discord_start(client, flow).await,
        };
        let step = client.start(&flow.0).await?;
        let login = LoginId::new(step.login_id.clone());
        let step = self.accept(&login, &step)?;
        Ok(LoginSession { login, step })
    }

    async fn submit_step(
        &self,
        login: &LoginId,
        input: LoginInput,
    ) -> Result<LoginStep, ConnectorError> {
        let client = match &self.backend {
            Backend::V2(client) => client,
            Backend::Discord(client) => return self.discord_submit(client, login, input).await,
        };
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
        let next = client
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
        let client = match &self.backend {
            Backend::V2(client) => client,
            Backend::Discord(client) => {
                let ping = client.ping().await.ok()?;
                // A logged out bridge has no id left, so it answers for any account.
                if ping.logged_in && ping.id != id {
                    return None;
                }
                return Some(legacy_discord::connection_state(&ping));
            }
        };
        let who = client.whoami().await.ok()?;
        let login = who.logins.iter().find(|l| l.id == id)?;
        Some(wire::connection_state(&login.state.state_event))
    }

    async fn disconnect(&self, account: &AccountId) -> Result<(), ConnectorError> {
        let id = self
            .bridge_login_id(account)
            .ok_or_else(|| ConnectorError::UnknownAccount {
                account: account.0.clone(),
            })?;
        match &self.backend {
            Backend::V2(client) => client.logout(id).await,
            Backend::Discord(client) => client.logout().await,
        }
    }
}
