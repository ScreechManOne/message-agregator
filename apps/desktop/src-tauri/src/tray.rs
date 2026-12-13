//! System tray: unread counter, quick actions and the taskbar badge.

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

#[cfg(target_os = "windows")]
use crate::badge;
use crate::windows;

const TRAY_ID: &str = "main";

/// Creates the tray icon with its menu.
pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Открыть Мост", true, None::<&str>)?;
    let quick = MenuItem::with_id(app, "quick", "Быстрый ответ", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Выйти", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quick, &quit])?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(tooltip(0))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => windows::show_main(app),
            "quick" => {
                let _ = windows::open_quick_reply(app);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                windows::toggle_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

/// Tooltip of the tray icon.
pub fn tooltip(unread: u32) -> String {
    match unread {
        0 => "Мост".to_owned(),
        n => format!("Мост: непрочитанных {n}"),
    }
}

/// Shows the unread total in the tray tooltip and on the taskbar button.
pub fn update_unread(app: &AppHandle, unread: u32) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(tooltip(unread)));
    }
    let Some(window) = app.get_webview_window(windows::MAIN) else {
        return;
    };
    #[cfg(target_os = "windows")]
    {
        let icon = badge::render(unread)
            .map(|px| tauri::image::Image::new_owned(px, badge::SIZE, badge::SIZE));
        let _ = window.set_overlay_icon(icon);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = window.set_badge_count((unread > 0).then_some(i64::from(unread)));
    }
}

#[cfg(test)]
mod tests {
    use super::tooltip;

    #[test]
    fn tooltip_shows_count_only_when_unread() {
        assert_eq!(tooltip(0), "Мост");
        assert_eq!(tooltip(3), "Мост: непрочитанных 3");
    }
}
