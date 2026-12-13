//! Main window, quick-reply mini window and separate chat windows.
//!
//! The interface routes by the URL hash: `#/quick` is the quick-reply view and
//! `#/chat/<percent-encoded conversation id>` is a single chat.

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

/// Label of the main window.
pub const MAIN: &str = "main";
/// Label of the quick-reply window.
pub const QUICK: &str = "quick";

/// Percent-encodes everything except unreserved URL characters.
pub fn percent_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Window label of a chat window. Labels allow only `[a-zA-Z0-9-/:_]`, so the id is hex-encoded.
pub fn chat_window_label(conversation: &str) -> String {
    let hex: String = conversation.bytes().map(|b| format!("{b:02x}")).collect();
    format!("chat-{hex}")
}

/// App URL of a chat window.
pub fn chat_window_url(conversation: &str) -> String {
    format!("index.html#/chat/{}", percent_encode(conversation))
}

/// Shows and focuses the main window.
pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Hides the main window to the tray, or shows it when hidden.
pub fn toggle_main(app: &AppHandle) {
    match app.get_webview_window(MAIN) {
        Some(window)
            if window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false) =>
        {
            let _ = window.hide();
        }
        Some(_) => show_main(app),
        None => {}
    }
}

fn focus_or_build(
    app: &AppHandle,
    label: &str,
    build: impl FnOnce() -> tauri::Result<tauri::WebviewWindow>,
) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(label) {
        window.unminimize()?;
        window.show()?;
        window.set_focus()?;
        return Ok(());
    }
    build()?;
    Ok(())
}

/// Opens (or focuses) the small always-on-top quick-reply window.
pub fn open_quick_reply(app: &AppHandle) -> tauri::Result<()> {
    focus_or_build(app, QUICK, || {
        WebviewWindowBuilder::new(app, QUICK, WebviewUrl::App("index.html#/quick".into()))
            .title("Мост: быстрый ответ")
            .inner_size(380.0, 460.0)
            .min_inner_size(320.0, 360.0)
            .always_on_top(true)
            .skip_taskbar(true)
            .build()
    })
}

/// Opens (or focuses) a separate window with one conversation.
pub fn open_chat(app: &AppHandle, conversation: &str, title: &str) -> tauri::Result<()> {
    let label = chat_window_label(conversation);
    focus_or_build(app, &label, || {
        WebviewWindowBuilder::new(
            app,
            &label,
            WebviewUrl::App(chat_window_url(conversation).into()),
        )
        .title(title)
        .inner_size(520.0, 720.0)
        .min_inner_size(360.0, 420.0)
        .build()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_only_use_allowed_characters_and_differ() {
        let a = chat_window_label("!room:matrix.org");
        let b = chat_window_label("!room:matrix.com");
        assert_ne!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
        assert!(a.starts_with("chat-"));
    }

    #[test]
    fn url_encodes_conversation_id() {
        assert_eq!(
            chat_window_url("!a b:x/y#z"),
            "index.html#/chat/%21a%20b%3Ax%2Fy%23z"
        );
        assert_eq!(
            percent_encode("Привет"),
            "%D0%9F%D1%80%D0%B8%D0%B2%D0%B5%D1%82"
        );
    }
}
