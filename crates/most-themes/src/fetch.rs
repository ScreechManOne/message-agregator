//! Downloading the registry and theme files.
//!
//! Only `https` is used. Registry files may come from any https address (the address is a
//! setting), but theme files come only from `raw.githubusercontent.com`, built from the
//! validated `owner/name` and `ref` of a registry entry. Every download has a size limit.

use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures::future::join_all;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::manifest::ThemeManifest;
use crate::registry::{Registry, RegistryEntry, valid_repo};
use crate::{Result, ThemeError, css};

/// Default address of the community list. Changeable in settings.
pub const DEFAULT_REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/ScreechManOne/most-community-themes/main/themes.json";

const MAX_JSON_BYTES: usize = 256 * 1024;
const MAX_SCREENSHOT_BYTES: usize = 400 * 1024;
const MAX_CATALOG: usize = 200;

/// HTTP GET behind a trait so tests need no network.
#[async_trait]
pub trait Transport: Send + Sync {
    /// Returns the body, or `None` for 404. Fails when the body exceeds `max_bytes`.
    async fn get(&self, url: &str, max_bytes: usize) -> Result<Option<Vec<u8>>>;
}

/// Real transport over `reqwest` (rustls).
#[derive(Debug, Clone)]
pub struct HttpTransport {
    client: reqwest::Client,
}

impl HttpTransport {
    /// Client with a timeout, https only and a bounded redirect count.
    pub fn new() -> Result<Self> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .https_only(true)
            .redirect(reqwest::redirect::Policy::limited(3))
            .user_agent("most-themes")
            .build()
            .map_err(|e| ThemeError::Fetch(e.to_string()))?;
        Ok(Self { client })
    }
}

#[async_trait]
impl Transport for HttpTransport {
    async fn get(&self, url: &str, max_bytes: usize) -> Result<Option<Vec<u8>>> {
        let fail = |e: reqwest::Error| ThemeError::Fetch(e.to_string());
        let mut resp = self.client.get(url).send().await.map_err(fail)?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(ThemeError::Fetch(format!("{url}: HTTP {}", resp.status())));
        }
        let mut body = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(fail)? {
            body.extend_from_slice(&chunk);
            if body.len() > max_bytes {
                return Err(ThemeError::Fetch(format!(
                    "{url}: larger than {max_bytes} bytes"
                )));
            }
        }
        Ok(Some(body))
    }
}

fn utf8(bytes: Vec<u8>, what: &str) -> Result<String> {
    String::from_utf8(bytes).map_err(|_| ThemeError::Fetch(format!("{what} is not UTF-8 text")))
}

/// Downloads and parses the community list.
pub async fn fetch_registry(http: &dyn Transport, url: &str) -> Result<Registry> {
    if !url.starts_with("https://") {
        return Err(ThemeError::Registry(
            "registry address must start with https://".into(),
        ));
    }
    let body = http
        .get(url, MAX_JSON_BYTES)
        .await?
        .ok_or_else(|| ThemeError::Registry("registry not found (404)".into()))?;
    Registry::parse(&utf8(body, "registry")?)
}

fn raw_url(entry: &RegistryEntry, file: &str) -> Result<String> {
    if !valid_repo(&entry.repo) {
        return Err(ThemeError::Fetch(format!(
            "bad repository {:?}",
            entry.repo
        )));
    }
    let git_ref = entry.git_ref.as_deref().unwrap_or("HEAD");
    Ok(format!(
        "https://raw.githubusercontent.com/{}/{git_ref}/{file}",
        entry.repo
    ))
}

/// Files of a theme repository, not yet stored.
#[derive(Debug, Clone)]
pub struct FetchedTheme {
    /// Raw `manifest.json` text (stored as is).
    pub manifest_json: String,
    /// Parsed manifest.
    pub manifest: ThemeManifest,
    /// Checked CSS.
    pub css: String,
}

/// Downloads `manifest.json` and `theme.css` of a registry entry and checks both.
pub async fn fetch_theme(http: &dyn Transport, entry: &RegistryEntry) -> Result<FetchedTheme> {
    let missing = |f: &str| ThemeError::Fetch(format!("{} has no {f}", entry.repo));
    let manifest_json = utf8(
        http.get(&raw_url(entry, "manifest.json")?, MAX_JSON_BYTES)
            .await?
            .ok_or_else(|| missing("manifest.json"))?,
        "manifest.json",
    )?;
    let manifest = ThemeManifest::parse(&manifest_json)?;
    let css_text = utf8(
        http.get(&raw_url(entry, "theme.css")?, css::MAX_CSS_BYTES)
            .await?
            .ok_or_else(|| missing("theme.css"))?,
        "theme.css",
    )?;
    css::check(&css_text)?;
    Ok(FetchedTheme {
        manifest_json,
        manifest,
        css: css_text,
    })
}

/// A line of the theme browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CatalogItem {
    /// Registry id.
    pub id: String,
    /// `owner/name`.
    pub repo: String,
    /// Manifest, absent when the repository could not be read.
    pub manifest: Option<ThemeManifest>,
    /// Why the manifest is absent.
    pub error: Option<String>,
    /// Preview as a `data:` URL, when the repository has a `screenshot.png` or `.jpg`.
    pub screenshot: Option<String>,
}

fn image_mime(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("image/png")
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else {
        None
    }
}

async fn catalog_item(http: &dyn Transport, e: &RegistryEntry) -> CatalogItem {
    let mut item = CatalogItem {
        id: e.id.clone(),
        repo: e.repo.clone(),
        manifest: None,
        error: None,
        screenshot: None,
    };
    let manifest = async {
        let url = raw_url(e, "manifest.json")?;
        let body = http
            .get(&url, MAX_JSON_BYTES)
            .await?
            .ok_or_else(|| ThemeError::Fetch(format!("{} has no manifest.json", e.repo)))?;
        ThemeManifest::parse(&utf8(body, "manifest.json")?)
    }
    .await;
    match manifest {
        Ok(m) => item.manifest = Some(m),
        Err(err) => {
            item.error = Some(err.to_string());
            return item;
        }
    }
    for name in ["screenshot.png", "screenshot.jpg"] {
        let Ok(url) = raw_url(e, name) else { break };
        if let Ok(Some(bytes)) = http.get(&url, MAX_SCREENSHOT_BYTES).await
            && let Some(mime) = image_mime(&bytes)
        {
            item.screenshot = Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)));
            break;
        }
    }
    item
}

/// Reads every registry entry (at most 200) in parallel. Never fails as a whole: a broken
/// repository only gets its own `error`.
pub async fn fetch_catalog(http: &dyn Transport, registry: &Registry) -> Vec<CatalogItem> {
    join_all(
        registry
            .themes
            .iter()
            .take(MAX_CATALOG)
            .map(|e| catalog_item(http, e)),
    )
    .await
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    struct Fake(HashMap<String, Vec<u8>>);

    #[async_trait]
    impl Transport for Fake {
        async fn get(&self, url: &str, max: usize) -> Result<Option<Vec<u8>>> {
            Ok(self.0.get(url).filter(|b| b.len() <= max).cloned())
        }
    }

    const MANIFEST: &str = r#"{"name":"Forest","version":"1.0.0","author":"Ivan","minAppVersion":"0.1.0","modes":["dark"]}"#;

    fn fake(css: &str) -> Fake {
        let base = "https://raw.githubusercontent.com/ivan/forest/HEAD/";
        let mut m = HashMap::new();
        m.insert(format!("{base}manifest.json"), MANIFEST.as_bytes().to_vec());
        m.insert(format!("{base}theme.css"), css.as_bytes().to_vec());
        m.insert(
            format!("{base}screenshot.png"),
            vec![0x89, b'P', b'N', b'G', 1, 2],
        );
        Fake(m)
    }

    fn entry() -> RegistryEntry {
        RegistryEntry {
            id: "forest".into(),
            repo: "ivan/forest".into(),
            git_ref: None,
        }
    }

    #[tokio::test]
    async fn downloads_a_theme() {
        let t = fetch_theme(&fake("a{}"), &entry()).await.expect("theme");
        assert_eq!(t.manifest.name, "Forest");
        assert_eq!(t.css, "a{}");
    }

    #[tokio::test]
    async fn refuses_unsafe_css_from_the_network() {
        let r = fetch_theme(&fake("@import 'https://evil.example/x.css';"), &entry()).await;
        assert!(matches!(r, Err(ThemeError::Css(_))));
    }

    #[tokio::test]
    async fn missing_files_are_reported() {
        let other = RegistryEntry {
            id: "x".into(),
            repo: "nobody/none".into(),
            git_ref: None,
        };
        assert!(matches!(
            fetch_theme(&fake("a{}"), &other).await,
            Err(ThemeError::Fetch(_))
        ));
    }

    #[tokio::test]
    async fn catalog_has_previews_and_per_item_errors() {
        let registry = Registry {
            themes: vec![
                entry(),
                RegistryEntry {
                    id: "gone".into(),
                    repo: "a/b".into(),
                    git_ref: None,
                },
            ],
        };
        let items = fetch_catalog(&fake("a{}"), &registry).await;
        assert_eq!(
            items[0].manifest.as_ref().map(|m| m.name.as_str()),
            Some("Forest")
        );
        assert!(
            items[0]
                .screenshot
                .as_deref()
                .is_some_and(|s| s.starts_with("data:image/png;base64,"))
        );
        assert!(items[1].manifest.is_none() && items[1].error.is_some());
    }

    #[tokio::test]
    async fn registry_must_be_https() {
        let f = Fake(HashMap::new());
        assert!(fetch_registry(&f, "http://x.example/t.json").await.is_err());
    }
}
