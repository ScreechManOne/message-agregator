//! Tauri commands. The ones named like [`CoreApi`] methods only forward to the core; the
//! rest are shell features (windows, settings, updates).

use std::sync::Arc;

use most_connector::{FlowId, LoginId, LoginInput, LoginSession, LoginStep};
use most_core::api::{
    ConversationAction, CoreApi, CoreError, CoreErrorCode, CoreResult, MediaFile, MediaVariant,
    ServerLogin, ServiceOffer, SessionInfo,
};
use most_core::{AppInfo, Core};
use most_types::{
    AccountId, ConnectedAccount, Contact, ContactId, Conversation, ConversationFilter,
    ConversationId, ExportFormat, ExportResult, Folder, FolderRule, MediaId, MergeSuggestion,
    Message, MessageId, OutgoingMessage, SearchHit, SearchQuery, ServiceKind, TimelinePage,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_plugin_autostart::ManagerExt as _;

use crate::settings::{SettingsStore, ShellSettings};
use crate::{updater, windows};

/// The core the shell talks to: `MatrixCore`, or `StubCore` in stub mode (see `lib.rs`).
#[derive(Clone)]
pub struct AppCore(pub Arc<dyn CoreApi>);

impl std::fmt::Debug for AppCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppCore")
    }
}

type Core_<'a> = State<'a, AppCore>;

fn shell_error(err: impl std::fmt::Display) -> CoreError {
    CoreError::new(CoreErrorCode::Internal, err.to_string())
}

/// Facts about the app (name, version).
#[tauri::command]
pub fn app_info(core: State<'_, Core>) -> AppInfo {
    core.app_info()
}

// ---- Commands one to one with `CoreApi` ----

/// Server address of this build (`MOST_SERVER_URL` at build time). The interface never shows
/// it. Debug builds also read it from the environment, for development and tests. Empty when
/// the build has none.
#[tauri::command]
pub fn default_server_url() -> String {
    let built = option_env!("MOST_SERVER_URL").map(str::to_owned);
    if cfg!(debug_assertions) {
        std::env::var("MOST_SERVER_URL").ok().or(built)
    } else {
        built
    }
    .unwrap_or_default()
}

/// What the interface may know about a session: no server address, no Matrix id.
fn public(mut info: SessionInfo) -> SessionInfo {
    info.server_url = String::new();
    let local = info.user.as_str().trim_start_matches('@');
    info.user = most_types::UserId::new(local.split(':').next().unwrap_or(local));
    info
}

#[tauri::command]
pub async fn login_server(core: Core_<'_>, login: ServerLogin) -> CoreResult<SessionInfo> {
    core.0.login_server(login).await.map(public)
}

#[tauri::command]
pub async fn register_server(core: Core_<'_>, login: ServerLogin) -> CoreResult<SessionInfo> {
    core.0.register_server(login).await.map(public)
}

#[tauri::command]
pub async fn current_session(core: Core_<'_>) -> CoreResult<Option<SessionInfo>> {
    core.0.current_session().await.map(|s| s.map(public))
}

#[tauri::command]
pub async fn logout_server(core: Core_<'_>) -> CoreResult<()> {
    core.0.logout_server().await
}

#[tauri::command]
pub async fn list_services(core: Core_<'_>) -> CoreResult<Vec<ServiceOffer>> {
    core.0.list_services().await
}

#[tauri::command]
pub async fn update_conversation(
    core: Core_<'_>,
    conversation: ConversationId,
    action: ConversationAction,
) -> CoreResult<Option<Conversation>> {
    core.0.update_conversation(conversation, action).await
}

#[tauri::command]
pub async fn list_conversations(
    core: Core_<'_>,
    filter: ConversationFilter,
) -> CoreResult<Vec<Conversation>> {
    core.0.list_conversations(filter).await
}

#[tauri::command]
pub async fn get_timeline(
    core: Core_<'_>,
    conversation: ConversationId,
    before: Option<MessageId>,
    limit: u32,
) -> CoreResult<TimelinePage> {
    core.0.get_timeline(conversation, before, limit).await
}

#[tauri::command]
pub async fn send_message(
    core: Core_<'_>,
    conversation: ConversationId,
    message: OutgoingMessage,
) -> CoreResult<Message> {
    core.0.send_message(conversation, message).await
}

#[tauri::command]
pub async fn react(
    core: Core_<'_>,
    conversation: ConversationId,
    message: MessageId,
    emoji: String,
    present: bool,
) -> CoreResult<()> {
    core.0.react(conversation, message, emoji, present).await
}

#[tauri::command]
pub async fn mark_read(
    core: Core_<'_>,
    conversation: ConversationId,
    up_to: MessageId,
) -> CoreResult<()> {
    core.0.mark_read(conversation, up_to).await
}

#[tauri::command]
pub async fn search(core: Core_<'_>, query: SearchQuery) -> CoreResult<Vec<SearchHit>> {
    core.0.search(query).await
}

#[tauri::command]
pub async fn list_accounts(core: Core_<'_>) -> CoreResult<Vec<ConnectedAccount>> {
    core.0.list_accounts().await
}

#[tauri::command]
pub async fn start_connect(
    core: Core_<'_>,
    service: ServiceKind,
    flow: FlowId,
) -> CoreResult<LoginSession> {
    core.0.start_connect(service, flow).await
}

#[tauri::command]
pub async fn submit_login_step(
    core: Core_<'_>,
    login: LoginId,
    input: LoginInput,
) -> CoreResult<LoginStep> {
    core.0.submit_login_step(login, input).await
}

#[tauri::command]
pub async fn disconnect_account(core: Core_<'_>, account: AccountId) -> CoreResult<()> {
    core.0.disconnect_account(account).await
}

#[tauri::command]
pub async fn list_contacts(core: Core_<'_>) -> CoreResult<Vec<Contact>> {
    core.0.list_contacts().await
}

#[tauri::command]
pub async fn suggest_merges(core: Core_<'_>) -> CoreResult<Vec<MergeSuggestion>> {
    core.0.suggest_merges().await
}

#[tauri::command]
pub async fn merge_contacts(
    core: Core_<'_>,
    first: ContactId,
    second: ContactId,
) -> CoreResult<Contact> {
    core.0.merge_contacts(first, second).await
}

#[tauri::command]
pub async fn list_folders(core: Core_<'_>) -> CoreResult<Vec<Folder>> {
    core.0.list_folders().await
}

#[tauri::command]
pub async fn save_folder_rule(core: Core_<'_>, rule: FolderRule) -> CoreResult<Folder> {
    core.0.save_folder_rule(rule).await
}

#[tauri::command]
pub async fn export_chat(
    core: Core_<'_>,
    conversation: ConversationId,
    format: ExportFormat,
    path: String,
) -> CoreResult<ExportResult> {
    core.0.export_chat(conversation, format, path).await
}

#[tauri::command]
pub async fn get_media(
    core: Core_<'_>,
    media: MediaId,
    variant: MediaVariant,
    mime: String,
) -> CoreResult<MediaFile> {
    core.0.get_media(media, variant, mime).await
}

// ---- Shell features ----

/// Opens a conversation in its own window.
#[tauri::command]
pub fn open_chat_window(
    app: AppHandle,
    conversation: ConversationId,
    title: String,
) -> CoreResult<()> {
    windows::open_chat(&app, conversation.as_str(), &title).map_err(shell_error)
}

/// Opens the quick-reply mini window.
#[tauri::command]
pub fn open_quick_reply(app: AppHandle) -> CoreResult<()> {
    windows::open_quick_reply(&app).map_err(shell_error)
}

/// Reads the shell settings.
#[tauri::command]
pub fn get_shell_settings(store: State<'_, SettingsStore>) -> ShellSettings {
    store.get()
}

/// Saves the shell settings and applies autostart.
#[tauri::command]
pub fn set_shell_settings(
    app: AppHandle,
    store: State<'_, SettingsStore>,
    settings: ShellSettings,
) -> CoreResult<()> {
    let autolaunch = app.autolaunch();
    let result = if settings.autostart {
        autolaunch.enable()
    } else {
        autolaunch.disable()
    };
    result.map_err(shell_error)?;
    store.set(settings).map_err(shell_error)
}

/// A new version found by [`check_for_updates`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct UpdateInfo {
    /// New version.
    pub version: String,
    /// Release notes, if any.
    pub notes: Option<String>,
}

/// Looks for a new version on GitHub Releases. `None` means the app is up to date.
#[tauri::command]
pub async fn check_for_updates(app: AppHandle) -> CoreResult<Option<UpdateInfo>> {
    updater::check(&app).await
}

/// Downloads and installs the new version, then restarts the app.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> CoreResult<()> {
    updater::install(&app).await
}

// Copies a media file into the user's Downloads folder and returns the new path. An existing
// file is never overwritten: `photo.jpg` becomes `photo (1).jpg`.
#[tauri::command]
pub async fn save_media(
    app: AppHandle,
    core: Core_<'_>,
    media: MediaId,
    mime: String,
    file_name: String,
) -> CoreResult<String> {
    use tauri::Manager as _;
    let file = core
        .0
        .get_media(media, MediaVariant::Original, mime)
        .await?;
    let dir = app.path().download_dir().map_err(shell_error)?;
    let target = unique_target(&dir, &file_name);
    std::fs::create_dir_all(&dir).map_err(shell_error)?;
    std::fs::copy(&file.path, &target).map_err(shell_error)?;
    Ok(target.to_string_lossy().into_owned())
}

/// A path in `dir` for `file_name` that does not exist yet and cannot leave `dir`.
pub fn unique_target(dir: &std::path::Path, file_name: &str) -> std::path::PathBuf {
    let base = std::path::Path::new(file_name)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty() && n != "." && n != "..")
        .unwrap_or_else(|| "file".to_owned());
    let path = std::path::Path::new(&base);
    let stem = path
        .file_stem()
        .map_or_else(|| "file".to_owned(), |s| s.to_string_lossy().into_owned());
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned());
    let mut candidate = dir.join(&base);
    let mut n = 1;
    while candidate.exists() {
        let name = match &ext {
            Some(e) => format!("{stem} ({n}).{e}"),
            None => format!("{stem} ({n})"),
        };
        candidate = dir.join(name);
        n += 1;
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::unique_target;

    #[test]
    fn save_target_is_unique_and_stays_in_the_folder() {
        let dir = std::env::temp_dir().join(format!("most-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique_target(&dir, "a.jpg"), dir.join("a.jpg"));
        std::fs::write(dir.join("a.jpg"), b"x").unwrap();
        assert_eq!(unique_target(&dir, "a.jpg"), dir.join("a (1).jpg"));
        assert_eq!(unique_target(&dir, "../../evil.sh"), dir.join("evil.sh"));
        assert_eq!(unique_target(&dir, ".."), dir.join("file"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
