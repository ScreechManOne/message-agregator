//! `manifest.json` of a theme.
//!
//! ```json
//! {
//!   "name": "Forest",
//!   "version": "1.2.0",
//!   "author": "Ivan",
//!   "minAppVersion": "0.1.0",
//!   "modes": ["light", "dark"],
//!   "description": "Calm green theme"
//! }
//! ```

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{Result, ThemeError};

/// Color scheme a theme supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Light interface.
    Light,
    /// Dark interface.
    Dark,
}

/// Parsed and validated manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThemeManifest {
    /// Display name, 1 to 60 characters.
    pub name: String,
    /// Version `MAJOR.MINOR.PATCH`.
    pub version: String,
    /// Author name, 1 to 60 characters.
    pub author: String,
    /// Oldest app version the theme works with, `MAJOR.MINOR.PATCH`.
    pub min_app_version: String,
    /// Supported color schemes, at least one.
    pub modes: Vec<Mode>,
    /// Short description, up to 280 characters.
    #[serde(default)]
    pub description: String,
}

/// Parses `MAJOR.MINOR.PATCH` (an optional `-suffix` is ignored for ordering).
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.split(['-', '+']).next()?;
    let mut it = core.split('.');
    let parts = (
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
    );
    it.next().is_none().then_some(parts)
}

/// A theme id is the lowercase name of its folder: `a-z`, `0-9`, `-`, `_`, up to 64 characters.
/// The strict form keeps ids safe to use as directory names.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && !id.starts_with(['-', '_'])
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

impl ThemeManifest {
    /// Parses and validates `manifest.json`.
    pub fn parse(json: &str) -> Result<Self> {
        let m: Self =
            serde_json::from_str(json).map_err(|e| ThemeError::Manifest(e.to_string()))?;
        m.validate()?;
        Ok(m)
    }

    /// Checks every rule of the format.
    pub fn validate(&self) -> Result<()> {
        let err = |s: &str| Err(ThemeError::Manifest(s.to_owned()));
        let len_ok = |s: &str, max: usize| !s.trim().is_empty() && s.chars().count() <= max;
        if !len_ok(&self.name, 60) {
            return err("name must be 1 to 60 characters");
        }
        if !len_ok(&self.author, 60) {
            return err("author must be 1 to 60 characters");
        }
        if parse_version(&self.version).is_none() {
            return err("version must look like 1.2.3");
        }
        if parse_version(&self.min_app_version).is_none() {
            return err("minAppVersion must look like 1.2.3");
        }
        if self.modes.is_empty() {
            return err("modes must list at least one of light, dark");
        }
        if self.description.chars().count() > 280 {
            return err("description is longer than 280 characters");
        }
        Ok(())
    }

    /// True when the running app is new enough for this theme.
    pub fn works_with(&self, app_version: &str) -> bool {
        match (
            parse_version(&self.min_app_version),
            parse_version(app_version),
        ) {
            (Some(min), Some(app)) => app >= min,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: &str = r#"{"name":"Forest","version":"1.2.0","author":"Ivan","minAppVersion":"0.1.0","modes":["light","dark"]}"#;

    #[test]
    fn parses_a_valid_manifest() {
        let m = ThemeManifest::parse(OK).expect("valid");
        assert_eq!(m.modes, vec![Mode::Light, Mode::Dark]);
        assert!(m.description.is_empty());
    }

    #[test]
    fn rejects_broken_manifests() {
        for bad in [
            "not json",
            r#"{"name":"","version":"1.0.0","author":"a","minAppVersion":"0.1.0","modes":["dark"]}"#,
            r#"{"name":"a","version":"1.0","author":"a","minAppVersion":"0.1.0","modes":["dark"]}"#,
            r#"{"name":"a","version":"1.0.0","author":"a","minAppVersion":"x","modes":["dark"]}"#,
            r#"{"name":"a","version":"1.0.0","author":"a","minAppVersion":"0.1.0","modes":[]}"#,
            r#"{"name":"a","version":"1.0.0","author":"a","minAppVersion":"0.1.0","modes":["sepia"]}"#,
        ] {
            assert!(ThemeManifest::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn compares_app_versions() {
        let m = ThemeManifest::parse(OK).expect("valid");
        assert!(m.works_with("0.1.0"));
        assert!(m.works_with("0.10.2"));
        assert!(
            !ThemeManifest {
                min_app_version: "0.2.0".into(),
                ..m
            }
            .works_with("0.1.9")
        );
    }

    #[test]
    fn ids_are_safe_directory_names() {
        for ok in ["forest", "my-theme_2"] {
            assert!(valid_id(ok), "{ok}");
        }
        for bad in ["", "..", "a/b", "A", "-x", "a b", "a.b", &"x".repeat(65)] {
            assert!(!valid_id(bad), "{bad}");
        }
    }
}
