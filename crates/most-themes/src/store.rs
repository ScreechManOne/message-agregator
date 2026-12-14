//! Installed themes on disk: one folder per theme id.
//!
//! ```text
//! <root>/<id>/manifest.json   validated manifest
//! <root>/<id>/theme.css       checked CSS (community themes)
//! <root>/<id>/source.json     where the theme came from (repo, ref or local folder)
//! ```
//!
//! A local theme (for authors) is not copied: `source.json` points to the author's folder and
//! the CSS is read from there on every load, so edits show up after "reload".

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::manifest::{ThemeManifest, valid_id};
use crate::{Result, ThemeError, css};

/// Where an installed theme came from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ThemeSource {
    /// `owner/name` of the community repository.
    #[serde(default)]
    pub repo: Option<String>,
    /// Branch, tag or commit used for the download.
    #[serde(default, rename = "ref")]
    pub git_ref: Option<String>,
    /// Folder on this computer, for a theme under development.
    #[serde(default)]
    pub local_path: Option<String>,
}

/// An installed theme as the interface sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct InstalledTheme {
    /// Folder name.
    pub id: String,
    /// Validated manifest.
    pub manifest: ThemeManifest,
    /// Origin.
    pub source: ThemeSource,
}

/// The theme folder of the app.
#[derive(Debug, Clone)]
pub struct ThemeStore {
    root: PathBuf,
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

impl ThemeStore {
    /// Store in `root`; the folder is created on the first install.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn dir(&self, id: &str) -> Result<PathBuf> {
        if valid_id(id) {
            Ok(self.root.join(id))
        } else {
            Err(ThemeError::Manifest(format!("bad theme id {id:?}")))
        }
    }

    /// Installs (or updates) a downloaded theme after checking the manifest and the CSS.
    pub fn install(
        &self,
        id: &str,
        manifest_json: &str,
        theme_css: &str,
        source: ThemeSource,
    ) -> Result<InstalledTheme> {
        let dir = self.dir(id)?;
        let manifest = ThemeManifest::parse(manifest_json)?;
        css::check(theme_css)?;
        std::fs::create_dir_all(&dir)?;
        write_atomic(&dir.join("theme.css"), theme_css.as_bytes())?;
        write_atomic(&dir.join("manifest.json"), manifest_json.as_bytes())?;
        let meta = serde_json::to_vec_pretty(&source).map_err(std::io::Error::other)?;
        write_atomic(&dir.join("source.json"), &meta)?;
        Ok(InstalledTheme {
            id: id.to_owned(),
            manifest,
            source,
        })
    }

    /// Registers a theme folder the author is working on. The id is `local-<folder name>`.
    pub fn link_local(&self, folder: &Path) -> Result<InstalledTheme> {
        let name = folder
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let id = format!("local-{name}");
        let dir = self.dir(&id).map_err(|_| {
            ThemeError::Manifest(
                "folder name may use only a-z, 0-9, - and _ (it becomes the theme id)".into(),
            )
        })?;
        let manifest_json = std::fs::read_to_string(folder.join("manifest.json"))?;
        let manifest = ThemeManifest::parse(&manifest_json)?;
        css::check(&std::fs::read_to_string(folder.join("theme.css"))?)?;
        let source = ThemeSource {
            local_path: Some(folder.to_string_lossy().into_owned()),
            ..ThemeSource::default()
        };
        std::fs::create_dir_all(&dir)?;
        let meta = serde_json::to_vec_pretty(&source).map_err(std::io::Error::other)?;
        write_atomic(&dir.join("source.json"), &meta)?;
        write_atomic(&dir.join("manifest.json"), manifest_json.as_bytes())?;
        Ok(InstalledTheme {
            id,
            manifest,
            source,
        })
    }

    fn load(&self, id: &str) -> Result<InstalledTheme> {
        let dir = self.dir(id)?;
        if !dir.is_dir() {
            return Err(ThemeError::NotInstalled(id.to_owned()));
        }
        let source: ThemeSource = std::fs::read_to_string(dir.join("source.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        // A local theme shows the manifest of the author's folder, so a version bump appears.
        let manifest_path = match &source.local_path {
            Some(p) => Path::new(p).join("manifest.json"),
            None => dir.join("manifest.json"),
        };
        let manifest = ThemeManifest::parse(&std::fs::read_to_string(manifest_path)?)?;
        Ok(InstalledTheme {
            id: id.to_owned(),
            manifest,
            source,
        })
    }

    /// Installed themes sorted by id. Broken folders are skipped.
    pub fn list(&self) -> Vec<InstalledTheme> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut out: Vec<_> = entries
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter_map(|id| self.load(&id).ok())
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    /// The checked CSS of an installed theme. The check runs on every load, so a file edited on
    /// disk cannot sneak something in.
    pub fn css(&self, id: &str) -> Result<String> {
        let theme = self.load(id)?;
        let path = match &theme.source.local_path {
            Some(p) => Path::new(p).join("theme.css"),
            None => self.dir(id)?.join("theme.css"),
        };
        let text = std::fs::read_to_string(path)?;
        css::check(&text)?;
        Ok(text)
    }

    /// Removes a theme. Local themes lose only the link, never the author's folder.
    pub fn uninstall(&self, id: &str) -> Result<()> {
        let dir = self.dir(id)?;
        if !dir.is_dir() {
            return Err(ThemeError::NotInstalled(id.to_owned()));
        }
        Ok(std::fs::remove_dir_all(dir)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"{"name":"Forest","version":"1.0.0","author":"Ivan","minAppVersion":"0.1.0","modes":["light"]}"#;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("most-themes-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("mkdir");
        d
    }

    #[test]
    fn install_list_css_uninstall() {
        let store = ThemeStore::new(tmp("a").join("themes"));
        assert!(store.list().is_empty());
        let src = ThemeSource {
            repo: Some("ivan/forest".into()),
            ..Default::default()
        };
        store
            .install("forest", MANIFEST, ":root{--accent:#2a7}", src.clone())
            .expect("install");
        let list = store.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].source, src);
        assert_eq!(store.css("forest").expect("css"), ":root{--accent:#2a7}");
        store.uninstall("forest").expect("remove");
        assert!(matches!(
            store.css("forest"),
            Err(ThemeError::NotInstalled(_))
        ));
    }

    #[test]
    fn refuses_bad_input_and_path_tricks() {
        let store = ThemeStore::new(tmp("b").join("themes"));
        let s = ThemeSource::default;
        assert!(store.install("../evil", MANIFEST, "a{}", s()).is_err());
        assert!(store.install("ok", "{}", "a{}", s()).is_err());
        assert!(store.install("ok", MANIFEST, "@import 'x';", s()).is_err());
        assert!(store.list().is_empty());
        assert!(store.uninstall("../x").is_err());
    }

    #[test]
    fn edited_css_is_checked_again_on_load() {
        let root = tmp("c").join("themes");
        let store = ThemeStore::new(root.clone());
        store
            .install("forest", MANIFEST, "a{}", ThemeSource::default())
            .expect("install");
        std::fs::write(
            root.join("forest/theme.css"),
            "@import 'https://evil.example/x.css';",
        )
        .expect("tamper");
        assert!(store.css("forest").is_err());
    }

    #[test]
    fn local_theme_reads_the_authors_folder() {
        let base = tmp("d");
        let author = base.join("my-theme");
        std::fs::create_dir_all(&author).expect("mkdir");
        std::fs::write(author.join("manifest.json"), MANIFEST).expect("m");
        std::fs::write(author.join("theme.css"), "a{color:red}").expect("c");
        let store = ThemeStore::new(base.join("themes"));
        let t = store.link_local(&author).expect("link");
        assert_eq!(t.id, "local-my-theme");
        assert_eq!(store.css(&t.id).expect("css"), "a{color:red}");
        std::fs::write(author.join("theme.css"), "a{color:blue}").expect("edit");
        assert_eq!(store.css(&t.id).expect("css"), "a{color:blue}");
        store.uninstall(&t.id).expect("unlink");
        assert!(author.join("theme.css").exists(), "author's folder stays");
    }

    #[test]
    fn local_theme_rejects_bad_css() {
        let base = tmp("e");
        let author = base.join("bad");
        std::fs::create_dir_all(&author).expect("mkdir");
        std::fs::write(author.join("manifest.json"), MANIFEST).expect("m");
        std::fs::write(
            author.join("theme.css"),
            "a{background:url(http://x.y/z.png)}",
        )
        .expect("c");
        assert!(
            ThemeStore::new(base.join("themes"))
                .link_local(&author)
                .is_err()
        );
    }
}
