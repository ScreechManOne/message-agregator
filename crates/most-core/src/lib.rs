//! Client core of Most: Matrix sync, local cache and search.
//!
//! All application logic lives here, independent of the desktop shell, so the same core can
//! later power web (WASM) and mobile builds. The Tauri app only exposes [`api::CoreApi`] as
//! commands and forwards [`api::CoreEvent`]s to the interface.
//!
//! The contract is in [`api`]; [`api::StubCore`] answers with fake data so the shell and the
//! interface can be built before the real core exists. [`bindings`] generates the TypeScript
//! types of the whole contract.

#![recursion_limit = "256"]

pub mod api;
pub mod bindings;
pub mod client;
pub mod contacts;
pub mod export;
pub mod folders;
pub mod matrix_core;
pub mod media;
pub mod search;
pub mod services;
pub mod store;
pub mod sync;
pub mod timeline;

pub use client::CoreConfig;
pub use matrix_core::MatrixCore;

use most_connector::Connector;
use serde::Serialize;
use specta::Type;

/// Basic facts about the running app, shown in the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct AppInfo {
    /// Product name.
    pub name: &'static str,
    /// Version of the build.
    pub version: &'static str,
}

/// Registry of connectors the user can set up.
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
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a connector the user can set up.
    pub fn register(&mut self, connector: Box<dyn Connector>) {
        self.connectors.push(connector);
    }

    /// Registered connectors.
    pub fn connectors(&self) -> &[Box<dyn Connector>] {
        &self.connectors
    }

    /// Facts about the running app.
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
