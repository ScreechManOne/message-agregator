//! Community themes: Tauri commands over the `most-themes` crate. The shell only holds state
//! and forwards; rules (manifest, CSS check, registry, download) live in the crate.

use most_core::api::{CoreError, CoreErrorCode, CoreResult};
use most_themes::fetch::{
    CatalogItem, DEFAULT_REGISTRY_URL, HttpTransport, fetch_catalog, fetch_registry, fetch_theme,
};
use most_themes::store::{InstalledTheme, ThemeSource, ThemeStore};
use most_themes::{APP_VERSION, ThemeError};
use tauri::State;

use crate::settings::SettingsStore;

/// Theme folder and HTTP client.
#[derive(Debug)]
pub struct ThemeState {
    store: ThemeStore,
    http: HttpTransport,
}

impl ThemeState {
    /// Theme state with the store in `root`.
    pub fn new(root: std::path::PathBuf) -> Result<Self, ThemeError> {
        Ok(Self {
            store: ThemeStore::new(root),
            http: HttpTransport::new()?,
        })
    }
}

fn failed(err: ThemeError) -> CoreError {
    let code = match err {
        ThemeError::NotInstalled(_) => CoreErrorCode::NotFound,
        ThemeError::Fetch(_) => CoreErrorCode::Network,
        _ => CoreErrorCode::InvalidInput,
    };
    CoreError::new(code, err.to_string())
}

fn registry_url(settings: &SettingsStore) -> String {
    let custom = settings.get().theme_registry_url;
    if custom.trim().is_empty() {
        DEFAULT_REGISTRY_URL.to_owned()
    } else {
        custom.trim().to_owned()
    }
}

/// Themes installed on this computer.
#[tauri::command]
pub fn list_installed_themes(state: State<'_, ThemeState>) -> Vec<InstalledTheme> {
    state.store.list()
}

/// Reads the community list and every theme's manifest and preview.
#[tauri::command]
pub async fn browse_themes(
    state: State<'_, ThemeState>,
    settings: State<'_, SettingsStore>,
) -> CoreResult<Vec<CatalogItem>> {
    let registry = fetch_registry(&state.http, &registry_url(&settings))
        .await
        .map_err(failed)?;
    Ok(fetch_catalog(&state.http, &registry).await)
}

/// Installs or updates a community theme by its registry id.
#[tauri::command]
pub async fn install_theme(
    state: State<'_, ThemeState>,
    settings: State<'_, SettingsStore>,
    id: String,
) -> CoreResult<InstalledTheme> {
    let registry = fetch_registry(&state.http, &registry_url(&settings))
        .await
        .map_err(failed)?;
    let entry = registry.themes.iter().find(|e| e.id == id).ok_or_else(|| {
        CoreError::new(
            CoreErrorCode::NotFound,
            format!("theme {id} is not in the list"),
        )
    })?;
    let theme = fetch_theme(&state.http, entry).await.map_err(failed)?;
    if !theme.manifest.works_with(APP_VERSION) {
        return Err(CoreError::new(
            CoreErrorCode::Unsupported,
            format!(
                "theme needs app version {} or newer (this is {APP_VERSION})",
                theme.manifest.min_app_version
            ),
        ));
    }
    let source = ThemeSource {
        repo: Some(entry.repo.clone()),
        git_ref: entry.git_ref.clone(),
        local_path: None,
    };
    state
        .store
        .install(&entry.id, &theme.manifest_json, &theme.css, source)
        .map_err(failed)
}

/// Removes an installed theme (a local theme only loses its link).
#[tauri::command]
pub fn uninstall_theme(state: State<'_, ThemeState>, id: String) -> CoreResult<()> {
    state.store.uninstall(&id).map_err(failed)
}

/// Checked CSS of an installed theme; the interface puts it into one `<style>` element.
#[tauri::command]
pub fn theme_css(state: State<'_, ThemeState>, id: String) -> CoreResult<String> {
    state.store.css(&id).map_err(failed)
}

/// Links a theme folder the author is working on.
#[tauri::command]
pub fn link_local_theme(state: State<'_, ThemeState>, path: String) -> CoreResult<InstalledTheme> {
    state
        .store
        .link_local(std::path::Path::new(path.trim()))
        .map_err(failed)
}
