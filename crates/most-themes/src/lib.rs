//! Community themes of Most.
//!
//! A theme is a public GitHub repository with `manifest.json` and `theme.css` (and an optional
//! `screenshot.png`). A theme is CSS only: it overrides the design tokens documented in
//! `design/tokens.css` and may restyle classes. It can never run code or fetch remote resources;
//! [`css::check`] enforces that before a theme is stored or applied.
//!
//! * [`manifest`]: the `manifest.json` format and its validation.
//! * [`css`]: the CSS safety check.
//! * [`registry`]: the community list (`themes.json`) the theme browser reads.
//! * [`store`]: installed themes on disk.
//! * [`fetch`]: downloading registry and theme files, with size limits and a host allowlist.

pub mod css;
pub mod fetch;
pub mod manifest;
pub mod registry;
pub mod store;

/// Version of the app the manifest field `minAppVersion` is compared with.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Everything that can go wrong with a theme.
#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    /// The manifest is malformed or breaks a rule.
    #[error("manifest: {0}")]
    Manifest(String),
    /// The CSS uses something a theme may not use.
    #[error("css: {0}")]
    Css(String),
    /// The registry list is malformed.
    #[error("registry: {0}")]
    Registry(String),
    /// A download failed or was refused.
    #[error("download: {0}")]
    Fetch(String),
    /// Disk problem.
    #[error("storage: {0}")]
    Io(#[from] std::io::Error),
    /// The theme is not installed.
    #[error("theme {0} is not installed")]
    NotInstalled(String),
}

/// Result of theme operations.
pub type Result<T> = std::result::Result<T, ThemeError>;
