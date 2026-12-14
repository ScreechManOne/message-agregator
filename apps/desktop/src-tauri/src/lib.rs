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
use most_core::api::StubCore;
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

/// The core behind every command. Wave 2 replaces this one line with the real core.
fn build_core_api() -> Arc<dyn most_core::api::CoreApi> {
    Arc::new(StubCore::new())
}

/// Commands and events exposed to TypeScript. Also used to generate the bindings.
pub fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .commands(collect_commands![
            commands::app_info,
            commands::login_server,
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
    let core_api = build_core_api();
    let pump_core = Arc::clone(&core_api);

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
        .manage(AppCore(core_api))
        .invoke_handler(specta.invoke_handler())
        .setup(move |app| {
            specta.mount_events(app)?;
            let handle = app.handle().clone();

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
            events::spawn(handle, pump_core);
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
