//! The community registry: a JSON list of theme repositories, like Obsidian's
//! `community-css-themes.json`. Anyone adds a theme with a pull request to the registry
//! repository; the app only reads the list.
//!
//! ```json
//! { "themes": [
//!   { "id": "forest", "repo": "ivan/most-theme-forest" },
//!   { "id": "paper",  "repo": "anna/most-paper", "ref": "v1.0.0" }
//! ] }
//! ```
//!
//! `ref` is an optional branch, tag or commit; without it the default branch (`HEAD`) is used.
//! Name, author and description come from the theme's own `manifest.json`, so the list stays tiny.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::manifest::valid_id;
use crate::{Result, ThemeError};

/// One line of the registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct RegistryEntry {
    /// Theme id: becomes the folder name.
    pub id: String,
    /// GitHub repository `owner/name`.
    pub repo: String,
    /// Branch, tag or commit; the default branch when absent.
    #[serde(default, rename = "ref")]
    pub git_ref: Option<String>,
}

/// The whole list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Registry {
    /// Theme repositories.
    pub themes: Vec<RegistryEntry>,
}

fn name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// True for `owner/name` made of safe characters only.
pub fn valid_repo(repo: &str) -> bool {
    matches!(repo.split_once('/'), Some((o, n)) if name_ok(o) && name_ok(n) && !n.contains('/'))
}

/// A ref may contain `/` (branch `feature/x`) but no `..` or odd characters.
fn valid_ref(r: &str) -> bool {
    !r.is_empty()
        && r.len() <= 100
        && !r.contains("..")
        && !r.starts_with('/')
        && r.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
}

impl Registry {
    /// Parses the list. Broken lines are skipped, so one bad pull request cannot empty the
    /// browser; a list that is not JSON at all is an error. Duplicate ids keep the first line.
    pub fn parse(json: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Raw {
            themes: Vec<serde_json::Value>,
        }
        let raw: Raw =
            serde_json::from_str(json).map_err(|e| ThemeError::Registry(e.to_string()))?;
        let mut themes: Vec<RegistryEntry> = Vec::new();
        for v in raw.themes {
            let Ok(e) = serde_json::from_value::<RegistryEntry>(v) else {
                continue;
            };
            let ref_ok = e.git_ref.as_deref().is_none_or(valid_ref);
            if valid_id(&e.id)
                && valid_repo(&e.repo)
                && ref_ok
                && !themes.iter().any(|t| t.id == e.id)
            {
                themes.push(e);
            }
        }
        Ok(Self { themes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_skips_bad_lines() {
        let r = Registry::parse(
            r#"{"themes":[
                {"id":"forest","repo":"ivan/most-theme-forest"},
                {"id":"paper","repo":"anna/most-paper","ref":"v1.0.0"},
                {"id":"../x","repo":"a/b"},
                {"id":"evil","repo":"a/b/c"},
                {"id":"evil2","repo":"a/b","ref":"../../x"},
                {"id":"forest","repo":"other/dup"},
                {"nope":1}
            ]}"#,
        )
        .expect("list");
        let ids: Vec<_> = r.themes.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["forest", "paper"]);
        assert_eq!(r.themes[1].git_ref.as_deref(), Some("v1.0.0"));
    }

    #[test]
    fn not_json_is_an_error() {
        assert!(Registry::parse("<html>").is_err());
        assert!(Registry::parse(r#"{"other":[]}"#).is_err());
    }
}
