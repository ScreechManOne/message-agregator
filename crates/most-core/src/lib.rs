//! Client core of Most: Matrix sync, local cache and search.
//!
//! All application logic lives here, independent of the desktop shell, so
//! the same core can later power web (WASM) and mobile builds. The Tauri
//! app only exposes these functions as commands.

use most_connector::Connector;
use serde::Serialize;

/// Basic facts about the running app, shown in the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppInfo {
    pub name: &'static str,
    pub version: &'static str,
}

/// The client core. Holds connectors and, later, the Matrix client.
#[derive(Default)]
pub struct Core {
    connectors: Vec<Box<dyn Connector>>,
}

impl std::fmt::Debug for Core {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Core")
            .field("connectors", &self.connectors.len())
            .finish()
    }
}

impl Core {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a connector the user can set up.
    pub fn register(&mut self, connector: Box<dyn Connector>) {
        self.connectors.push(connector);
    }

    pub fn connectors(&self) -> &[Box<dyn Connector>] {
        &self.connectors
    }

    pub fn app_info(&self) -> AppInfo {
        AppInfo {
            name: "Мост",
            version: env!("CARGO_PKG_VERSION"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_workspace_version() {
        assert_eq!(Core::new().app_info().version, env!("CARGO_PKG_VERSION"));
    }
}
