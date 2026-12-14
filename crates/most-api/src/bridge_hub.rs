//! The mautrix bridges of the server as per-user connectors.
//!
//! A [`BridgeConnector`] acts for one Matrix user, so the hub builds one per user and
//! service on first use and keeps it (it holds the logins that are still waiting for steps).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use most_bridges::{BridgeConfig, BridgeConnector};
use most_connector::Connector;
use most_types::ServiceKind;

use crate::matrix::UserConnectors;

/// Address and secret of one bridge.
#[derive(Clone)]
pub struct BridgeEndpoint {
    /// Network of the bridge.
    pub service: ServiceKind,
    /// Address inside the server network.
    pub base_url: String,
    /// The bridge's `provisioning.shared_secret`.
    pub provisioning_secret: String,
}

impl std::fmt::Debug for BridgeEndpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BridgeEndpoint")
            .field("service", &self.service)
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

/// All bridges of the server.
#[derive(Debug)]
pub struct BridgeHub {
    domain: String,
    endpoints: Vec<BridgeEndpoint>,
    cache: Mutex<HashMap<(String, ServiceKind), Arc<BridgeConnector>>>,
}

impl BridgeHub {
    /// Creates the hub for the given bridges of the Matrix server `domain`.
    pub fn new(domain: impl Into<String>, endpoints: Vec<BridgeEndpoint>) -> Self {
        Self {
            domain: domain.into(),
            endpoints,
            cache: Mutex::default(),
        }
    }

    /// Reads the bridges from the environment: `MOST_BRIDGE_<NAME>_URL` and
    /// `MOST_BRIDGE_<NAME>_SECRET` for TELEGRAM, WHATSAPP, DISCORD, SLACK and EMAIL. A bridge
    /// without both values is not offered.
    pub fn from_env(domain: impl Into<String>) -> Self {
        let endpoints = [
            ("TELEGRAM", ServiceKind::Telegram),
            ("WHATSAPP", ServiceKind::WhatsApp),
            ("DISCORD", ServiceKind::Discord),
            ("SLACK", ServiceKind::Slack),
            ("EMAIL", ServiceKind::Email),
        ]
        .into_iter()
        .filter_map(|(name, service)| {
            let base_url = std::env::var(format!("MOST_BRIDGE_{name}_URL")).ok()?;
            let provisioning_secret = std::env::var(format!("MOST_BRIDGE_{name}_SECRET")).ok()?;
            (!base_url.is_empty() && !provisioning_secret.is_empty()).then_some(BridgeEndpoint {
                service,
                base_url,
                provisioning_secret,
            })
        })
        .collect();
        Self::new(domain, endpoints)
    }
}

impl UserConnectors for BridgeHub {
    fn services(&self) -> Vec<ServiceKind> {
        ServiceKind::ALL
            .into_iter()
            .filter(|s| self.endpoints.iter().any(|e| e.service == *s))
            .collect()
    }

    fn connector(&self, email: &str, service: ServiceKind) -> Option<Arc<dyn Connector>> {
        let endpoint = self.endpoints.iter().find(|e| e.service == service)?;
        let matrix_user = format!("@{}:{}", most_types::matrix_username(email), self.domain);
        let mut cache = self.cache.lock().ok()?;
        let key = (matrix_user.clone(), service);
        if let Some(connector) = cache.get(&key) {
            return Some(connector.clone() as Arc<dyn Connector>);
        }
        let connector = Arc::new(
            BridgeConnector::new(BridgeConfig {
                service,
                base_url: endpoint.base_url.clone(),
                provisioning_secret: endpoint.provisioning_secret.clone(),
                matrix_user_id: matrix_user,
            })
            .ok()?,
        );
        cache.insert(key, connector.clone());
        Some(connector as Arc<dyn Connector>)
    }
}
