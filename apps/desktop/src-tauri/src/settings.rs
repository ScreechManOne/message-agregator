//! Settings of the shell (notifications, autostart), kept in a JSON file in the app config
//! directory. Business settings of the account live in the core, not here.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::notify_rules::NotifySettings;

/// Everything the user can change about the desktop shell.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct ShellSettings {
    /// Notification rules.
    pub notifications: NotifySettings,
    /// Start with the system, hidden in the tray.
    pub autostart: bool,
    /// Address of the community theme list. Empty means the built-in default
    /// (`most_themes::fetch::DEFAULT_REGISTRY_URL`).
    pub theme_registry_url: String,
}

/// Settings file with an in-memory copy.
#[derive(Debug)]
pub struct SettingsStore {
    path: PathBuf,
    current: Mutex<ShellSettings>,
}

impl SettingsStore {
    /// Opens the store. A missing or broken file gives the defaults.
    pub fn open(path: PathBuf) -> Self {
        let current = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            path,
            current: Mutex::new(current),
        }
    }

    /// Current settings.
    pub fn get(&self) -> ShellSettings {
        self.current.lock().expect("settings lock").clone()
    }

    /// Replaces and saves the settings.
    pub fn set(&self, settings: ShellSettings) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(&settings).map_err(std::io::Error::other)?;
        std::fs::write(&self.path, text)?;
        *self.current.lock().expect("settings lock") = settings;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("agregator-test-{}-{name}", std::process::id()));
        dir.join("settings.json")
    }

    #[test]
    fn missing_and_broken_files_give_defaults() {
        let path = temp_path("broken");
        assert_eq!(
            SettingsStore::open(path.clone()).get(),
            ShellSettings::default()
        );
        std::fs::create_dir_all(path.parent().expect("dir")).expect("mkdir");
        std::fs::write(&path, "{ not json").expect("write");
        assert_eq!(
            SettingsStore::open(path.clone()).get(),
            ShellSettings::default()
        );
        std::fs::remove_dir_all(path.parent().expect("dir")).ok();
    }

    #[test]
    fn saved_settings_are_loaded_again() {
        let path = temp_path("roundtrip");
        let store = SettingsStore::open(path.clone());
        let settings = ShellSettings {
            autostart: true,
            notifications: NotifySettings {
                show_preview: false,
                ..NotifySettings::default()
            },
            theme_registry_url: "https://example.org/themes.json".into(),
        };
        store.set(settings.clone()).expect("save");
        assert_eq!(SettingsStore::open(path.clone()).get(), settings);
        std::fs::remove_dir_all(path.parent().expect("dir")).ok();
    }
}
