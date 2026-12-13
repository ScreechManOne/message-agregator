//! Tauri shell of the desktop app. Keep it thin: every command only
//! forwards to `most-core`, where the logic lives.

use most_core::{AppInfo, Core};

#[tauri::command]
fn app_info(core: tauri::State<'_, Core>) -> AppInfo {
    core.app_info()
}

fn build_core() -> Core {
    let mut core = Core::new();
    core.register(Box::new(connector_email::EmailConnector::default()));
    core.register(Box::new(connector_vk::VkConnector));
    core.register(Box::new(connector_max::MaxConnector));
    core
}

/// Starts the desktop app.
pub fn run() {
    tauri::Builder::default()
        .manage(build_core())
        .invoke_handler(tauri::generate_handler![app_info])
        .run(tauri::generate_context!())
        .expect("error while running the Tauri application");
}
