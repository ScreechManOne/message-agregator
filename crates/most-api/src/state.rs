//! Shared state of the API server.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use argon2::{Argon2, Params};
use most_analytics::{Event, EventSink};
use most_connector::{Connector, ServiceKind};
use most_types::UserId;
use sqlx::PgPool;

use crate::crypto::TokenCipher;
use crate::error::ApiError;
use crate::matrix::{MatrixAdmin, UserConnectors};
use crate::ratelimit::LoginLimiter;

/// Connectors available on this server, one per service.
#[derive(Default)]
pub struct Connectors {
    map: HashMap<ServiceKind, Arc<dyn Connector>>,
}

impl std::fmt::Debug for Connectors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.map.keys()).finish()
    }
}

impl Connectors {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a connector, replacing any earlier one for the same service.
    pub fn register(&mut self, connector: Arc<dyn Connector>) -> &mut Self {
        self.map.insert(connector.service(), connector);
        self
    }

    /// The connector of a service.
    pub fn get(&self, service: ServiceKind) -> Option<&Arc<dyn Connector>> {
        self.map.get(&service)
    }

    /// Every connector in display order of [`ServiceKind::ALL`].
    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn Connector>> {
        ServiceKind::ALL.iter().filter_map(|s| self.map.get(s))
    }
}

/// A login that was started and is waiting for steps. Belongs to one user.
#[derive(Debug, Clone)]
pub(crate) struct PendingLogin {
    pub user: UserId,
    pub service: ServiceKind,
    pub started: Instant,
}

/// How long an unfinished login stays valid.
pub(crate) const LOGIN_TTL: Duration = Duration::from_secs(15 * 60);

/// Shared state of the API server.
#[derive(Clone)]
pub struct AppState {
    pub(crate) db: PgPool,
    pub(crate) events: Arc<dyn EventSink>,
    pub(crate) connectors: Arc<Connectors>,
    pub(crate) cipher: Arc<TokenCipher>,
    pub(crate) hasher: Arc<Argon2<'static>>,
    pub(crate) logins: Arc<Mutex<HashMap<String, PendingLogin>>>,
    pub(crate) matrix: Option<Arc<MatrixAdmin>>,
    pub(crate) user_connectors: Option<Arc<dyn UserConnectors>>,
    pub(crate) limiter: Arc<LoginLimiter>,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("connectors", &self.connectors)
            .finish_non_exhaustive()
    }
}

impl AppState {
    /// Creates the state. Password hashing uses the Argon2id defaults.
    pub fn new(
        db: PgPool,
        events: Arc<dyn EventSink>,
        connectors: Connectors,
        cipher: TokenCipher,
    ) -> Self {
        Self {
            db,
            events,
            connectors: Arc::new(connectors),
            cipher: Arc::new(cipher),
            hasher: Arc::new(Argon2::default()),
            logins: Arc::default(),
            matrix: None,
            user_connectors: None,
            limiter: Arc::default(),
        }
    }

    /// Creates a Matrix user for every new account (and checks adopted ones).
    pub fn with_matrix(mut self, matrix: MatrixAdmin) -> Self {
        self.matrix = Some(Arc::new(matrix));
        self
    }

    /// Adds connectors that act for one Matrix user, such as the bridges.
    pub fn with_user_connectors(mut self, connectors: Arc<dyn UserConnectors>) -> Self {
        self.user_connectors = Some(connectors);
        self
    }

    /// The connector of `service` for `user`: a shared one, or one made for the user.
    pub(crate) async fn connector_for(
        &self,
        user: &UserId,
        service: ServiceKind,
    ) -> Result<Option<Arc<dyn Connector>>, ApiError> {
        if let Some(shared) = self.connectors.get(service) {
            return Ok(Some(shared.clone()));
        }
        let Some(hub) = &self.user_connectors else {
            return Ok(None);
        };
        if !hub.services().contains(&service) {
            return Ok(None);
        }
        let email: String = sqlx::query_scalar("select email from users where id = $1")
            .bind(user.as_str())
            .fetch_one(&self.db)
            .await?;
        Ok(hub.connector(&email, service))
    }

    /// Every connector `user` can use, in display order.
    pub(crate) async fn connectors_for(
        &self,
        user: &UserId,
    ) -> Result<Vec<Arc<dyn Connector>>, ApiError> {
        let mut out = Vec::new();
        for service in ServiceKind::ALL {
            if let Some(connector) = self.connector_for(user, service).await? {
                out.push(connector);
            }
        }
        Ok(out)
    }

    /// Replaces the Argon2id parameters used for **new** passwords. Existing hashes keep
    /// verifying with the parameters stored inside them. Tests use cheap parameters.
    pub fn with_argon2_params(mut self, params: Params) -> Self {
        self.hasher = Arc::new(Argon2::new(
            argon2::Algorithm::Argon2id,
            argon2::Version::V0x13,
            params,
        ));
        self
    }

    /// The database pool.
    pub fn db(&self) -> &PgPool {
        &self.db
    }

    /// The encrypted token storage of connections, see [`crate::connections`].
    pub fn cipher(&self) -> &TokenCipher {
        &self.cipher
    }

    /// Records an event. A failing sink never breaks the request: it is logged and ignored.
    pub(crate) fn record(&self, event: Event) {
        if let Err(error) = self.events.record(event) {
            tracing::warn!(%error, "event dropped");
        }
    }
}
