//! Tauri shell of the desktop app. Keep it thin: every command only forwards to `most-core`,
//! where the logic lives. The shell adds what only a desktop app can do: tray, notifications,
//! global hotkey, extra windows, autostart and updates.

pub mod badge;
pub mod commands;
pub mod events;
pub mod notify_rules;
pub mod settings;
pub mod themes;
pub mod tray;
pub mod updater;
pub mod windows;

use std::sync::Arc;

use most_core::Core;
use most_core::api::{CoreApi, StubCore};
use most_core::{CoreConfig, MatrixCore};
use tauri::{Manager, WindowEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use tauri_specta::{Builder, collect_commands, collect_events};

use commands::AppCore;

/// Command-line flag the autostart entry passes: start hidden in the tray.
pub const TRAY_FLAG: &str = "--tray";

/// Global hotkey that shows or hides the app.
fn hotkey() -> Shortcut {
    Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyM)
}

fn build_core() -> Core {
    let mut core = Core::new();
    core.register(Box::new(connector_email::EmailConnector::default()));
    core.register(Box::new(connector_vk::VkConnector));
    core.register(Box::new(connector_max::MaxConnector));
    core
}

/// Whether to run on the fake data of `StubCore` instead of the server: the `stub-core`
/// feature (screenshots, UI work) or `MOST_STUB_CORE=1` in the environment.
fn stub_mode() -> bool {
    cfg!(feature = "stub-core") || std::env::var("MOST_STUB_CORE").is_ok_and(|v| v == "1")
}

/// The core behind every command: `MatrixCore` talking to the Most server, with its data in
/// the app data folder (the media asset protocol only serves `$APPDATA/media/**`).
fn build_core_api(app: &tauri::AppHandle) -> Result<Arc<dyn CoreApi>, Box<dyn std::error::Error>> {
    if stub_mode() {
        return Ok(Arc::new(StubCore::new()));
    }
    let mut config = CoreConfig::new(app.path().app_data_dir()?);
    if let Ok(downloads) = app.path().download_dir() {
        config.export_dir = downloads;
    }
    Ok(Arc::new(MatrixCore::new(config)))
}

/// Commands and events exposed to TypeScript. Also used to generate the bindings.
pub fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .commands(collect_commands![
            commands::app_info,
            commands::default_server_url,
            commands::login_server,
            commands::register_server,
            commands::current_session,
            commands::logout_server,
            commands::list_services,
            commands::update_conversation,
            commands::list_conversations,
            commands::get_timeline,
            commands::send_message,
            commands::react,
            commands::mark_read,
            commands::search,
            commands::list_accounts,
            commands::start_connect,
            commands::submit_login_step,
            commands::disconnect_account,
            commands::list_contacts,
            commands::suggest_merges,
            commands::merge_contacts,
            commands::list_folders,
            commands::save_folder_rule,
            commands::export_chat,
            commands::get_media,
            commands::save_media,
            commands::open_chat_window,
            commands::open_quick_reply,
            commands::get_shell_settings,
            commands::set_shell_settings,
            commands::check_for_updates,
            commands::install_update,
            themes::list_installed_themes,
            themes::browse_themes,
            themes::install_theme,
            themes::uninstall_theme,
            themes::theme_css,
            themes::link_local_theme,
        ])
        .events(collect_events![events::CoreEventMsg])
}

/// Starts the desktop app.
pub fn run() {
    let specta = specta_builder();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            windows::show_main(app);
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![TRAY_FLAG]),
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if shortcut == &hotkey() && event.state() == ShortcutState::Pressed {
                        windows::toggle_main(app);
                    }
                })
                .build(),
        )
        .manage(build_core())
        .invoke_handler(specta.invoke_handler())
        .setup(move |app| {
            specta.mount_events(app)?;
            let handle = app.handle().clone();

            let core_api = build_core_api(&handle)?;
            app.manage(AppCore(Arc::clone(&core_api)));

            let config_dir = app.path().app_config_dir()?;
            app.manage(settings::SettingsStore::open(
                config_dir.join("settings.json"),
            ));

            app.manage(themes::ThemeState::new(config_dir.join("themes"))?);

            if updater::configured(&handle) {
                handle.plugin(tauri_plugin_updater::Builder::new().build())?;
                app.manage(updater::UpdaterEnabled);
            }

            tray::setup(&handle)?;
            // The hotkey may be taken by another program; the app must still start.
            if let Err(err) = app.global_shortcut().register(hotkey()) {
                eprintln!("global hotkey Ctrl+Shift+M is not available: {err}");
            }
            if std::env::args().any(|arg| arg == TRAY_FLAG)
                && let Some(window) = app.get_webview_window(windows::MAIN)
            {
                let _ = window.hide();
            }
            events::spawn(handle, core_api);
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the main window keeps the app in the tray.
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.label() == windows::MAIN
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running the Tauri application");
}
