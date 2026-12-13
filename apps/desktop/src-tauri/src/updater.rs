//! Auto-update from GitHub Releases through the Tauri updater plugin.
//!
//! The plugin is registered only when the build config has a `plugins.updater` section with
//! the public signing key. CI adds that section from a secret (see `build-windows.yml`); a
//! local or unsigned build runs without updates instead of failing at startup.

use most_core::api::{CoreError, CoreErrorCode, CoreResult};
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::UpdaterExt;

use crate::commands::UpdateInfo;

/// Marker in the app state: the updater plugin is active.
#[derive(Debug, Clone, Copy)]
pub struct UpdaterEnabled;

/// Whether the loaded config enables updates.
pub fn configured(app: &AppHandle) -> bool {
    app.config().plugins.0.contains_key("updater")
}

fn disabled() -> CoreError {
    CoreError::new(
        CoreErrorCode::Unsupported,
        "Автообновление не настроено в этой сборке",
    )
}

fn failed(err: impl std::fmt::Display) -> CoreError {
    CoreError::new(
        CoreErrorCode::Network,
        format!("Не удалось проверить обновления: {err}"),
    )
}

/// Checks for a new version.
pub async fn check(app: &AppHandle) -> CoreResult<Option<UpdateInfo>> {
    if app.try_state::<UpdaterEnabled>().is_none() {
        return Err(disabled());
    }
    let update = app
        .updater()
        .map_err(failed)?
        .check()
        .await
        .map_err(failed)?;
    Ok(update.map(|u| UpdateInfo {
        version: u.version,
        notes: u.body,
    }))
}

/// Installs the new version and restarts.
pub async fn install(app: &AppHandle) -> CoreResult<()> {
    if app.try_state::<UpdaterEnabled>().is_none() {
        return Err(disabled());
    }
    let Some(update) = app
        .updater()
        .map_err(failed)?
        .check()
        .await
        .map_err(failed)?
    else {
        return Ok(());
    };
    update
        .download_and_install(|_chunk, _total| {}, || {})
        .await
        .map_err(failed)?;
    app.restart()
}
